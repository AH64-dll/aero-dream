//! Non-blocking `Assets` manager: sliced multi-core loader, hot reload, LRU budget.
use crate::cache::DiskCache;
use crate::index::FolderIndex;
use crate::manager_worker::{spawn_loader, spawn_watcher, stat_file, LoadReq, WatchedEntry, WorkerEvent};
use crate::manifest::StatManifest;
use crate::model_tex::{TextureCook, TextureJob};
use crate::paint_tex::{cook_painted_material, paint_atex_names, paint_cache_key};
use crate::types::*;
use aero_jobs::Pool;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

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
    picture_tx: Sender<crate::manager_worker::PictureTask>,
    picture_thread: Option<JoinHandle<()>>,
    evt_rx: Receiver<WorkerEvent>,
    watched: Arc<Mutex<BTreeMap<String, WatchedEntry>>>,
    manifest: Arc<Mutex<StatManifest>>,
    manifest_path: PathBuf,
    stop: Arc<AtomicBool>,
    wake: Arc<(Mutex<bool>, Condvar)>,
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
        let wake = Arc::new((Mutex::new(false), Condvar::new()));
        let watched: Arc<Mutex<BTreeMap<String, WatchedEntry>>> =
            Arc::new(Mutex::new(BTreeMap::new()));

        let picture_cache = cache.clone();
        let worker_thread = spawn_loader(
            req_rx,
            evt_tx.clone(),
            cache,
            manifest.clone(),
            watched.clone(),
            stop.clone(),
        );

        // Pictures take much longer than triangles, so they wait in a line of their own.
        let (picture_tx, picture_rx) = mpsc::channel::<crate::manager_worker::PictureTask>();
        let (made_tx, picture_stop, picture_cache) = (evt_tx.clone(), stop.clone(), picture_cache);
        let picture_thread = std::thread::spawn(move || {
            let pool = Pool::for_this_machine();
            let mut cook = TextureCook::default();
            while !picture_stop.load(Ordering::Acquire) {
                match picture_rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(crate::manager_worker::PictureTask::Model(job)) => {
                        for (name, made) in cook.run(&job, &picture_cache, &pool) {
                            let _ = made_tx.send(WorkerEvent::Picture { name, made });
                        }
                    }
                    Ok(crate::manager_worker::PictureTask::Paint { recipe, size, names }) => {
                        match cook_painted_material(&recipe, size, &picture_cache, &pool) {
                            Ok(paths) => {
                                for (name, path) in names.into_iter().zip(paths) {
                                    let _ = made_tx.send(WorkerEvent::Picture { name, made: Ok(path) });
                                }
                            }
                            Err(e) => {
                                let msg = e.to_string();
                                for name in names {
                                    let _ = made_tx.send(WorkerEvent::Picture { name, made: Err(msg.clone()) });
                                }
                            }
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => cook.rest(),
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });

        let watch_thread =
            spawn_watcher(watched.clone(), evt_tx, req_tx.clone(), stop.clone(), wake.clone());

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
            wake,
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

    pub fn indexed_count(&self) -> usize {
        self.index.entries.len()
    }

    /// Root folder backing this asset manager.
    pub fn folder(&self) -> &Path {
        &self.folder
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
                    urgent: false,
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
                retries_left: 0,
                retry_at: None,
            },
        );
        let _ = self.req_tx.send(LoadReq {
            handle: h,
            rel_path: resolved.rel_path,
            abs_path: resolved.abs_path,
            is_reload: false,
            urgent: false,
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
            std::thread::sleep(Duration::from_micros(250));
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
            let job = TextureJob { key: model.key.clone(), path, model: model.model.clone(), wanted };
            let _ = self.picture_tx.send(crate::manager_worker::PictureTask::Model(job));
        }
        names.map(|n| n.map_or(PictureFile::None, |n| self.pictures[&n].clone()))
    }

    /// Generates and caches `[albedo, normal, surface, none]` BC7/BC5 `ATEX` maps for an `aero-paint` recipe.
    /// Non-blocking: returns `Waiting` until the worker thread finishes, or `Broken` on bad syntax.
    pub fn paint_pictures(&mut self, recipe: &str, size: u32) -> [PictureFile; 4] {
        let key = paint_cache_key(recipe, size);
        let names = paint_atex_names(&key);
        if names.iter().any(|n| !self.pictures.contains_key(n)) {
            for name in &names {
                self.pictures.entry(name.clone()).or_insert(PictureFile::Waiting);
            }
            let _ = self.picture_tx.send(crate::manager_worker::PictureTask::Paint {
                recipe: recipe.to_string(),
                size,
                names: names.clone(),
            });
        }
        [
            self.pictures[&names[0]].clone(),
            self.pictures[&names[1]].clone(),
            self.pictures[&names[2]].clone(),
            PictureFile::None,
        ]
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
        {
            let mut g = self.wake.0.lock().unwrap();
            *g = true;
            self.wake.1.notify_all();
        }
        // Wake blocked `recv_timeout` workers by replacing senders with disconnected stubs.
        let (dummy_req, _) = mpsc::channel();
        drop(std::mem::replace(&mut self.req_tx, dummy_req));
        let (dummy_pic, _) = mpsc::channel();
        drop(std::mem::replace(&mut self.picture_tx, dummy_pic));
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

fn guess_hint_kind(rel: &str) -> Option<AssetKind> {
    let ext = rel.rsplit('.').next()?.to_ascii_lowercase();
    match ext.as_str() {
        "glb" => Some(AssetKind::Glb),
        "gltf" => Some(AssetKind::Gltf),
        "obj" => Some(AssetKind::Obj),
        "shape" => Some(AssetKind::Shape),
        "png" | "jpg" | "jpeg" | "hdr" | "tga" | "dds" | "ktx2" => Some(AssetKind::Png),
        "wav" | "ogg" => Some(AssetKind::Wav),
        "ttf" | "otf" => Some(AssetKind::Ttf),
        "proc" => Some(AssetKind::ProcMaterial),
        "json" => Some(AssetKind::Json),
        "lvl" | "level" => Some(AssetKind::Level),
        _ => None,
    }
}
