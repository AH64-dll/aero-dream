//! Non-blocking `Assets` manager: background `aero_jobs::Pool` conversion, hot reload, LRU budget.
use crate::cache::DiskCache;
use crate::convert::{load_and_convert, ConvertOutcome};
use crate::index::FolderIndex;
use crate::manifest::StatManifest;
use crate::model_tex::{TextureCook, TextureJob};
use crate::types::*;
use aero_jobs::Pool;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

struct LoadReq {
    handle: Handle,
    rel_path: String,
    abs_path: PathBuf,
    is_reload: bool,
}

enum WorkerEvent {
    Loaded { handle: Handle, is_reload: bool, outcome: ConvertOutcome },
    Failed { handle: Handle, is_reload: bool, error: AssetError },
    Removed { rel_path: String },
    Picture { name: String, made: std::result::Result<PathBuf, String> },
}

/// A picture on its way to the GPU.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PictureFile {
    /// The material has none.
    #[default]
    None,
    Waiting,
    Ready(PathBuf),
    Broken(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    mtime: Option<SystemTime>,
    #[cfg(unix)]
    ino: u64,
    #[cfg(unix)]
    ctime_nsec: i64,
}

struct WatchedEntry {
    handle: Handle,
    abs_path: PathBuf,
    stamp: Option<FileStamp>,
}

struct Slot {
    rel_path: String,
    state: AssetState,
    asset: LoadedAsset,
    report: String,
    error: Option<AssetError>,
    last_used: u64,
    pinned: u32,
    bytes: usize,
    fingerprint: Option<[u8; 32]>,
    /// Counts what was loaded in its place.
    version: u32,
    file: Option<PathBuf>,
}

/// Drop-in asset manager: non-blocking `get()`, content-hash cache, hot reload (<= 300 ms), LRU budget.
pub struct Assets {
    folder: PathBuf,
    index: FolderIndex,
    slots: Vec<Slot>,
    by_rel: BTreeMap<String, Handle>,
    by_query: BTreeMap<String, Handle>,
    req_tx: Sender<LoadReq>,
    pictures: BTreeMap<String, PictureFile>,
    picture_tx: Sender<TextureJob>,
    picture_thread: Option<JoinHandle<()>>,
    evt_rx: Receiver<WorkerEvent>,
    watched: Arc<Mutex<BTreeMap<String, WatchedEntry>>>,
    manifest: Arc<Mutex<StatManifest>>,
    manifest_path: PathBuf,
    stop: Arc<AtomicBool>,
    worker_thread: Option<JoinHandle<()>>,
    watch_thread: Option<JoinHandle<()>>,
    clock: u64,
    budget_bytes: usize,
    stats: AssetStats,
}

