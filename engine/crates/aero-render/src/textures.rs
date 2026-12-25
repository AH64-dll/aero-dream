//! Pictures of materials on the GPU. A thread reads them from the cache: first the small levels, which are there in the
//! next frame, then the rest.
use crate::Result;
use aero_assets::{AtexHeader, BcFormat, PictureFile};
use aero_gpu::{Commands, Format, Gpu, Image, ImageDesc};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

/// All pictures together. Beyond it, new ones come without their finest level.
const MOST_BYTES: u64 = 768 << 20;
/// For one frame, so that loading isn't felt.
const MOST_NEW_BYTES: usize = 24 << 20;
/// Frames after which nobody needs it any more.
const KEEPS: u32 = 1200;

struct Read {
    path: PathBuf,
    /// Its levels from `first` to the smallest.
    first: usize,
    header: AtexHeader,
    levels: Vec<Vec<u8>>,
}

type Answer = std::result::Result<Read, (PathBuf, String)>;

struct Kept {
    image: Option<Image>,
    bytes: u64,
    is_whole: bool,
    has_holes: bool,
    seen: u32,
}

pub(crate) struct Textures {
    known: BTreeMap<PathBuf, Kept>,
    ask: Sender<PathBuf>,
    answers: Receiver<Answer>,
    /// Read, but not sent to the GPU yet.
    waiting: Vec<Read>,
    bytes: u64,
    frame: u32,
    pub troubles: Vec<String>,
}

/// The small levels, then all.
fn read(asked: Receiver<PathBuf>, answers: Sender<Answer>) {
    while let Ok(path) = asked.recv() {
        let small = AtexHeader::read_base_from_file(&path);
        let (header, base) = match small {
            Ok(read) => read,
            Err(e) => {
                let _ = answers.send(Err((path, e.to_string())));
                continue;
            }
        };
        let first = header.base_mip as usize;
        let mut levels = Vec::with_capacity(header.mips.len());
        let _ = answers.send(Ok(Read { path: path.clone(), first, header: header.clone(), levels: base.clone() }));
        if first == 0 {
            continue;
        }
        let larger: std::result::Result<Vec<Vec<u8>>, _> = (0..first).map(|i| header.read_mip_from_file(&path, i)).collect();
        let _ = answers.send(match larger {
            Ok(larger) => {
                levels.extend(larger);
                levels.extend(base);
                Ok(Read { path, first: 0, header, levels })
            }
            Err(e) => Err((path, e.to_string())),
        });
    }
}

impl Default for Textures {
    fn default() -> Self {
        let (ask, asked) = channel();
        let (answer, answers) = channel();
        // It ends when `ask` does.
        std::thread::spawn(move || read(asked, answer));
        Textures { known: BTreeMap::new(), ask, answers, waiting: Vec::new(), bytes: 0, frame: 0, troubles: Vec::new() }
    }
}

impl Textures {
    /// The number for the shaders, or 0 while there is nothing to show.
    pub fn number(&mut self, file: &PictureFile) -> u32 {
        let PictureFile::Ready(path) = file else { return 0 };
        if let Some(kept) = self.known.get_mut(path) {
            kept.seen = self.frame;
            return kept.image.map_or(0, |i| i.texture);
        }
        let _ = self.ask.send(path.clone());
        self.known.insert(path.clone(), Kept { image: None, bytes: 0, is_whole: false, has_holes: false, seen: self.frame });
        0
    }

    /// Whether parts of it are clear.
    pub fn has_holes(&self, file: &PictureFile) -> bool {
        matches!(file, PictureFile::Ready(path) if self.known.get(path).is_some_and(|k| k.has_holes))
    }

    fn is_waiting(&self) -> bool {
        self.known.values().any(|k| !k.is_whole)
    }

