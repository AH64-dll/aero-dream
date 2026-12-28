//! Background WAV/Ogg file loading, hot-reload watching, missing-file dedup, and Ogg block streaming.
use aero_audio::{AudioStream, SoundBuffer};
use aero_codec::{decode_ogg_vorbis, decode_wav, OggVorbisStream};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};

const MAX_DECODE_BYTES: usize = 32 * 1024 * 1024;
const STREAM_THRESHOLD_BYTES: u64 = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    mtime: Option<SystemTime>,
}

fn read_stamp(path: &Path) -> Option<FileStamp> {
    let md = fs::metadata(path).ok()?;
    Some(FileStamp { len: md.len(), mtime: md.modified().ok() })
}

/// Decoded load outcome pushed from the worker thread to `SoundSystem`.
pub enum LoadEvent {
    Ready { name: String, buffer: SoundBuffer, is_reload: bool },
    Missing { name: String },
    Error { name: String, reason: String },
}

enum WorkerCmd {
    Load { name: String, path: PathBuf, is_reload: bool },
    Stop,
}

/// Incremental `AudioStream` adapter decoding Ogg Vorbis audio in blocks on the audio thread.
pub struct OggFileStream {
    stream: OggVorbisStream,
    sr: f32,
    channels: usize,
    scratch: Vec<f32>,
}

impl OggFileStream {
    pub fn from_bytes(bytes: &[u8], sample_rate_hint: f32) -> Result<Self, String> {
        let mut stream = OggVorbisStream::new();
        stream.push(bytes).map_err(|e| e.to_string())?;
        let sr = stream.sample_rate().map_or(sample_rate_hint.max(8000.0), |r| (r as f32).max(8000.0));
        let channels = stream.channels().map_or(1, |c| (c as usize).max(1));
        Ok(Self { stream, sr, channels, scratch: vec![0.0f32; 1024] })
    }
}

impl AudioStream for OggFileStream {
    fn pull(&mut self, out: &mut [f32]) -> usize {
        if let Some(c) = self.stream.channels() { self.channels = (c as usize).max(1); }
        if let Some(r) = self.stream.sample_rate() { self.sr = (r as f32).max(8000.0); }
        let ch = self.channels.max(1);
        let max_frames = (self.scratch.len() / ch).min(out.len());
        if max_frames == 0 { return 0; }
        let want = max_frames * ch;
        let Ok(n) = self.stream.read_samples(&mut self.scratch[..want]) else { return 0 };
        if n == 0 { return 0; }
        let frames = (n / ch).min(out.len());
        let inv = 1.0 / ch as f32;
        for f in 0..frames {
            let base = f * ch;
            let mut sum = 0.0f32;
            for c in 0..ch { sum += self.scratch[base + c]; }
            out[f] = sum * inv;
        }
        frames
    }

    fn sample_rate(&self) -> f32 {
        self.sr
    }
}

/// Non-blocking file loader decoding `.wav`/`.ogg` off-thread and watching for modifications.
pub struct AsyncAudioLoader {
    root: PathBuf,
    req_tx: Sender<WorkerCmd>,
    evt_rx: Receiver<LoadEvent>,
    watched: BTreeMap<String, (PathBuf, FileStamp)>,
    pending: BTreeSet<String>,
    missing_once: BTreeSet<String>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    last_poll: std::time::Instant,
    pub log_lines: Vec<String>,
}

