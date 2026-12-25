//! Background thread managing `aero-run`, the live link, polling, and image decoding.

use crate::model::assets::AssetEntry;
use crate::model::commands::AssetKind;
use crate::model::parse::{
    ComponentSchema, DiffLine, EntityData, LogLine, PerfSample, parse_changes, parse_help_index,
    parse_log, parse_ls_entities, parse_perf, parse_schema, parse_shot, split_more,
};
use std::collections::BTreeSet;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const MOST_BYTES: usize = 1 << 20;
const MAX_IMG_BYTES: usize = 64 * 1024 * 1024;
const THUMB_SIZE: u32 = 56;

#[derive(Clone)]
pub enum LinkReq {
    Connect { folder: String, start_game: bool },
    RestartGame { folder: String },
    Disconnect,
    Command { text: String, from_console: bool },
    Shot { from: Option<String>, width: u32 },
    LoadThumbs { assets: Vec<AssetEntry> },
    Shutdown,
}

pub enum LinkEvent {
    Connecting { reconnecting: bool },
    Starting,
    Connected { latency_ms: f32 },
    Disconnected { why: String },
    HelpIndex { verbs: Vec<String> },
    Schema(ComponentSchema),
    Entities { entities: Vec<EntityData>, tick: u64 },
    Perf(PerfSample),
    Log(Vec<LogLine>),
    Changes(Vec<DiffLine>),
    Console { sent: String, reply: String },
    Error(String),
    ShotImage { width: u32, height: u32, rgba: Vec<u8>, ms: f32 },
    Thumb { rel_path: String, width: u32, height: u32, rgba: Vec<u8> },
}

pub struct LinkHandle {
    tx: Sender<LinkReq>,
    rx: Receiver<LinkEvent>,
    _thread: Option<JoinHandle<()>>,
}

impl LinkHandle {
    pub fn spawn(wake: impl Fn() + Send + 'static) -> Self {
        let (req_tx, req_rx) = mpsc::channel();
        let (ev_tx, ev_rx) = mpsc::channel();
        let handle = std::thread::Builder::new()
            .name("aero-editor-link".into())
            .spawn(move || worker(req_rx, ev_tx, wake))
            .ok();
        Self { tx: req_tx, rx: ev_rx, _thread: handle }
    }
    pub fn send(&self, req: LinkReq) {
        let _ = self.tx.send(req);
    }
    pub fn drain(&self) -> Vec<LinkEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }
}

impl Drop for LinkHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(LinkReq::Shutdown);
    }
}

struct Worker {
    folder: String,
    sock: String,
    child: Option<Child>,
    connected: bool,
    known_schemas: BTreeSet<String>,
    thumb_done: BTreeSet<String>,
    next_poll: Instant,
    next_slow_poll: Instant,
    next_reconnect: Instant,
    backoff_ms: u64,
    shot_want: Option<(Option<String>, u32)>,
    last_shot_at: Instant,
    active: bool,
}

