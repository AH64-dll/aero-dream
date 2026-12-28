//! Finds recorded movement by the name of its style: first in the game's `motions` folder, where `.bvh` files may lie
//! too, then in the engine's. Whole moves are the style `moves`: `moves_salute.bvh` of a game is one more move, `salute`.
use aero_anim::{humanoid_skeleton, Bvh, Finder, Motions};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// Of whoever has no style of its own.
pub(crate) const USUAL: &str = "neutral";
/// The style that is made by code and needs no recordings.
pub(crate) const CODE: &str = "code";

/// The style of whole moves.
pub(crate) const MOVES: &str = "moves";
/// The end of the name of a move that goes round, and how many moments that takes.
const LOOP: &str = "_loop";
const LEAD: usize = 9;

type Read = Result<Option<Finder>, String>;

struct Style {
    finder: Option<Arc<Finder>>,
    coming: Option<Receiver<Read>>,
    /// Of the files it was made from.
    stamp: u64,
}

pub(crate) struct Recordings {
    game: Option<PathBuf>,
    engine: PathBuf,
    waits: bool,
    styles: BTreeMap<String, Style>,
    pub wrong: Vec<String>,
}

/// Which files make a style, and a number that changes with them.
fn files(folder: &Path, style: &str) -> (Vec<PathBuf>, u64) {
    let mut all: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path()).collect();
    all.retain(|p| {
        let name = p.file_name().map_or(String::new(), |n| n.to_string_lossy().to_lowercase());
        let Some((stem, kind)) = name.rsplit_once('.') else { return false };
        match kind {
            "amov" => stem == style,
            "bvh" => stem == style || aero_anim::style_of(stem) == style,
            _ => false,
        }
    });
    all.sort();
    if let Some(packed) = all.iter().position(|p| p.extension().is_some_and(|e| e == "amov")) {
        all = vec![all.swap_remove(packed)];
    }
    let mut stamp = 0xcbf2_9ce4_8422_2325u64;
    for p in &all {
        let about = std::fs::metadata(p).ok();
        let time = about.as_ref().and_then(|a| a.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |t| t.as_nanos() as u64);
        let long = about.map_or(0, |a| a.len());
        for b in p.as_os_str().as_encoded_bytes().iter().map(|b| *b).chain(time.to_le_bytes()).chain(long.to_le_bytes()) {
            stamp = (stamp ^ b as u64).wrapping_mul(0x100_0000_01b3);
        }
    }
    (all, stamp)
}

fn read(files: &[PathBuf], style: &str, stamp: u64, cache: Option<&Path>) -> Read {
    let Some(first) = files.first() else { return Ok(None) };
    let wrong = |p: &Path, why: &dyn std::fmt::Display| format!("{}: {why}", p.display());
    let packed = |p: &Path| {
        let bytes = std::fs::read(p).map_err(|e| wrong(p, &e))?;
        Motions::from_bytes(&bytes).map_err(|e| wrong(p, &e))
    };
    if first.extension().is_some_and(|e| e == "amov") {
        return Ok(Some(Finder::new(packed(first)?)));
    }
    let kept = cache.map(|c| c.join(format!("{style}-{stamp:016x}.amov")));
    if let Some(motions) = kept.as_ref().and_then(|k| packed(k).ok()) {
        return Ok(Some(Finder::new(motions)));
    }
    let (skeleton, _) = humanoid_skeleton();
    let mut motions = Motions::default();
    for file in files {
        let text = std::fs::read_to_string(file).map_err(|e| wrong(file, &e))?;
        let bvh = Bvh::parse(&text).map_err(|e| wrong(file, &e))?;
        let stem = file.file_stem().map_or(String::new(), |s| s.to_string_lossy().to_lowercase());
        if style == MOVES {
            let name = stem.split_once('_').map_or(stem.as_str(), |s| s.1);
            motions.stays = true;
            motions.add(name.strip_suffix(LOOP).unwrap_or(name), &bvh, 0, bvh.frame_count, &skeleton).map_err(|e| wrong(file, &e))?;
            if name.ends_with(LOOP) {
                motions.round(LEAD).map_err(|e| wrong(file, &e))?;
            }
            continue;
        }
        let take = if stem == style { format!("{style}_all") } else { stem };
        motions.add(&take, &bvh, 0, bvh.frame_count, &skeleton).map_err(|e| wrong(file, &e))?;
    }
    if let (Some(kept), Some(cache)) = (kept, cache) {
        // Without the cache it works too, only later.
        let part = kept.with_extension("part");
        let _ = std::fs::create_dir_all(cache).and_then(|_| std::fs::write(&part, motions.to_bytes())).and_then(|_| std::fs::rename(&part, &kept));
    }
    Ok(Some(Finder::new(motions)))
}

