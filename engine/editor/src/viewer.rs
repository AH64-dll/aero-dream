//! Dedicated background thread streaming live frames from `aero_live::view::Viewer` into `rune::Pixels`.

use aero_live::view::{Eyes, Frame, Viewer, Wish};
use rune::Pixels;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub enum ViewerCmd {
    Open(PathBuf),
    Close,
    Wish(Wish),
    Pick { x: f32, y: f32, additive: bool },
    Shutdown,
}

#[derive(Clone, Debug)]
pub enum ViewerEvent {
    Opened,
    FrameInfo {
        number: u64,
        tick: u64,
        size: [u32; 2],
        eyes: Eyes,
        fps: f32,
        latency_ms: f32,
    },
    Picked { name: String, additive: bool },
    Lost,
    Error(String),
}

pub struct ViewerHandle {
    tx: Sender<ViewerCmd>,
    rx: Receiver<ViewerEvent>,
    _thread: Option<JoinHandle<()>>,
}

impl ViewerHandle {
    pub fn spawn(pixels: Pixels, wake: impl Fn() + Send + 'static) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (ev_tx, ev_rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("aero-editor-viewer".into())
            .spawn(move || worker(cmd_rx, ev_tx, pixels, wake))
            .ok();
        Self { tx: cmd_tx, rx: ev_rx, _thread: thread }
    }

    pub fn send(&self, cmd: ViewerCmd) {
        let _ = self.tx.send(cmd);
    }

    pub fn drain(&self) -> Vec<ViewerEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }
}

impl Drop for ViewerHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(ViewerCmd::Shutdown);
    }
}

fn worker(
    rx: Receiver<ViewerCmd>,
    tx: Sender<ViewerEvent>,
    pixels: Pixels,
    wake: impl Fn() + Send + 'static,
) {
    let mut viewer: Option<Viewer> = None;
    let mut frame = Frame {
        number: 0,
        tick: 0,
        size: [0, 0],
        eyes: Eyes::default(),
        pixels: Vec::new(),
    };
    let mut wish = Wish { size: [640, 360], eyes: None };
    let mut wish_dirty = false;
    let mut last_wish = Instant::now() - Duration::from_secs(10);
    let mut last_eyes_sent_at: Option<(Eyes, Instant)> = None;
    let mut last_latency_ms = 0.0_f32;
    let mut frame_times: VecDeque<Instant> = VecDeque::with_capacity(64);
    let mut pending_pick: Option<(bool, Instant)> = None;
    let mut opened_at = Instant::now();
    let mut ever_got_frame = false;

    loop {
        let wait = if viewer.is_some() { Duration::from_millis(2) } else { Duration::from_millis(40) };
        let mut first = match rx.recv_timeout(wait) {
            Ok(c) => Some(c),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        while let Some(cmd) = first.take().or_else(|| rx.try_recv().ok()) {
            match cmd {
                ViewerCmd::Shutdown => return,
                ViewerCmd::Close => {
                    viewer = None;
                    pending_pick = None;
                    frame_times.clear();
                }
                ViewerCmd::Open(path) => {
                    match Viewer::open(&path) {
                        Ok(mut v) => {
                            let _ = v.wish(&wish);
                            last_wish = Instant::now();
                            wish_dirty = false;
                            opened_at = Instant::now();
                            ever_got_frame = false;
                            frame_times.clear();
                            pending_pick = None;
                            viewer = Some(v);
                            let _ = tx.send(ViewerEvent::Opened);
                            wake();
                        }
                        Err(e) => {
                            let _ = tx.send(ViewerEvent::Error(e));
                            wake();
                        }
                    }
                }
                ViewerCmd::Wish(next) => {
                    if next != wish {
                        if let Some(eyes) = next.eyes {
                            if wish.eyes != Some(eyes) {
                                last_eyes_sent_at = Some((eyes, Instant::now()));
                            }
                        } else {
                            last_eyes_sent_at = None;
                        }
                        wish = next;
                        wish_dirty = true;
                    }
                }
                ViewerCmd::Pick { x, y, additive } => {
                    if let Some(v) = viewer.as_mut() {
                        let cx = x.clamp(0.0, 0.9999);
                        let cy = y.clamp(0.0, 0.9999);
                        if v.pick(cx, cy).is_ok() {
                            pending_pick = Some((additive, Instant::now()));
                            wish_dirty = true;
                        }
                    }
                }
            }
        }

        let Some(v) = viewer.as_mut() else {
            continue;
        };

        // Detect dead feed and ask the link thread for a fresh `view`.
        let alive = v.is_alive();
        let startup_grace = !ever_got_frame && opened_at.elapsed() < Duration::from_secs(4);
        if !alive && !startup_grace {
            viewer = None;
            pending_pick = None;
            let _ = tx.send(ViewerEvent::Lost);
            wake();
            continue;
        }

        // Send wish whenever it changed or at least every 450 ms as a keep-alive heartbeat.
        if wish_dirty || last_wish.elapsed() >= Duration::from_millis(450) {
            if let Err(e) = v.wish(&wish) {
                viewer = None;
                let _ = tx.send(ViewerEvent::Error(e));
                let _ = tx.send(ViewerEvent::Lost);
                wake();
                continue;
            }
            wish_dirty = false;
            last_wish = Instant::now();
        }

        // Receive newest frame without extra copy: swap `Vec<u8>` straight into `rune::Pixels`
        // and reclaim the previous frame's backing buffer back into `frame.pixels`.
        if v.latest(&mut frame) {
            ever_got_frame = true;
            let now = Instant::now();
            frame_times.push_back(now);
            while frame_times.front().is_some_and(|t| now.duration_since(*t) > Duration::from_secs(1)) {
                frame_times.pop_front();
            }
            let fps = if let (Some(first), Some(last)) = (frame_times.front(), frame_times.back()) {
                let span = last.duration_since(*first).as_secs_f32();
                if frame_times.len() >= 2 && span > 0.005 {
                    ((frame_times.len() - 1) as f32 / span).clamp(0.0, 240.0)
                } else {
                    0.0
                }
            } else {
                0.0
            };
            if let Some((asked_eyes, t0)) = last_eyes_sent_at {
                if asked_eyes == frame.eyes {
                    last_latency_ms = t0.elapsed().as_secs_f32() * 1000.0;
                    last_eyes_sent_at = None;
                }
            }
            // `finish.comp.glsl` already writes straight sRGB RGBA8 with alpha=255.
            // Guard only if an unexpected shader left alpha=0.
            let [w, h] = frame.size;
            let len = (w as usize) * (h as usize) * 4;
            if len >= 4 && frame.pixels.len() == len && frame.pixels[3] == 0 {
                for px in frame.pixels.chunks_exact_mut(4) {
                    px[3] = 255;
                }
            }
            let owned = std::mem::take(&mut frame.pixels);
            frame.pixels = pixels.replace(w, h, owned);
            // Send wish for the next frame right after showing this one.
            let _ = v.wish(&wish);
            last_wish = now;
            let _ = tx.send(ViewerEvent::FrameInfo {
                number: frame.number,
                tick: frame.tick,
                size: frame.size,
                eyes: frame.eyes,
                fps,
                latency_ms: last_latency_ms,
            });
            wake();
        }

        // Poll async pick reply from the engine.
        if let Some((additive, asked_at)) = pending_pick {
            if let Some(name) = v.picked() {
                pending_pick = None;
                let _ = tx.send(ViewerEvent::Picked { name, additive });
                wake();
            } else if asked_at.elapsed() > Duration::from_secs(2) {
                pending_pick = None;
            }
        }
    }
}