impl Assets {
    /// Opens `folder` backed by `cache` directory, starting background conversion & 50 ms hot-reload threads.
    pub fn new(folder: impl Into<PathBuf>, cache: impl Into<PathBuf>) -> Self {
        let folder = folder.into();
        let cache = DiskCache::new(cache);
        let manifest_path = cache.root.join("manifest.bin");
        let manifest = Arc::new(Mutex::new(StatManifest::load(&manifest_path)));
        let index = FolderIndex::scan(&folder);
        let (req_tx, req_rx) = mpsc::channel::<LoadReq>();
        let (evt_tx, evt_rx) = mpsc::channel::<WorkerEvent>();
        let stop = Arc::new(AtomicBool::new(false));
        let watched: Arc<Mutex<BTreeMap<String, WatchedEntry>>> =
            Arc::new(Mutex::new(BTreeMap::new()));

        let picture_cache = cache.clone();
        let worker_tx = evt_tx.clone();
        let worker_stop = stop.clone();
        let worker_manifest = manifest.clone();
        let worker_thread = std::thread::spawn(move || {
            let pool = Pool::for_this_machine();
            while !worker_stop.load(Ordering::Acquire) {
                let req = match req_rx.recv_timeout(Duration::from_millis(25)) {
                    Ok(r) => r,
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                };
                match load_and_convert(&req.abs_path, &req.rel_path, &cache, &worker_manifest, &pool) {
                    Ok(outcome) => {
                        let _ = worker_tx.send(WorkerEvent::Loaded {
                            handle: req.handle,
                            is_reload: req.is_reload,
                            outcome,
                        });
                    }
                    Err(error) => {
                        let _ = worker_tx.send(WorkerEvent::Failed {
                            handle: req.handle,
                            is_reload: req.is_reload,
                            error,
                        });
                    }
                }
            }
        });

        // Pictures take much longer than triangles, so they wait in a line of their own.
        let (picture_tx, picture_rx) = mpsc::channel::<TextureJob>();
        let (made_tx, picture_stop, picture_cache) = (evt_tx.clone(), stop.clone(), picture_cache);
        let picture_thread = std::thread::spawn(move || {
            let pool = Pool::for_this_machine();
            let mut cook = TextureCook::default();
            while !picture_stop.load(Ordering::Acquire) {
                match picture_rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(job) => {
                        for (name, made) in cook.run(&job, &picture_cache, &pool) {
                            let _ = made_tx.send(WorkerEvent::Picture { name, made });
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => cook.rest(),
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });

        let watch_tx = evt_tx;
        let watch_req_tx = req_tx.clone();
        let watch_stop = stop.clone();
        let watch_map = watched.clone();
        let watch_thread = std::thread::spawn(move || {
            while !watch_stop.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(50));
                if watch_stop.load(Ordering::Acquire) {
                    break;
                }
                let mut map = watch_map.lock().unwrap();
                for (rel, entry) in map.iter_mut() {
                    let cur = stat_file(&entry.abs_path);
                    match (entry.stamp, cur) {
                        (Some(_), None) => {
                            entry.stamp = None;
                            let _ = watch_tx.send(WorkerEvent::Removed { rel_path: rel.clone() });
                        }
                        (prev, Some(now)) if prev != Some(now) => {
                            entry.stamp = Some(now);
                            let _ = watch_req_tx.send(LoadReq {
                                handle: entry.handle,
                                rel_path: rel.clone(),
                                abs_path: entry.abs_path.clone(),
                                is_reload: true,
                            });
                        }
                        _ => {}
                    }
                }
            }
        });

        Self {
            folder,
            index,
            slots: Vec::new(),
            by_rel: BTreeMap::new(),
            by_query: BTreeMap::new(),
            req_tx,
            pictures: BTreeMap::new(),
            picture_tx,
            picture_thread: Some(picture_thread),
            evt_rx,
            watched,
            manifest,
            manifest_path,
            stop,
            worker_thread: Some(worker_thread),
            watch_thread: Some(watch_thread),
            clock: 1,
            budget_bytes: usize::MAX,
            stats: AssetStats::default(),
        }
    }

    pub fn set_budget_bytes(&mut self, bytes: usize) {
        self.budget_bytes = bytes;
        self.enforce_budget();
    }

    pub fn rescan(&mut self) {
        self.index = FolderIndex::scan(&self.folder);
    }

    pub fn clashes(&self) -> Vec<Vec<String>> {
        self.index.clashes()
    }

    /// Whether a name finds a file, without loading it.
    pub fn has(&self, name: &str) -> bool {
        self.index.resolve(name).is_ok()
    }

    /// Where the file behind a name is.
    pub fn path(&self, name: &str) -> Option<PathBuf> {
        self.index.resolve(name).ok().map(|e| e.abs_path.clone())
    }

    /// All files whose names end in one of these, in the order of their names.
    pub fn files(&self, ends: &[&str]) -> Vec<PathBuf> {
        let fits = |f: &&crate::index::IndexedFile| ends.iter().any(|end| f.file_lower.ends_with(end));
        self.index.entries.iter().filter(fits).map(|f| f.abs_path.clone()).collect()
    }

    pub fn indexed_count(&self) -> usize {
        self.index.entries.len()
    }

    /// Never blocks: returns a `Handle` immediately with a stand-in while converting on the job pool.
    pub fn get(&mut self, name: &str) -> Handle {
        self.clock += 1;
        if let Some(&h) = self.by_query.get(name) {
            let slot = &mut self.slots[h.0 as usize];
            slot.last_used = self.clock;
            if slot.state == AssetState::Ready && slot.asset.is_stand_in() {
                // Evicted earlier: reload from cache/disk transparently.
                let abs = self.folder.join(&slot.rel_path);
                slot.state = AssetState::Loading;
                let _ = self.req_tx.send(LoadReq {
                    handle: h,
                    rel_path: slot.rel_path.clone(),
                    abs_path: abs,
                    is_reload: false,
                });
            }
            return h;
        }
        let resolved = match self.index.resolve(name) {
            Ok(e) => e.clone(),
            Err(err) => {
                // Re-scan once in case a brand new file was dropped in after startup.
                self.index = FolderIndex::scan(&self.folder);
                match self.index.resolve(name) {
                    Ok(e) => e.clone(),
                    Err(_) => {
                        let h = Handle(self.slots.len() as u32);
                        self.slots.push(Slot {
                            rel_path: name.to_string(),
                            state: AssetState::Failed(err.clone()),
                            asset: stand_in_for(None),
                            report: format!("{name}: failed ({err})"),
                            error: Some(err),
                            last_used: self.clock,
                            pinned: 0,
                            bytes: 0,
                            fingerprint: None,
                            version: 0,
                            file: None,
                        });
                        return h;
                    }
                }
            }
        };
        if let Some(&h) = self.by_rel.get(&resolved.rel_path) {
            self.by_query.insert(name.to_string(), h);
            self.slots[h.0 as usize].last_used = self.clock;
            return h;
        }
        let h = Handle(self.slots.len() as u32);
        let hint_kind = guess_hint_kind(&resolved.rel_path);
        self.slots.push(Slot {
            rel_path: resolved.rel_path.clone(),
            state: AssetState::Loading,
            asset: stand_in_for(hint_kind),
            report: format!("{}: loading", resolved.rel_path),
            error: None,
            last_used: self.clock,
            pinned: 0,
            bytes: 0,
            fingerprint: None,
            version: 0,
            file: None,
        });
        self.by_rel.insert(resolved.rel_path.clone(), h);
        self.by_query.insert(name.to_string(), h);
        self.watched.lock().unwrap().insert(
            resolved.rel_path.clone(),
            WatchedEntry {
                handle: h,
                abs_path: resolved.abs_path.clone(),
                stamp: stat_file(&resolved.abs_path),
            },
        );
        let _ = self.req_tx.send(LoadReq {
            handle: h,
            rel_path: resolved.rel_path,
            abs_path: resolved.abs_path,
            is_reload: false,
        });
        h
    }

    /// Drains finished background conversions and hot-reload events, then enforces byte budget.
    pub fn poll(&mut self) {
        while let Ok(evt) = self.evt_rx.try_recv() {
            match evt {
                WorkerEvent::Loaded { handle, is_reload, outcome, .. } => {
                    let slot = &mut self.slots[handle.0 as usize];
                    let same_fp = slot.fingerprint == Some(outcome.bytes_fingerprint);
                    if outcome.cache_hit {
                        self.stats.cache_hits += 1;
                    } else {
                        self.stats.cache_misses += 1;
                    }
                    if is_reload && !same_fp {
                        self.stats.reloads += 1;
                    }
                    let new_bytes = outcome.asset.byte_size();
                    self.stats.resident_bytes = self.stats.resident_bytes.saturating_sub(slot.bytes);
                    slot.bytes = new_bytes;
                    self.stats.resident_bytes += new_bytes;
                    slot.asset = outcome.asset;
                    slot.report = outcome.report;
                    slot.error = None;
                    slot.state = AssetState::Ready;
                    slot.fingerprint = Some(outcome.bytes_fingerprint);
                    slot.version += 1;
                    slot.file = outcome.file;
                }
                WorkerEvent::Picture { name, made } => {
                    let state = made.map_or_else(PictureFile::Broken, PictureFile::Ready);
                    self.pictures.insert(name, state);
                }
                WorkerEvent::Failed { handle, is_reload, error, .. } => {
                    let slot = &mut self.slots[handle.0 as usize];
                    if is_reload && !slot.asset.is_stand_in() {
                        // Broken new version keeps the old working asset alive!
                        self.stats.failed_reloads += 1;
                        slot.error = Some(error);
                    } else {
                        slot.state = AssetState::Failed(error.clone());
                        slot.report = format!("{}: failed ({error})", slot.rel_path);
                        slot.error = Some(error);
                    }
                }
                WorkerEvent::Removed { rel_path } => {
                    if let Some(&h) = self.by_rel.get(&rel_path) {
                        let slot = &mut self.slots[h.0 as usize];
                        self.stats.resident_bytes = self.stats.resident_bytes.saturating_sub(slot.bytes);
                        slot.bytes = 0;
                        slot.asset = stand_in_for(guess_hint_kind(&rel_path));
                        slot.state = AssetState::Removed;
                        slot.report = format!("{rel_path}: removed");
                        slot.fingerprint = None;
                    }
                }
            }
        }
        self.recount_resident();
        self.enforce_budget();
    }

    /// Waits until all currently queued loads finish (bounded timeout, useful for tests & benches).
    pub fn wait_idle(&mut self, timeout: Duration) {
        let start = std::time::Instant::now();
        loop {
            self.poll();
            let pending = self.slots.iter().any(|s| s.state == AssetState::Loading);
            if !pending || start.elapsed() >= timeout {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let _ = self.manifest.lock().unwrap().save(&self.manifest_path);
    }

    /// Waits for one asset, for those who can't go on without it. False if it takes longer than `most`.
    pub fn wait(&mut self, h: Handle, most: Duration) -> bool {
        let start = std::time::Instant::now();
        loop {
            self.poll();
            if self.state(h) != Some(&AssetState::Loading) {
                return true;
            }
            if start.elapsed() >= most {
                return false;
            }
            std::thread::sleep(Duration::from_micros(500));
        }
    }

    /// Goes up whenever another version of the file has been loaded.
    pub fn version(&self, h: Handle) -> u32 {
        self.slots.get(h.0 as usize).map_or(0, |s| s.version)
    }

    /// The `ATEX` file of a picture, for the GPU.
    pub fn file(&self, h: Handle) -> Option<&Path> {
        self.slots.get(h.0 as usize)?.file.as_deref()
    }

    /// The pictures of one of a model's materials: colour, normal, surface and glow. The first call sets the work going.
    pub fn material_pictures(&mut self, h: Handle, material: u32) -> [PictureFile; 4] {
        const NONE: [PictureFile; 4] = [PictureFile::None, PictureFile::None, PictureFile::None, PictureFile::None];
        let Some(slot) = self.slots.get(h.0 as usize) else { return NONE };
        let LoadedAsset::Model(model) = &slot.asset else { return NONE };
        let wanted = model.cooked.material_textures(material);
        let names = wanted.map(|t| t.map(|t| t.file_name(&model.key)));
        if names.iter().flatten().any(|n| !self.pictures.contains_key(n)) {
            for name in names.iter().flatten() {
                self.pictures.entry(name.clone()).or_insert(PictureFile::Waiting);
            }
            let path = self.folder.join(&slot.rel_path);
            let _ = self.picture_tx.send(TextureJob { key: model.key.clone(), path, model: model.model.clone(), wanted });
        }
        names.map(|n| n.map_or(PictureFile::None, |n| self.pictures[&n].clone()))
    }

    pub fn model_cooked(&self, h: Handle) -> Option<&crate::amod::CookedModelData> {
        match self.asset(h)? {
            LoadedAsset::Model(m) => Some(&m.cooked),
            _ => None,
        }
    }

    pub fn pin(&mut self, h: Handle) {
        if let Some(slot) = self.slots.get_mut(h.0 as usize) {
            slot.pinned = slot.pinned.saturating_add(1);
        }
    }

    pub fn unpin(&mut self, h: Handle) {
        if let Some(slot) = self.slots.get_mut(h.0 as usize) {
            slot.pinned = slot.pinned.saturating_sub(1);
        }
    }

    pub fn state(&self, h: Handle) -> Option<&AssetState> {
        self.slots.get(h.0 as usize).map(|s| &s.state)
    }

    pub fn asset(&self, h: Handle) -> Option<&LoadedAsset> {
        self.slots.get(h.0 as usize).map(|s| &s.asset)
    }

    pub fn report(&self, h: Handle) -> Option<&str> {
        self.slots.get(h.0 as usize).map(|s| s.report.as_str())
    }

    pub fn error(&self, h: Handle) -> Option<&AssetError> {
        self.slots.get(h.0 as usize).and_then(|s| s.error.as_ref())
    }

    pub fn all_reports(&self) -> Vec<&str> {
        self.slots.iter().map(|s| s.report.as_str()).collect()
    }

    pub fn stats(&self) -> AssetStats {
        self.stats
    }

    fn recount_resident(&mut self) {
        let mut total = 0usize;
        let mut count = 0usize;
        for s in &self.slots {
            if !s.asset.is_stand_in() {
                total += s.bytes;
                count += 1;
            }
        }
        self.stats.resident_bytes = total;
        self.stats.resident_assets = count;
    }

    fn enforce_budget(&mut self) {
        if self.stats.resident_bytes <= self.budget_bytes {
            return;
        }
        let mut candidates: Vec<(u64, usize)> = self
            .slots
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.asset.is_stand_in() && s.pinned == 0 && s.bytes > 0)
            .map(|(i, s)| (s.last_used, i))
            .collect();
        candidates.sort_by_key(|&(used, idx)| (used, idx));
        for (_, idx) in candidates {
            if self.stats.resident_bytes <= self.budget_bytes {
                break;
            }
            let slot = &mut self.slots[idx];
            self.stats.resident_bytes = self.stats.resident_bytes.saturating_sub(slot.bytes);
            slot.bytes = 0;
            slot.asset = stand_in_for(guess_hint_kind(&slot.rel_path));
            self.stats.evictions += 1;
        }
        self.recount_resident();
    }
}

impl Drop for Assets {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.watch_thread.take() {
            let _ = t.join();
        }
        if let Some(t) = self.picture_thread.take() {
            let _ = t.join();
        }
        if let Some(t) = self.worker_thread.take() {
            let _ = t.join();
        }
        let _ = self.manifest.lock().unwrap().save(&self.manifest_path);
    }
}

fn stat_file(path: &Path) -> Option<FileStamp> {
    let m = std::fs::metadata(path).ok()?;
    if !m.is_file() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        return Some(FileStamp {
            len: m.len(),
            mtime: m.modified().ok(),
            ino: m.ino(),
            ctime_nsec: m.ctime_nsec(),
        });
    }
    #[cfg(not(unix))]
    Some(FileStamp { len: m.len(), mtime: m.modified().ok() })
}

fn guess_hint_kind(rel: &str) -> Option<AssetKind> {
    let ext = rel.rsplit('.').next()?.to_ascii_lowercase();
    match ext.as_str() {
        "glb" => Some(AssetKind::Glb),
        "gltf" => Some(AssetKind::Gltf),
        "obj" => Some(AssetKind::Obj),
        "png" | "jpg" | "jpeg" | "hdr" | "tga" => Some(AssetKind::Png),
        "wav" | "ogg" => Some(AssetKind::Wav),
        "ttf" | "otf" => Some(AssetKind::Ttf),
        "proc" => Some(AssetKind::ProcMaterial),
        "json" => Some(AssetKind::Json),
        "lvl" | "level" => Some(AssetKind::Level),
        _ => None,
    }
}