impl Recordings {
    pub fn new(game: Option<PathBuf>, engine: PathBuf, waits: bool) -> Recordings {
        Recordings { game, engine, waits, styles: BTreeMap::new(), wrong: Vec::new() }
    }

    fn start(&self, style: &str) -> Style {
        let own = self.game.as_ref().map(|g| files(&g.join("motions"), style)).filter(|f| !f.0.is_empty());
        let more = own.is_some() && style == MOVES;
        let engine = files(&self.engine, style);
        let (files, stamp) = own.unwrap_or_else(|| engine.clone());
        let cache = self.game.as_ref().map(|g| g.join(".aero/cache/motions"));
        let (tell, coming) = channel();
        let name = style.to_string();
        std::thread::spawn(move || {
            let mut all = read(&files, &name, stamp, cache.as_deref());
            if more {
                // The moves of a game come to those of the engine.
                if let (Ok(Some(own)), Ok(Some(mut usual))) = (&all, read(&engine.0, &name, engine.1, None)) {
                    usual.motions.append(&own.motions);
                    all = Ok(Some(Finder::new(std::mem::take(&mut usual.motions))));
                }
            }
            let _ = tell.send(all);
        });
        Style { finder: None, coming: Some(coming), stamp }
    }

    /// `None` if there is no such style. The first time it is waited for: when a move begins and ends decides what happens
    /// in a game, which may not depend on how fast a disk is, or two who play together would soon have two games.
    pub fn get(&mut self, style: &str) -> Option<Arc<Finder>> {
        if style == CODE {
            return None;
        }
        if !self.styles.contains_key(style) {
            let new = self.start(style);
            self.styles.insert(style.to_string(), new);
        }
        let s = self.styles.get_mut(style)?;
        let waits = self.waits || s.finder.is_none();
        if let Some(coming) = &s.coming {
            let read = if waits { coming.recv().ok() } else { coming.try_recv().ok() };
            if let Some(read) = read {
                s.coming = None;
                match read {
                    Ok(finder) => {
                        if finder.is_none() && style != USUAL {
                            self.wrong.push(format!("no recordings of the style \"{style}\": the game's motions folder needs {style}.amov or {style}_*.bvh"));
                        }
                        s.finder = finder.map(Arc::new);
                    }
                    Err(why) => self.wrong.push(why),
                }
            }
        }
        s.finder.clone()
    }

    /// Reads again what changed on the disk. The old recordings are shown until then.
    pub fn look_again(&mut self) {
        let names: Vec<String> = self.styles.iter().filter(|s| s.1.coming.is_none()).map(|s| s.0.clone()).collect();
        for name in names {
            let new = self.game.as_ref().map(|g| files(&g.join("motions"), &name)).filter(|f| !f.0.is_empty()).unwrap_or_else(|| files(&self.engine, &name));
            let is_old = self.styles.get(&name).is_some_and(|s| s.stamp == new.1);
            if !is_old {
                let mut next = self.start(&name);
                next.finder = self.styles.remove(&name).and_then(|s| s.finder);
                self.styles.insert(name, next);
            }
        }
    }
}