impl Worker {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            folder: String::new(),
            sock: String::new(),
            child: None,
            connected: false,
            known_schemas: BTreeSet::new(),
            thumb_done: BTreeSet::new(),
            next_poll: now,
            next_slow_poll: now,
            next_reconnect: now,
            backoff_ms: 150,
            shot_want: None,
            last_shot_at: now - Duration::from_secs(10),
            active: false,
        }
    }

    fn kill_child(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    fn start_game(&mut self, folder: &str, tx: &Sender<LinkEvent>) {
        self.kill_child();
        let Some(bin) = locate_aero_run() else {
            let _ = tx.send(LinkEvent::Error("aero-run binary not found next to editor or in target/".into()));
            return;
        };
        let _ = tx.send(LinkEvent::Starting);
        let mut cmd = Command::new(&bin);
        cmd.arg(folder).stdout(Stdio::null()).stderr(Stdio::null());
        let shaders = locate_shaders(Path::new(folder));
        if let Some(sh) = shaders {
            cmd.arg("--shaders").arg(sh);
        }
        match cmd.spawn() {
            Ok(child) => self.child = Some(child),
            Err(e) => {
                let _ = tx.send(LinkEvent::Error(format!("failed to start aero-run: {e}")));
            }
        }
    }

    fn connect_folder(&mut self, folder: String, start: bool, tx: &Sender<LinkEvent>) {
        self.folder = folder.trim_end_matches('/').to_string();
        self.sock = format!("{}/.aero/live", self.folder);
        self.connected = false;
        self.known_schemas.clear();
        self.thumb_done.clear();
        self.backoff_ms = 150;
        self.active = !self.folder.is_empty();
        if !self.active { return; }
        let alive = ask_timeout(&self.sock, "editor", "builder", "ls", 600).is_ok();
        if start && !alive {
            let f = self.folder.clone();
            self.start_game(&f, tx);
        } else {
            let _ = tx.send(LinkEvent::Connecting { reconnecting: false });
        }
        self.next_reconnect = Instant::now();
    }

    fn try_handshake(&mut self, tx: &Sender<LinkEvent>, wake: &dyn Fn()) {
        if !self.active || self.connected || Instant::now() < self.next_reconnect { return; }
        let start = Instant::now();
        match ask_timeout(&self.sock, "editor", "builder", "help", 1500) {
            Ok(reply) => {
                self.connected = true;
                self.backoff_ms = 150;
                self.known_schemas.clear();
                let ms = start.elapsed().as_secs_f32() * 1000.0;
                let _ = tx.send(LinkEvent::Connected { latency_ms: ms });
                let (verbs, comps) = parse_help_index(&reply);
                let _ = tx.send(LinkEvent::HelpIndex { verbs });
                for c in comps {
                    self.fetch_schema(&c, tx);
                }
                // Prime `changes` baseline so subsequent polls only emit new deltas.
                let _ = ask_timeout(&self.sock, "editor", "builder", "changes", 1500);
                self.poll_fast(tx);
                self.poll_slow(tx);
                self.shot_want = Some((None, 512));
                self.next_poll = Instant::now() + Duration::from_millis(250);
                self.next_slow_poll = Instant::now() + Duration::from_millis(600);
                wake();
            }
            Err(_) => {
                let _ = tx.send(LinkEvent::Connecting { reconnecting: self.backoff_ms > 150 });
                self.backoff_ms = (self.backoff_ms * 2).min(1200);
                self.next_reconnect = Instant::now() + Duration::from_millis(self.backoff_ms);
            }
        }
    }

    fn mark_disconnected(&mut self, why: String, tx: &Sender<LinkEvent>, wake: &dyn Fn()) {
        if self.connected {
            self.connected = false;
            self.backoff_ms = 150;
            self.next_reconnect = Instant::now() + Duration::from_millis(self.backoff_ms);
            let _ = tx.send(LinkEvent::Disconnected { why });
            wake();
        }
    }

    fn fetch_schema(&mut self, comp: &str, tx: &Sender<LinkEvent>) {
        if let Ok(reply) = ask_timeout(&self.sock, "editor", "builder", &format!("help {comp}"), 1500) {
            if let Some(sc) = parse_schema(&reply) {
                self.known_schemas.insert(comp.to_string());
                let _ = tx.send(LinkEvent::Schema(sc));
            }
        }
    }

    fn poll_fast(&mut self, tx: &Sender<LinkEvent>) -> bool {
        let Ok(raw_ov) = ask_timeout(&self.sock, "editor", "builder", "ls", 1500) else {
            return false;
        };
        let tick = raw_ov
            .lines()
            .next()
            .and_then(|l| l.strip_prefix("tick "))
            .and_then(|r| r.split(',').next())
            .and_then(|n| n.trim().parse::<u64>().ok())
            .unwrap_or(0);
        let Ok(all_text) = ask_paged(&self.sock, "ls *", 2000) else {
            return false;
        };
        let entities = parse_ls_entities(&all_text);
        // Discover schemas for components that a script invented while running.
        let mut new_comps = Vec::new();
        for e in &entities {
            for c in e.components.keys() {
                if !self.known_schemas.contains(c) && !new_comps.contains(c) {
                    new_comps.push(c.clone());
                }
            }
        }
        for c in new_comps {
            self.fetch_schema(&c, tx);
        }
        let _ = tx.send(LinkEvent::Entities { entities, tick });
        if let Ok(ch) = ask_timeout(&self.sock, "editor", "builder", "changes", 1500) {
            let diffs = parse_changes(&ch);
            if !diffs.is_empty() {
                let _ = tx.send(LinkEvent::Changes(diffs));
            }
        }
        true
    }

    fn poll_slow(&mut self, tx: &Sender<LinkEvent>) -> bool {
        let Ok(perf_raw) = ask_timeout(&self.sock, "editor", "builder", "perf", 1500) else {
            return false;
        };
        if let Some(sample) = parse_perf(&perf_raw) {
            let _ = tx.send(LinkEvent::Perf(sample));
        }
        if let Ok(log_raw) = ask_timeout(&self.sock, "editor", "builder", "log 80", 1500) {
            let _ = tx.send(LinkEvent::Log(parse_log(&log_raw)));
        }
        if let Ok(help_raw) = ask_timeout(&self.sock, "editor", "builder", "help", 1500) {
            let (_, comps) = parse_help_index(&help_raw);
            for c in comps {
                if !self.known_schemas.contains(&c) {
                    self.fetch_schema(&c, tx);
                }
            }
        }
        true
    }

    fn run_shot(&mut self, from: Option<String>, width: u32, tx: &Sender<LinkEvent>) {
        let start = Instant::now();
        let cmd = match from.as_deref().filter(|s| !s.is_empty()) {
            Some(cam) => format!("shot {cam} {width}"),
            None => format!("shot {width}"),
        };
        let Ok(reply) = ask_timeout(&self.sock, "editor", "builder", &cmd, 6000) else {
            return;
        };
        let Some(info) = parse_shot(&reply) else {
            if reply.contains("ERROR") {
                let _ = tx.send(LinkEvent::Error(reply));
            }
            return;
        };
        if let Ok(bytes) = std::fs::read(&info.path) {
            if let Ok(img) = aero_codec::decode_png(&bytes, MAX_IMG_BYTES) {
                let ms = start.elapsed().as_secs_f32() * 1000.0;
                let _ = tx.send(LinkEvent::ShotImage {
                    width: img.width,
                    height: img.height,
                    rgba: img.pixels,
                    ms,
                });
                self.last_shot_at = Instant::now();
            }
        }
    }

    fn load_thumbs(&mut self, assets: Vec<AssetEntry>, tx: &Sender<LinkEvent>, wake: &dyn Fn()) {
        for a in assets {
            if a.kind != AssetKind::Image || self.thumb_done.contains(&a.rel_path) {
                continue;
            }
            self.thumb_done.insert(a.rel_path.clone());
            if let Some((w, h, rgba)) = decode_thumb(&a.abs_path, THUMB_SIZE) {
                let _ = tx.send(LinkEvent::Thumb { rel_path: a.rel_path, width: w, height: h, rgba });
                wake();
            }
        }
    }
}