impl AsyncAudioLoader {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let (req_tx, req_rx) = mpsc::channel::<WorkerCmd>();
        let (evt_tx, evt_rx) = mpsc::channel::<LoadEvent>();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_w = Arc::clone(&stop);
        let worker = thread::Builder::new()
            .name("aero-sound-loader".into())
            .spawn(move || worker_loop(req_rx, evt_tx, stop_w))
            .ok();
        Self {
            root,
            req_tx,
            evt_rx,
            watched: BTreeMap::new(),
            pending: BTreeSet::new(),
            missing_once: BTreeSet::new(),
            stop,
            worker,
            last_poll: std::time::Instant::now(),
            log_lines: Vec::new(),
        }
    }

    /// True if `name` looks like a file path (`.wav` or `.ogg`).
    pub fn is_file_name(name: &str) -> bool {
        let low = name.to_ascii_lowercase();
        low.ends_with(".wav") || low.ends_with(".ogg")
    }

    /// Opens a long `.ogg` file as a streaming `AudioStream` if it exceeds the block-stream threshold.
    pub fn try_open_stream(&self, name: &str) -> Option<Box<dyn AudioStream>> {
        if !name.to_ascii_lowercase().ends_with(".ogg") {
            return None;
        }
        let path = self.resolve_path(name);
        let md = fs::metadata(&path).ok()?;
        if md.len() < STREAM_THRESHOLD_BYTES {
            return None;
        }
        let bytes = fs::read(&path).ok()?;
        let s = OggFileStream::from_bytes(&bytes, 48_000.0).ok()?;
        Some(Box::new(s))
    }

    fn resolve_path(&self, name: &str) -> PathBuf {
        // Only from the game's folder, or a level from somebody else could read any file.
        let is_inside = Path::new(name).components().all(|c| matches!(c, std::path::Component::Normal(_)));
        if !is_inside {
            return PathBuf::new();
        }
        let ends = ["", ".ogg", ".wav"];
        let all = ends.iter().flat_map(|end| ["", "sounds/", "music/"].map(|f| self.root.join(format!("{f}{name}{end}"))));
        all.into_iter().find(|p| p.is_file()).unwrap_or_else(|| self.root.join(name))
    }

    /// Requests an asynchronous load if not already pending or known missing.
    pub fn request(&mut self, name: &str) {
        if self.pending.contains(name) || self.missing_once.contains(name) {
            return;
        }
        let path = self.resolve_path(name);
        if let Some(stamp) = read_stamp(&path) {
            self.watched.insert(name.to_string(), (path.clone(), stamp));
            self.pending.insert(name.to_string());
            let _ = self.req_tx.send(WorkerCmd::Load {
                name: name.to_string(),
                path,
                is_reload: false,
            });
        } else {
            self.missing_once.insert(name.to_string());
            self.log_lines.push(format!("no sound '{name}' in the game's folder, and none is built in"));
        }
    }

    /// Checks watched files for changes and drains finished loads without blocking.
    pub fn poll(&mut self) -> Vec<LoadEvent> {
        if self.last_poll.elapsed() >= Duration::from_millis(120) {
            self.last_poll = std::time::Instant::now();
            let mut changed = Vec::new();
            for (name, (path, stamp)) in &mut self.watched {
                if let Some(now) = read_stamp(path) {
                    if now != *stamp && !self.pending.contains(name) {
                        *stamp = now;
                        changed.push((name.clone(), path.clone()));
                    }
                }
            }
            // What was missing may be there by now.
            let come: Vec<String> = self.missing_once.iter().filter(|n| !self.watched.contains_key(*n) && read_stamp(&self.resolve_path(n)).is_some()).cloned().collect();
            for name in come {
                self.missing_once.remove(&name);
                self.request(&name);
            }
            for (name, path) in changed {
                self.pending.insert(name.clone());
                let _ = self.req_tx.send(WorkerCmd::Load { name, path, is_reload: true });
            }
        }
        let mut out = Vec::new();
        while let Ok(evt) = self.evt_rx.try_recv() {
            match &evt {
                LoadEvent::Ready { name, .. } => { self.pending.remove(name); self.missing_once.remove(name); }
                LoadEvent::Missing { name } => {
                    self.pending.remove(name);
                    if self.missing_once.insert(name.clone()) {
                        self.log_lines.push(format!("no sound '{name}' in the game's folder, and none is built in"));
                    }
                }
                LoadEvent::Error { name, reason } => {
                    self.pending.remove(name);
                    if self.missing_once.insert(name.clone()) {
                        self.log_lines.push(format!("sound {name}: {reason}"));
                    }
                }
            }
            out.push(evt);
        }
        out
    }

    pub fn clear_state(&mut self) {
        self.watched.clear();
        self.pending.clear();
        self.missing_once.clear();
        self.log_lines.clear();
    }
}

impl Drop for AsyncAudioLoader {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.req_tx.send(WorkerCmd::Stop);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

fn worker_loop(rx: Receiver<WorkerCmd>, tx: Sender<LoadEvent>, stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::Acquire) {
        let Ok(cmd) = rx.recv() else { break };
        match cmd {
            WorkerCmd::Stop => break,
            WorkerCmd::Load { name, path, is_reload } => {
                let Ok(bytes) = fs::read(&path) else {
                    let _ = tx.send(LoadEvent::Missing { name });
                    continue;
                };
                let low = name.to_ascii_lowercase();
                let decoded = if low.ends_with(".wav") {
                    decode_wav(&bytes, MAX_DECODE_BYTES)
                } else if low.ends_with(".ogg") {
                    decode_ogg_vorbis(&bytes, MAX_DECODE_BYTES)
                } else {
                    let _ = tx.send(LoadEvent::Error { name, reason: "unsupported format".into() });
                    continue;
                };
                match decoded {
                    Ok(ab) => {
                        let frames = ab.samples.len() / ab.channels.max(1) as usize;
                        let buffer = SoundBuffer {
                            samples: ab.samples,
                            channels: ab.channels.max(1) as usize,
                            sample_rate: ab.sample_rate.max(1000) as f32,
                            loop_start: 0,
                            loop_end: frames,
                        };
                        let _ = tx.send(LoadEvent::Ready { name, buffer, is_reload });
                    }
                    Err(e) => {
                        let _ = tx.send(LoadEvent::Error { name, reason: e.to_string() });
                    }
                }
            }
        }
    }
}
