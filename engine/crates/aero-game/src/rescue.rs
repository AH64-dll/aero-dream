//! Keeps the game alive while it is being made. It runs in a child process, which saves itself every few seconds.
//! If it crashes, the parent starts another one from the last save, with the scripts that ran before the last swap
//! if that was recent.
use crate::game::System;
use crate::{save, Result};
use aero_host::{Child, Ended};
use aero_world::World;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Where a running game keeps saves, recordings and pictures.
#[derive(Clone)]
pub struct Folder {
    path: PathBuf,
    kept: Instant,
    /// Tests and shipped games keep nothing.
    is_on: bool,
}

const EVERY: Duration = Duration::from_secs(5);
/// A crash this soon after a swap is blamed on the new code.
const SUSPICIOUS: Duration = Duration::from_secs(60);
const LAST: &str = "last.save";
const MODULES: &str = "modules";
const BEFORE: &str = "modules.before";

impl Folder {
    pub fn new(path: &Path, is_on: bool) -> Result<Folder> {
        std::fs::create_dir_all(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Folder { path: path.into(), kept: Instant::now(), is_on })
    }

    /// Names come from agents, so they can't lead out of the folder.
    pub fn file(&self, name: &str) -> Result<PathBuf> {
        let is_good = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
        if name.is_empty() || name.len() > 80 || name.starts_with('.') || !name.chars().all(is_good) {
            return Err(format!("'{name}' isn't a good name: use letters, digits, - and _"));
        }
        Ok(self.path.join(name))
    }

    /// All of it or nothing, even if the power fails.
    pub fn write(&self, name: &str, bytes: &[u8]) -> Result<()> {
        let to = self.file(name)?;
        let part = self.path.join(format!("{name}.part"));
        let done = std::fs::write(&part, bytes).and_then(|_| std::fs::rename(&part, &to));
        done.map_err(|e| format!("{}: {e}", to.display()))
    }

    pub fn read(&self, name: &str) -> Result<Vec<u8>> {
        std::fs::read(self.file(name)?).map_err(|_| {
            let mut all: Vec<String> = std::fs::read_dir(&self.path)
                .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect())
                .unwrap_or_default();
            all.sort();
            format!("no '{name}'. There are: {}", all.join(" "))
        })
    }

    /// Now and then, from the main loop. Another thread writes the file.
    pub(crate) fn keep(&mut self, world: &World, systems: &[Box<dyn System>], _paths: &[(String, String)]) {
        if !self.is_on || self.kept.elapsed() < EVERY {
            return;
        }
        self.kept = Instant::now();
        let bytes: Vec<(String, Vec<u8>)> = systems.iter().map(|s| (s.name().to_string(), s.save())).collect();
        let (world, folder) = (world.clone(), self.clone());
        std::thread::spawn(move || {
            // If the disk is full, the game goes on without a new save.
            let _ = folder.write(LAST, &save::join(&world.save(), &bytes));
        });
    }

    pub(crate) fn swapped(&self, paths: &[(String, String)]) {
        if !self.is_on {
            return;
        }
        if let Ok(old) = self.read(MODULES) {
            let _ = self.write(BEFORE, &old);
        }
        let text: String = paths.iter().map(|(name, path)| format!("{name}\t{path}\n")).collect();
        let _ = self.write(MODULES, text.as_bytes());
    }

    fn modules(&self, name: &str) -> Vec<(String, String)> {
        let text = self.read(name).map(|b| String::from_utf8_lossy(&b).to_string()).unwrap_or_default();
        text.lines().filter_map(|l| l.split_once('\t')).map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    fn was_swapped_lately(&self) -> bool {
        let changed = std::fs::metadata(self.path.join(MODULES)).and_then(|m| m.modified());
        changed.is_ok_and(|t| t.elapsed().is_ok_and(|age| age < SUSPICIOUS))
    }
}

/// How a game begins after a crash.
#[derive(Clone, Debug, PartialEq)]
pub struct After {
    pub why: String,
    pub save: Option<Vec<u8>>,
    pub modules: Vec<(String, String)>,
}

/// Runs the game in a child, again and again as long as it crashes. `play` gets `None` the first time.
/// Call it before anything starts a thread or opens the GPU.
pub fn guard(folder: &Folder, play: impl Fn(Option<After>) -> i32) -> i32 {
    for name in [LAST, MODULES, BEFORE] {
        let _ = std::fs::remove_file(folder.path.join(name));
    }
    let mut after = None;
    let mut crashes: Vec<Instant> = Vec::new();
    loop {
        let start = after.take();
        let mut child = match Child::start(0, || play(start)) {
            Ok(child) => child,
            Err(why) => {
                eprintln!("{why}");
                return 1;
            }
        };
        let signal = match child.wait() {
            Ended::Code(code) => return code,
            // Somebody wanted it to end.
            Ended::Signal(n @ (1 | 2 | 9 | 15)) => return 128 + n,
            Ended::Signal(n) => n,
            Ended::Not => continue,
        };
        crashes.retain(|c| c.elapsed() < Duration::from_secs(30));
        crashes.push(Instant::now());
        if crashes.len() > 4 {
            eprintln!("the game crashed {} times in 30 s, so it stays closed", crashes.len());
            return 128 + signal;
        }
        let blames_code = folder.was_swapped_lately() && folder.read(BEFORE).is_ok();
        let mut why = format!("the game crashed (signal {signal}) and goes on from its last save");
        if blames_code {
            why += ", with the code from before the last swap";
        }
        eprintln!("{why}");
        let modules = folder.modules(if blames_code { BEFORE } else { MODULES });
        after = Some(After { why, save: folder.read(LAST).ok(), modules });
    }
}
