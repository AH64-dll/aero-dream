//! Background thread managing `aero-run`, the live link, polling, and image decoding.

use crate::link_io::{ask_paged, ask_timeout, decode_thumb, locate_aero_run, locate_shaders};
use crate::model::assets::AssetEntry;
use crate::model::commands::AssetKind;
use crate::model::parse::{
    ComponentSchema, DiffKind, DiffLine, EntityData, LogLine, PerfSample, parse_changes,
    parse_claim_conflict, parse_help_index, parse_log, parse_ls_entities, parse_perf, parse_schema,
    parse_shot, parse_vec3, fmt_vec,
};
use crate::model::terrain::{cmd_ground_at, parse_ground_at};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const MAX_IMG_BYTES: usize = 64 * 1024 * 1024;
const THUMB_SIZE: u32 = 56;
/// Idle cadence for `changes` polling (calm enough that 5,000 entities average <0.1 ms/frame).
const CHANGES_POLL_MS: u64 = 1800;
const SLOW_POLL_MS: u64 = 650;

/// What is put where the mouse let go of it.
#[derive(Clone)]
pub enum Dropped {
    Palette(&'static str),
    Asset(String, AssetKind),
}

#[derive(Clone)]
pub enum LinkReq {
    Connect { folder: String, start_game: bool },
    RestartGame { folder: String },
    Disconnect,
    RequestView,
    RefreshAll,
    Command { text: String, from_console: bool },
    /// Coalesced drag preview edit; `undo_prev` wraps it as `undo; <cmd>` for single-step undo.
    DragSet { undo_prev: bool, cmd: String },
    QueryGroundAt { x: f32, z: f32 },
    /// Finds what is under the mouse, so that things stand on tables and not on the ground below.
    SurfaceAt { from: [f32; 3], along: [f32; 3], fallback: [f32; 3], what: Dropped },
    Shot { width: u32 },
    PlayStep(String),
    LoadThumbs { assets: Vec<AssetEntry> },
    Shutdown,
}

pub enum LinkEvent {
    Connecting { reconnecting: bool },
    Starting,
    Connected { latency_ms: f32 },
    Latency(f32),
    Disconnected { why: String },
    ViewPath(PathBuf),
    HelpIndex { verbs: Vec<String> },
    Schema(ComponentSchema),
    Entities { entities: Vec<EntityData>, tick: u64 },
    EntityPatch { upsert: Vec<EntityData>, removed: Vec<String>, tick: u64 },
    GroundAt { x: f32, z: f32, height: f32, slope: f32, look: String },
    Surface { point: [f32; 3], what: Dropped },
    ClaimConflict { who: String, pattern: String },
    Perf(PerfSample),
    Log(Vec<LogLine>),
    Changes(Vec<DiffLine>),
    Console { sent: String, reply: String },
    Info(String),
    Error(String),
    ShotSaved { ms: f32 },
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

fn output_file(folder: &str) -> String {
    format!("{folder}/.aero/output")
}

struct Worker {
    folder: String,
    sock: String,
    child: Option<Child>,
    connected: bool,
    known_schemas: BTreeSet<String>,
    thumb_done: BTreeSet<String>,
    next_changes: Instant,
    next_slow: Instant,
    next_reconnect: Instant,
    backoff_ms: u64,
    shot_want: Option<u32>,
    pending_drag: Option<(bool, String)>,
    pending_ground: Option<(f32, f32)>,
    pending_play: Option<String>,
    active: bool,
    last_tick: u64,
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
            next_changes: now,
            next_slow: now,
            next_reconnect: now,
            backoff_ms: 150,
            shot_want: None,
            pending_drag: None,
            pending_ground: None,
            pending_play: None,
            active: false,
            last_tick: 0,
        }
    }

