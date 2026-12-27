//! Keeps the finished models of people and animals on disk, so that a game that opens again has them at once.
//!
//! They belong to the very program that made them. Another build of the engine may shape bodies differently, so it
//! makes its own and throws the old ones away.
use aero_assets::{CookedModelData, PictureFile};
use aero_codec::{hash64, hash64_seeded};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// A model and the pictures of each of its materials.
pub(crate) type Body = (CookedModelData, Vec<[PictureFile; 4]>);

/// More bodies than this would only fill the disk: each takes 2 to 5 megabytes.
const MOST: usize = 64;

/// A number for this program: when its file was written, and how long it is.
fn program() -> Option<u64> {
    static NUMBER: OnceLock<Option<u64>> = OnceLock::new();
    *NUMBER.get_or_init(|| {
        let file = std::fs::metadata(std::env::current_exe().ok()?).ok()?;
        let written = file.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
        Some(hash64(format!("{} {}", written.as_nanos(), file.len()).as_bytes()))
    })
}

fn path_of(dir: &Path, words: &str, lod: u8) -> Option<PathBuf> {
    let program = program()?;
    Some(dir.join(format!("body-{program:016x}-{:016x}.amod", hash64_seeded(words.as_bytes(), lod.into()))))
}

/// The body that `words` describe, if this program made it before and all its pictures are still there.
pub(crate) fn kept(dir: &Path, words: &str, lod: u8) -> Option<Body> {
    let path = path_of(dir, words, lod)?;
    let list = std::fs::read_to_string(path.with_extension("pictures")).ok()?;
    let mut lines = list.lines();
    if lines.next() != Some(words) {
        return None;
    }
    let mut pictures = Vec::new();
    for line in lines {
        let mut four: [PictureFile; 4] = Default::default();
        for (to, name) in four.iter_mut().zip(line.split('|')) {
            if !name.is_empty() {
                let file = dir.join(name);
                if !file.is_file() {
                    return None;
                }
                *to = PictureFile::Ready(file);
            }
        }
        pictures.push(four);
    }
    Some((CookedModelData::read_file(&path, 1 << 28).ok()?, pictures))
}

/// Keeps a body. Whatever goes wrong here only means that it is made again next time.
pub(crate) fn keep(dir: &Path, words: &str, lod: u8, body: &Body) {
    let (Some(path), Some(program)) = (path_of(dir, words, lod), program()) else { return };
    let mut list = format!("{words}\n");
    for four in &body.1 {
        let mut names = Vec::new();
        for picture in four {
            match picture {
                PictureFile::Ready(file) => match file.strip_prefix(dir).ok().and_then(|n| n.to_str()) {
                    Some(name) => names.push(name),
                    None => return,
                },
                PictureFile::None => names.push(""),
                _ => return,
            }
        }
        list += &(names.join("|") + "\n");
    }
    let own = format!("body-{program:016x}-");
    let mut count = 0;
    for file in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        if name.starts_with(&own) {
            count += name.ends_with(".amod") as usize;
        } else if name.starts_with("body-") {
            let _ = std::fs::remove_file(file.path());
        }
    }
    if count < MOST && !words.contains('\n') && super::people_cook::write_whole(&path, body.0.raw_bytes()).is_ok() {
        let _ = super::people_cook::write_whole(&path.with_extension("pictures"), list.as_bytes());
    }
}