fn worker(rx: Receiver<LinkReq>, tx: Sender<LinkEvent>, wake: impl Fn() + Send + 'static) {
    let mut w = Worker::new();
    loop {
        let wait = if w.connected { Duration::from_millis(25) } else { Duration::from_millis(80) };
        match rx.recv_timeout(wait) {
            Ok(req) => {
                if !handle_req(&mut w, req, &tx, &wake) {
                    w.kill_child();
                    return;
                }
                while let Ok(more) = rx.try_recv() {
                    if !handle_req(&mut w, more, &tx, &wake) {
                        w.kill_child();
                        return;
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                w.kill_child();
                return;
            }
        }
        // Drain any remaining try_recv check when idle.
        match rx.try_recv() {
            Ok(req) => {
                if !handle_req(&mut w, req, &tx, &wake) {
                    w.kill_child();
                    return;
                }
            }
            Err(TryRecvError::Disconnected) => {
                w.kill_child();
                return;
            }
            Err(TryRecvError::Empty) => {}
        }

        if !w.connected {
            w.try_handshake(&tx, &wake);
            continue;
        }
        if let Some((from, width)) = w.shot_want.take() {
            w.run_shot(from, width, &tx);
            wake();
        }
        let now = Instant::now();
        if now >= w.next_poll {
            if !w.poll_fast(&tx) {
                w.mark_disconnected("live link stopped answering".into(), &tx, &wake);
                continue;
            }
            w.next_poll = now + Duration::from_millis(260);
            wake();
        }
        if now >= w.next_slow_poll {
            if !w.poll_slow(&tx) {
                w.mark_disconnected("live link stopped answering".into(), &tx, &wake);
                continue;
            }
            w.next_slow_poll = now + Duration::from_millis(700);
            wake();
        }
        if w.last_shot_at.elapsed() >= Duration::from_millis(900) {
            w.run_shot(None, 512, &tx);
            wake();
        }
    }
}

fn handle_req(w: &mut Worker, req: LinkReq, tx: &Sender<LinkEvent>, wake: &dyn Fn()) -> bool {
    match req {
        LinkReq::Shutdown => return false,
        LinkReq::Disconnect => {
            w.active = false;
            w.connected = false;
            w.kill_child();
            let _ = tx.send(LinkEvent::Disconnected { why: "disconnected".into() });
            wake();
        }
        LinkReq::Connect { folder, start_game } => {
            w.connect_folder(folder, start_game, tx);
            wake();
        }
        LinkReq::RestartGame { folder } => {
            let f = if folder.is_empty() { w.folder.clone() } else { folder };
            w.connect_folder(f, true, tx);
            wake();
        }
        LinkReq::Shot { from, width } => {
            w.shot_want = Some((from, width));
        }
        LinkReq::LoadThumbs { assets } => {
            w.load_thumbs(assets, tx, wake);
        }
        LinkReq::Command { text, from_console } => {
            if !w.connected {
                let _ = tx.send(LinkEvent::Error("not connected to a running game".into()));
                wake();
                return true;
            }
            match ask_timeout(&w.sock, "editor", "builder", &text, 5000) {
                Ok(reply) => {
                    if from_console {
                        let _ = tx.send(LinkEvent::Console { sent: text.clone(), reply: reply.clone() });
                    } else if reply.contains("ERROR") {
                        let _ = tx.send(LinkEvent::Error(reply));
                    }
                    // Refresh entity state promptly after any edit command.
                    w.next_poll = Instant::now();
                    if w.shot_want.is_none() {
                        w.last_shot_at = Instant::now() - Duration::from_secs(2);
                    }
                    wake();
                }
                Err(why) => {
                    w.mark_disconnected(why, tx, wake);
                }
            }
        }
    }
    true
}

/// Framed request matching `aero_live::ask` with socket timeouts so a hung game can't freeze us.
pub fn ask_timeout(path: &str, who: &str, role: &str, commands: &str, timeout_ms: u64) -> Result<String, String> {
    let mut stream = aero_live::connect(path)?;
    let dur = Some(Duration::from_millis(timeout_ms));
    let _ = stream.set_read_timeout(dur);
    let _ = stream.set_write_timeout(dur);
    let msg = format!("{who} {role}\n{commands}");
    if msg.len() > MOST_BYTES {
        return Err("command exceeds 1 MiB".into());
    }
    stream.write_all(&(msg.len() as u32).to_le_bytes()).map_err(|e| e.to_string())?;
    stream.write_all(msg.as_bytes()).map_err(|e| e.to_string())?;
    let mut head = [0u8; 4];
    read_exact_retry(&mut stream, &mut head).map_err(|e| e.to_string())?;
    let size = u32::from_le_bytes(head) as usize;
    if size > MOST_BYTES {
        return Err("oversized live reply".into());
    }
    let mut buf = vec![0u8; size];
    read_exact_retry(&mut stream, &mut buf).map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&buf).to_string())
}