    fn kill_child(&mut self) {
        if let Some(mut c) = self.child.take() {
            // It writes down what lasts before it goes.
            let _ = ask_timeout(&self.sock, "editor", "builder", "quit", 600);
            for _ in 0..40 {
                if matches!(c.try_wait(), Ok(Some(_))) { return; }
                std::thread::sleep(Duration::from_millis(25));
            }
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    /// Hidden, since the editor shows what it sees. Its last words are in the file `output`, as when an agent starts it.
    fn start_game(&mut self, folder: &str, tx: &Sender<LinkEvent>) {
        self.kill_child();
        let Some(bin) = locate_aero_run() else {
            let _ = tx.send(LinkEvent::Error("no aero-run near the editor. Build it: cargo build --release -p aero-run".into()));
            return;
        };
        let _ = tx.send(LinkEvent::Starting);
        let mut cmd = Command::new(&bin);
        cmd.arg(folder).arg("--hidden").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let _ = std::fs::create_dir_all(format!("{folder}/.aero"));
        if let Ok((out, err)) = std::fs::File::create(output_file(folder)).and_then(|f| Ok((f.try_clone()?, f))) {
            cmd.stdout(out).stderr(err);
        }
        if let Some(sh) = locate_shaders(Path::new(folder)) {
            cmd.arg("--shaders").arg(sh);
        }
        // The game would open a console, since the editor has none.
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
        match cmd.spawn() {
            Ok(child) => self.child = Some(child),
            Err(e) => {
                let _ = tx.send(LinkEvent::Error(format!("failed to start aero-run: {e}")));
            }
        }
    }

    /// Says why the game that was started here is gone, once.
    fn watch_child(&mut self, tx: &Sender<LinkEvent>, wake: &dyn Fn()) {
        let Some(Ok(Some(_))) = self.child.as_mut().map(|c| c.try_wait()) else { return };
        self.child = None;
        let said = std::fs::read_to_string(output_file(&self.folder)).unwrap_or_default();
        let last: Vec<&str> = said.lines().filter(|l| !l.trim().is_empty()).collect();
        let last = last[last.len().saturating_sub(4)..].join("\n");
        let _ = tx.send(LinkEvent::Error(format!("the game ended. {last}")));
        wake();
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
        match ask_paged(&self.sock, "help", 1500, 16) {
            Ok(reply) => {
                self.connected = true;
                self.backoff_ms = 150;
                self.known_schemas.clear();
                let _ = tx.send(LinkEvent::Connected { latency_ms: 0.0 });
                let (verbs, comps) = parse_help_index(&reply);
                let _ = tx.send(LinkEvent::HelpIndex { verbs });
                for c in comps {
                    self.fetch_schema(&c, tx);
                }
                self.full_sync(tx);
                // Prime `changes` baseline once right after initial sync.
                let _ = ask_timeout(&self.sock, "editor", "builder", "changes", 1500);
                self.request_view(tx);
                self.poll_slow(tx);
                let now = Instant::now();
                self.next_changes = now + Duration::from_millis(CHANGES_POLL_MS);
                self.next_slow = now + Duration::from_millis(SLOW_POLL_MS);
                wake();
            }
            Err(_) => {
                let _ = tx.send(LinkEvent::Connecting { reconnecting: self.backoff_ms > 150 });
                self.backoff_ms = (self.backoff_ms * 2).min(1200);
                self.next_reconnect = Instant::now() + Duration::from_millis(self.backoff_ms);
            }
        }
    }

    fn request_view(&mut self, tx: &Sender<LinkEvent>) {
        match ask_timeout(&self.sock, "editor", "builder", "view", 1500) {
            Ok(reply) => {
                let path = reply.trim();
                if !path.is_empty() && !path.starts_with("ERROR") {
                    let _ = tx.send(LinkEvent::ViewPath(PathBuf::from(path)));
                } else if !path.is_empty() {
                    let _ = tx.send(LinkEvent::Error(path.to_string()));
                }
            }
            Err(e) => {
                let _ = tx.send(LinkEvent::Error(format!("view failed: {e}")));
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
        if let Ok(reply) = ask_paged(&self.sock, &format!("help {comp}"), 1500, 16) {
            if let Some(sc) = parse_schema(&reply) {
                self.known_schemas.insert(comp.to_string());
                let _ = tx.send(LinkEvent::Schema(sc));
            }
        }
    }

    fn fetch_overview_tick(&mut self) -> Option<u64> {
        let raw_ov = ask_timeout(&self.sock, "editor", "builder", "ls", 1500).ok()?;
        let tick = raw_ov
            .lines()
            .next()
            .and_then(|l| l.strip_prefix("tick "))
            .and_then(|r| r.split(',').next())
            .and_then(|n| n.trim().parse::<u64>().ok())
            .unwrap_or(self.last_tick);
        self.last_tick = tick;
        Some(tick)
    }

    fn discover_new_schemas(&mut self, entities: &[EntityData], tx: &Sender<LinkEvent>) {
        let mut new_comps = Vec::new();
        for e in entities {
            for c in e.components.keys() {
                if !self.known_schemas.contains(c) && !new_comps.contains(c) {
                    new_comps.push(c.clone());
                }
            }
        }
        for c in new_comps {
            self.fetch_schema(&c, tx);
        }
    }

    /// Full `ls *` fetch — ONLY called on connect or explicit user Refresh, never in a poll loop.
    fn full_sync(&mut self, tx: &Sender<LinkEvent>) -> bool {
        let Some(tick) = self.fetch_overview_tick() else {
            return false;
        };
        let Ok(all_text) = ask_paged(&self.sock, "ls *", 3000, 1024) else {
            return false;
        };
        let entities = parse_ls_entities(&all_text);
        self.discover_new_schemas(&entities, tx);
        let _ = tx.send(LinkEvent::Entities { entities, tick });
        true
    }

    /// Incremental poll: calls `changes` only, then `ls` ONLY for the entities that changed.
    fn poll_changes(&mut self, tx: &Sender<LinkEvent>) -> bool {
        let Ok(ch) = ask_timeout(&self.sock, "editor", "builder", "changes", 1500) else {
            return false;
        };
        let diffs = parse_changes(&ch);
        if diffs.is_empty() {
            return true;
        }
        let mut removed = Vec::new();
        let mut dirty = Vec::new();
        for d in &diffs {
            if d.entity.is_empty() { continue; }
            match d.kind {
                DiffKind::Removed => {
                    if !removed.contains(&d.entity) { removed.push(d.entity.clone()); }
                    dirty.retain(|n| n != &d.entity);
                }
                DiffKind::Added | DiffKind::Changed => {
                    removed.retain(|n| n != &d.entity);
                    if !dirty.contains(&d.entity) { dirty.push(d.entity.clone()); }
                }
            }
        }
        let mut upsert = Vec::new();
        for chunk in dirty.chunks(20) {
            let cmd = format!("ls {}", chunk.join(" "));
            if let Ok(raw) = ask_paged(&self.sock, &cmd, 1500, 32) {
                upsert.extend(parse_ls_entities(&raw));
            }
        }
        self.discover_new_schemas(&upsert, tx);
        let tick = self.fetch_overview_tick().unwrap_or(self.last_tick);
        let _ = tx.send(LinkEvent::EntityPatch { upsert, removed, tick });
        let _ = tx.send(LinkEvent::Changes(diffs));
        true
    }

    fn poll_slow(&mut self, tx: &Sender<LinkEvent>) -> bool {
        let t0 = Instant::now();
        let Ok(perf_raw) = ask_timeout(&self.sock, "editor", "builder", "perf", 1500) else {
            return false;
        };
        let rtt = t0.elapsed().as_secs_f32() * 1000.0;
        let _ = tx.send(LinkEvent::Latency(rtt));
        if let Some(sample) = parse_perf(&perf_raw) {
            let _ = tx.send(LinkEvent::Perf(sample));
        }
        if let Ok(log_raw) = ask_timeout(&self.sock, "editor", "builder", "log 80", 1500) {
            let _ = tx.send(LinkEvent::Log(parse_log(&log_raw)));
        }
        true
    }

    fn run_shot(&mut self, width: u32, tx: &Sender<LinkEvent>) {
        let start = Instant::now();
        let Ok(reply) = ask_timeout(&self.sock, "editor", "builder", &format!("shot {width}"), 6000) else {
            return;
        };
        let Some(info) = parse_shot(&reply) else {
            if reply.contains("ERROR") {
                let _ = tx.send(LinkEvent::Error(reply));
            }
            return;
        };
        let ms = start.elapsed().as_secs_f32() * 1000.0;
        let _ = tx.send(LinkEvent::ShotSaved { ms });
        let _ = tx.send(LinkEvent::Info(format!("saved shot {} ({}x{}, {:.0} ms)", info.path, info.width, info.height, ms)));
        // Sanity-check PNG readability without keeping a viewport copy.
        if let Ok(bytes) = std::fs::read(&info.path) {
            let _ = aero_codec::decode_png(&bytes, MAX_IMG_BYTES);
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
        let wait = if w.connected { Duration::from_millis(16) } else { Duration::from_millis(80) };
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
            w.watch_child(&tx, &wake);
            w.try_handshake(&tx, &wake);
            continue;
        }
        if let Some((undo_prev, cmd)) = w.pending_drag.take() {
            let wire = if undo_prev { format!("undo; {cmd}") } else { cmd };
            match ask_timeout(&w.sock, "editor", "builder", &wire, 2000) {
                Ok(reply) if reply.contains("ERROR") => {
                    if let Some((who, pattern)) = parse_claim_conflict(&reply) {
                        let _ = tx.send(LinkEvent::ClaimConflict { who, pattern });
                    }
                    let _ = tx.send(LinkEvent::Error(reply));
                    wake();
                }
                Err(why) => {
                    w.mark_disconnected(why, &tx, &wake);
                    continue;
                }
                _ => {}
            }
        }
        if let Some((gx, gz)) = w.pending_ground.take() {
            if let Ok(reply) = ask_timeout(&w.sock, "editor", "builder", &cmd_ground_at(gx, gz), 800) {
                if let Some((height, slope, look)) = parse_ground_at(&reply) {
                    let _ = tx.send(LinkEvent::GroundAt { x: gx, z: gz, height, slope, look });
                    wake();
                }
            }
        }
        if let Some(play_cmd) = w.pending_play.take() {
            if let Ok(reply) = ask_timeout(&w.sock, "editor", "builder", &play_cmd, 2500) {
                if reply.contains("ERROR") && !reply.contains("somebody else is playing") {
                    let _ = tx.send(LinkEvent::Info(reply));
                    wake();
                }
            }
        }
        if let Some(width) = w.shot_want.take() {
            w.run_shot(width, &tx);
            wake();
        }
        let now = Instant::now();
        if now >= w.next_changes {
            if !w.poll_changes(&tx) {
                w.mark_disconnected("live link stopped answering".into(), &tx, &wake);
                continue;
            }
            w.next_changes = now + Duration::from_millis(CHANGES_POLL_MS);
            wake();
        }
        if now >= w.next_slow {
            if !w.poll_slow(&tx) {
                w.mark_disconnected("live link stopped answering".into(), &tx, &wake);
                continue;
            }
            w.next_slow = now + Duration::from_millis(SLOW_POLL_MS);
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
        LinkReq::RequestView => {
            if w.connected {
                w.request_view(tx);
                wake();
            }
        }
        LinkReq::RefreshAll => {
            if w.connected {
                if w.full_sync(tx) {
                    if let Ok(help_raw) = ask_paged(&w.sock, "help", 1500, 16) {
                        let (verbs, comps) = parse_help_index(&help_raw);
                        let _ = tx.send(LinkEvent::HelpIndex { verbs });
                        for c in comps {
                            if !w.known_schemas.contains(&c) {
                                w.fetch_schema(&c, tx);
                            }
                        }
                    }
                    wake();
                }
            }
        }
        LinkReq::DragSet { undo_prev, cmd } => {
            // Preserve `undo_prev` if an earlier queued preview already wanted to undo.
            let keep_undo = w.pending_drag.as_ref().is_some_and(|p| p.0) || undo_prev;
            w.pending_drag = Some((keep_undo, cmd));
        }
        LinkReq::QueryGroundAt { x, z } => {
            w.pending_ground = Some((x, z));
        }
        LinkReq::SurfaceAt { from, along, fallback, what } => {
            let ask = format!("ray {} along {}", fmt_vec(&from), fmt_vec(&along));
            let reply = if w.connected { ask_timeout(&w.sock, "editor", "builder", &ask, 1500).ok() } else { None };
            let hit = reply.as_deref().and_then(|r| r.split_whitespace().find_map(|p| p.strip_prefix("at=")));
            let point = hit.map_or(fallback, |at| parse_vec3(at, fallback));
            let _ = tx.send(LinkEvent::Surface { point, what });
            wake();
        }
        LinkReq::Shot { width } => {
            w.shot_want = Some(width);
        }
        LinkReq::PlayStep(cmd) => {
            w.pending_play = Some(cmd);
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
                    if let Some((who, pattern)) = parse_claim_conflict(&reply) {
                        let _ = tx.send(LinkEvent::ClaimConflict { who, pattern });
                    }
                    if from_console {
                        let _ = tx.send(LinkEvent::Console { sent: text.clone(), reply: reply.clone() });
                    } else if reply.contains("ERROR") {
                        let _ = tx.send(LinkEvent::Error(reply));
                    }
                    // Check `changes` promptly after any edit command.
                    w.next_changes = Instant::now() + Duration::from_millis(50);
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