    /// Sends what was read to the GPU. `waits` until all that was asked for is there.
    pub fn load(&mut self, c: &mut Commands, waits: bool) -> Result<()> {
        self.frame += 1;
        let mut room = if waits { usize::MAX } else { MOST_NEW_BYTES };
        loop {
            let next = if waits && self.is_waiting() && self.waiting.is_empty() {
                self.answers.recv_timeout(Duration::from_secs(20)).ok()
            } else {
                self.answers.try_recv().ok()
            };
            match next {
                Some(Ok(read)) => self.waiting.push(read),
                Some(Err((path, why))) => {
                    self.troubles.push(format!("{}: {why}", path.display()));
                    if let Some(k) = self.known.get_mut(&path) {
                        k.is_whole = true;
                    }
                }
                None if self.waiting.is_empty() => break,
                None => {}
            }
            // Small ones first, so that nothing stays without a picture for long.
            self.waiting.sort_by_key(|r| r.first);
            let Some(read) = self.waiting.pop() else { continue };
            let bytes = read.levels.iter().map(Vec::len).sum::<usize>();
            if bytes > room && room < MOST_NEW_BYTES {
                self.waiting.push(read);
                break;
            }
            room = room.saturating_sub(bytes);
            self.send(c, read)?;
        }
        if self.frame % 64 == 0 {
            self.forget(c.gpu);
        }
        Ok(())
    }

    fn send(&mut self, c: &mut Commands, read: Read) -> Result<()> {
        let Some(kept) = self.known.get_mut(&read.path) else { return Ok(()) };
        let format = match (read.header.format, read.header.srgb()) {
            (Some(BcFormat::Bc7), true) => Format::Bc7Srgb,
            (Some(BcFormat::Bc7), false) => Format::Bc7,
            (Some(BcFormat::Bc5), _) => Format::Bc5,
            (Some(BcFormat::Bc4), _) => Format::Bc4,
            (Some(BcFormat::Bc3), _) => Format::Bc3Srgb,
            (Some(BcFormat::Bc1), _) => Format::Bc1Srgb,
            (None, true) => Format::Rgba8Srgb,
            (None, false) => Format::Rgba8,
        };
        let mut skip = 0;
        let size_from = |skip: usize| read.levels[skip..].iter().map(|l| l.len() as u64).sum::<u64>();
        while self.bytes + size_from(skip) > MOST_BYTES && skip + 8 < read.levels.len() {
            skip += 1;
        }
        // Other programs may have taken the memory, and then a coarser picture is better than none.
        let image = loop {
            let whole = &read.header.mips[read.first + skip];
            let mips = (read.levels.len() - skip) as u32;
            let desc = ImageDesc { width: whole.width, height: whole.height, mips, format, ..Default::default() };
            match c.gpu.image(&desc) {
                Ok(image) => break image,
                Err(_) if skip + 1 < read.levels.len() && whole.width.min(whole.height) > 4 => skip += 1,
                Err(why) => {
                    self.troubles.push(format!("{}: {why}", read.path.display()));
                    kept.is_whole = true;
                    return Ok(());
                }
            }
        };
        let levels = &read.levels[skip..];
        for (i, level) in levels.iter().enumerate() {
            if let Err(e) = c.write_image(&image, i as u32, 0, level) {
                c.gpu.destroy_image(&image);
                return Err(e);
            }
        }
        c.barrier(Commands::COPY, Commands::COMPUTE | Commands::RASTER);
        if let Some(old) = kept.image.replace(image) {
            c.gpu.destroy_image(&old);
        }
        let bytes = size_from(skip);
        self.bytes = self.bytes + bytes - kept.bytes;
        kept.bytes = bytes;
        kept.is_whole = read.first == 0;
        kept.has_holes = read.header.cutout_alpha();
        Ok(())
    }

    fn forget(&mut self, gpu: &mut Gpu) {
        let (now, bytes) = (self.frame, &mut self.bytes);
        self.known.retain(|_, k| {
            let stays = !k.is_whole || now - k.seen < KEEPS;
            if !stays {
                k.image.iter().for_each(|i| gpu.destroy_image(i));
                *bytes -= k.bytes;
            }
            stays
        });
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        self.known.values().filter_map(|k| k.image.as_ref()).for_each(|i| gpu.destroy_image(i));
    }
}