fn read_exact_retry(stream: &mut aero_live::Stream, mut out: &mut [u8]) -> std::io::Result<()> {
    while !out.is_empty() {
        match stream.read(out) {
            Ok(0) => return Err(std::io::Error::new(ErrorKind::UnexpectedEof, "game closed link")),
            Ok(n) => out = &mut out[n..],
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn ask_paged(path: &str, cmd: &str, timeout_ms: u64) -> Result<String, String> {
    let mut raw = ask_timeout(path, "editor", "builder", cmd, timeout_ms)?;
    let mut out = String::new();
    for _ in 0..32 {
        let (chunk, more) = split_more(&raw);
        out.push_str(chunk);
        out.push('\n');
        if !more { break; }
        raw = ask_timeout(path, "editor", "builder", "more", timeout_ms)?;
    }
    Ok(out)
}

fn decode_thumb(path: &str, max_dim: u32) -> Option<(u32, u32, Vec<u8>)> {
    let bytes = std::fs::read(path).ok()?;
    let ext = path.rsplit('.').next()?.to_ascii_lowercase();
    let (w, h, rgba) = match ext.as_str() {
        "png" => {
            let img = aero_codec::decode_png(&bytes, MAX_IMG_BYTES).ok()?;
            (img.width, img.height, img.pixels)
        }
        "jpg" | "jpeg" => {
            let img = aero_codec::decode_jpeg(&bytes, MAX_IMG_BYTES).ok()?;
            (img.width, img.height, img.pixels)
        }
        "tga" => {
            let img = aero_codec::decode_tga(&bytes, MAX_IMG_BYTES).ok()?;
            (img.width, img.height, img.pixels)
        }
        "hdr" => {
            let img = aero_codec::decode_hdr(&bytes, MAX_IMG_BYTES).ok()?;
            let mut px = Vec::with_capacity((img.width * img.height * 4) as usize);
            for rgb in img.pixels.chunks_exact(3) {
                for c in rgb {
                    let tm = (c / (1.0 + c)).clamp(0.0, 1.0).powf(1.0 / 2.2);
                    px.push((tm * 255.0) as u8);
                }
                px.push(255);
            }
            (img.width, img.height, px)
        }
        _ => return None,
    };
    Some(downsample(w, h, &rgba, max_dim))
}

fn downsample(w: u32, h: u32, src: &[u8], max_dim: u32) -> (u32, u32, Vec<u8>) {
    if w <= max_dim && h <= max_dim {
        return (w, h, src.to_vec());
    }
    let scale = (max_dim as f32 / w.max(h) as f32).min(1.0);
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let nh = ((h as f32 * scale).round() as u32).max(1);
    let mut dst = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        let sy = (y * h / nh).min(h - 1);
        for x in 0..nw {
            let sx = (x * w / nw).min(w - 1);
            let si = ((sy * w + sx) * 4) as usize;
            let di = ((y * nw + x) * 4) as usize;
            dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
        }
    }
    (nw, nh, dst)
}

fn locate_aero_run() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let near = dir.join(format!("aero-run{}", std::env::consts::EXE_SUFFIX));
            if near.is_file() { return Some(near); }
        }
    }
    for rel in [
        "target/core/release/aero-run",
        "target/core/debug/aero-run",
        "../target/core/release/aero-run",
        "../target/core/debug/aero-run",
        "target/release/aero-run",
        "target/debug/aero-run",
    ] {
        let p = PathBuf::from(format!("{rel}{}", std::env::consts::EXE_SUFFIX));
        if p.is_file() { return Some(p); }
    }
    None
}

fn locate_shaders(folder: &Path) -> Option<PathBuf> {
    for p in [
        folder.join("shaders"),
        folder.join("../shaders"),
        folder.join("../../shaders"),
        PathBuf::from("shaders"),
        PathBuf::from("../shaders"),
    ] {
        if p.is_dir() { return Some(p); }
    }
    None
}
