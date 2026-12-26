//! Low-priority, sliced multi-core loader & half-write-safe hot-reload watcher for `Assets`.
use crate::cache::DiskCache;
use crate::convert::{load_and_convert, ConvertOutcome};
use crate::manifest::StatManifest;
use crate::types::{AssetError, Handle};
use aero_jobs::Pool;
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

pub(crate) struct LoadReq {
    pub handle: Handle,
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub is_reload: bool,
    pub urgent: bool,
}

pub(crate) enum WorkerEvent {
    Loaded { handle: Handle, is_reload: bool, outcome: ConvertOutcome },
    Failed { handle: Handle, is_reload: bool, error: AssetError },
    Removed { rel_path: String },
    Picture { name: String, made: std::result::Result<PathBuf, String> },
}

pub(crate) enum PictureTask {
    Model(crate::model_tex::TextureJob),
    Paint { recipe: String, size: u32, names: [String; 3] },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FileStamp {
    pub len: u64,
    pub mtime: Option<SystemTime>,
    #[cfg(unix)]
    pub ino: u64,
    #[cfg(unix)]
    pub ctime_nsec: i64,
}

pub(crate) struct WatchedEntry {
    pub handle: Handle,
    pub abs_path: PathBuf,
    pub stamp: Option<FileStamp>,
    /// Remaining retry probes after a half-written/transient reload failure.
    pub retries_left: u8,
    pub retry_at: Option<Instant>,
}

pub(crate) fn stat_file(path: &Path) -> Option<FileStamp> {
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

/// Processes requests across all CPU cores in small priority-ordered slices so cold starts
/// never stall urgent reloads or the running game loop.
pub(crate) fn spawn_loader(
    req_rx: Receiver<LoadReq>,
    evt_tx: Sender<WorkerEvent>,
    cache: DiskCache,
    manifest: Arc<Mutex<StatManifest>>,
    watched: Arc<Mutex<BTreeMap<String, WatchedEntry>>>,
    stop: Arc<AtomicBool>,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let pool = Pool::for_this_machine();
        let slice_cap = (pool.threads() * 2).clamp(4, 32);
        let mut urgent_q: VecDeque<LoadReq> = VecDeque::new();
        let mut normal_q: VecDeque<LoadReq> = VecDeque::new();
        let mut batch: Vec<LoadReq> = Vec::with_capacity(slice_cap);

        while !stop.load(Ordering::Acquire) {
            if urgent_q.is_empty() && normal_q.is_empty() {
                match req_rx.recv_timeout(Duration::from_millis(20)) {
                    Ok(r) => push_req(&mut urgent_q, &mut normal_q, r),
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            while let Ok(r) = req_rx.try_recv() {
                push_req(&mut urgent_q, &mut normal_q, r);
            }
            batch.clear();
            while batch.len() < slice_cap {
                let next = urgent_q.pop_front().or_else(|| normal_q.pop_front());
                match next {
                    Some(r) => batch.push(r),
                    None => break,
                }
            }
            if batch.is_empty() {
                continue;
            }
            let mut results: Vec<Option<std::result::Result<ConvertOutcome, AssetError>>> =
                (0..batch.len()).map(|_| None).collect();
            let bref = &batch;
            // Each file runs independently on the pool; small slice size bounds preemption latency.
            pool.slices(&mut results, 1, |start, slot| {
                if let Some(req) = bref.get(start) {
                    slot[0] = Some(load_and_convert(
                        &req.abs_path,
                        &req.rel_path,
                        &cache,
                        &manifest,
                        &pool,
                    ));
                }
            });
            for (req, res) in batch.drain(..).zip(results.into_iter().flatten()) {
                match res {
                    Ok(outcome) => {
                        if req.is_reload {
                            if let Some(e) = watched.lock().unwrap().get_mut(&req.rel_path) {
                                e.retries_left = 0;
                                e.retry_at = None;
                            }
                        }
                        let _ = evt_tx.send(WorkerEvent::Loaded {
                            handle: req.handle,
                            is_reload: req.is_reload,
                            outcome,
                        });
                    }
                    Err(error) => {
                        if req.is_reload {
                            // Likely a half-written file: keep old asset alive and schedule a retry.
                            if let Some(e) = watched.lock().unwrap().get_mut(&req.rel_path) {
                                if e.retries_left == 0 {
                                    e.retries_left = 12;
                                }
                                e.retry_at = Some(Instant::now() + Duration::from_millis(60));
                            }
                        }
                        let _ = evt_tx.send(WorkerEvent::Failed {
                            handle: req.handle,
                            is_reload: req.is_reload,
                            error,
                        });
                    }
                }
            }
            // Yield between slices so foreground frame threads never get starved on cold starts.
            if !normal_q.is_empty() && urgent_q.is_empty() {
                std::thread::yield_now();
            }
        }
    })
}

fn push_req(urgent: &mut VecDeque<LoadReq>, normal: &mut VecDeque<LoadReq>, req: LoadReq) {
    if req.urgent || req.is_reload {
        urgent.push_back(req);
    } else {
        normal.push_back(req);
    }
}

pub(crate) fn spawn_watcher(
    watched: Arc<Mutex<BTreeMap<String, WatchedEntry>>>,
    evt_tx: Sender<WorkerEvent>,
    req_tx: Sender<LoadReq>,
    stop: Arc<AtomicBool>,
    wake: Arc<(Mutex<bool>, Condvar)>,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        while !stop.load(Ordering::Acquire) {
            let (lock, cv) = &*wake;
            let guard = lock.lock().unwrap();
            if !*guard && !stop.load(Ordering::Acquire) {
                let _ = cv.wait_timeout(guard, Duration::from_millis(50));
            }
            if stop.load(Ordering::Acquire) {
                break;
            }
            let now_t = Instant::now();
            let mut map = watched.lock().unwrap();
            for (rel, entry) in map.iter_mut() {
                let cur = stat_file(&entry.abs_path);
                match (entry.stamp, cur) {
                    (Some(_), None) => {
                        entry.stamp = None;
                        entry.retries_left = 0;
                        entry.retry_at = None;
                        let _ = evt_tx.send(WorkerEvent::Removed { rel_path: rel.clone() });
                    }
                    (prev, Some(now)) if prev != Some(now) => {
                        entry.stamp = Some(now);
                        entry.retries_left = 0;
                        entry.retry_at = None;
                        let _ = req_tx.send(LoadReq {
                            handle: entry.handle,
                            rel_path: rel.clone(),
                            abs_path: entry.abs_path.clone(),
                            is_reload: true,
                            urgent: true,
                        });
                    }
                    (_, Some(_)) => {
                        if let Some(when) = entry.retry_at {
                            if now_t >= when && entry.retries_left > 0 {
                                entry.retries_left -= 1;
                                entry.retry_at = if entry.retries_left > 0 {
                                    Some(now_t + Duration::from_millis(60))
                                } else {
                                    None
                                };
                                let _ = req_tx.send(LoadReq {
                                    handle: entry.handle,
                                    rel_path: rel.clone(),
                                    abs_path: entry.abs_path.clone(),
                                    is_reload: true,
                                    urgent: true,
                                });
                            }
                        }
                    }
                    (None, None) => {}
                }
            }
        }
    })
}
