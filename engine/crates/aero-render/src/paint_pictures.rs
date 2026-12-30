//! Pictures on materials for the processor: unpacked once on a thread beside the game, and never larger than it can use.
use crate::wide::{Wide, LANES};
use crate::Result;
use aero_assets::{AtexHeader, BcFormat, PictureFile};
use aero_codec::{decode_bc1, decode_bc3, decode_bc4, decode_bc5, decode_bc7, RgbaImage};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

/// Pixels along the longer side, at most.
const MOST: u32 = 512;

struct Level {
    size: [usize; 2],
    /// Amounts of light, and how solid.
    pixels: Vec<[f32; 4]>,
}

/// A picture in smaller and smaller sizes.
pub(crate) struct Seen {
    levels: Vec<Level>,
    has_holes: bool,
}

impl Seen {
    fn read(path: &Path) -> Result<Seen> {
        if path.extension().is_none_or(|e| e != "atex") {
            let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let image = aero_assets::decode_picture(&data).map_err(|e| format!("{}: {e}", path.display()))?;
            let light: Vec<f32> = (0..=255u8).map(|v| crate::scene::light(v as f32 / 255.0)).collect();
            let pixels = image.pixels.chunks_exact(4).map(|p| [light[p[0] as usize], light[p[1] as usize], light[p[2] as usize], p[3] as f32 / 255.0]);
            return Ok(Seen::made([image.width as usize, image.height as usize], pixels.collect()));
        }
        let (header, _) = AtexHeader::read_base_from_file(path).map_err(|e| e.to_string())?;
        let mut levels = Vec::new();
        for (n, m) in header.mips.iter().enumerate() {
            if m.width.max(m.height) > MOST && n + 1 < header.mips.len() {
                continue;
            }
            let bytes = header.read_mip_from_file(path, n).map_err(|e| e.to_string())?;
            let room = 64 << 20;
            let image = match header.format {
                Some(BcFormat::Bc7) => decode_bc7(m.width, m.height, &bytes, room),
                Some(BcFormat::Bc5) => decode_bc5(m.width, m.height, &bytes, room),
                Some(BcFormat::Bc4) => decode_bc4(m.width, m.height, &bytes, room),
                Some(BcFormat::Bc3) => decode_bc3(m.width, m.height, &bytes, room),
                Some(BcFormat::Bc1) => decode_bc1(m.width, m.height, &bytes, room),
                None => Ok(RgbaImage { width: m.width, height: m.height, pixels: bytes }),
            };
            let image = image.map_err(|e| e.to_string())?;
            let light = |v: u8| if header.srgb() { crate::scene::light(v as f32 / 255.0) } else { v as f32 / 255.0 };
            let table: Vec<f32> = (0..=255).map(light).collect();
            let pixels = image.pixels.chunks_exact(4).map(|p| [table[p[0] as usize], table[p[1] as usize], table[p[2] as usize], p[3] as f32 / 255.0]);
            levels.push(Level { size: [image.width as usize, image.height as usize], pixels: pixels.collect() });
        }
        let has_holes = header.cutout_alpha();
        if levels.is_empty() { Err(format!("{} has no picture", path.display())) } else { Ok(Seen { levels, has_holes }) }
    }

    /// From pixels that somebody has worked out.
    pub fn made(size: [usize; 2], pixels: Vec<[f32; 4]>) -> Seen {
        let mut levels = vec![Level { size, pixels }];
        while let Some(Level { size: [w, h], pixels }) = levels.last().filter(|l| l.size[0] > 4 && l.size[1] > 4) {
            let (half, tall) = (w / 2, h / 2);
            let mean = |i: usize| {
                let at = i / half * 2 * w + i % half * 2;
                let four = [&pixels[at], &pixels[at + 1], &pixels[at + w], &pixels[at + w + 1]];
                // Colours count as much as they are seen.
                let solid = four.iter().map(|p| p[3]).sum::<f32>();
                let sum = |n: usize| four.iter().map(|p| p[n] * (p[3] + 1e-5)).sum::<f32>() / (solid + 4e-5);
                [sum(0), sum(1), sum(2), solid * 0.25]
            };
            levels.push(Level { size: [half, tall], pixels: (0..half * tall).map(mean).collect() });
        }
        Seen { levels, has_holes: true }
    }

    pub fn size(&self) -> [usize; 2] {
        self.levels[0].size
    }

    /// Which size to look at if places on it change by so much over seven pixels of the screen.
    #[inline(always)]
    pub fn level(&self, u: f32, v: f32) -> usize {
        let size = self.levels[0].size;
        let wide = (u.abs() * size[0] as f32).max(v.abs() * size[1] as f32) * (1.0 / 7.0);
        let bits = (wide.min(1e6).max(1.0) * 1.4) as u32;
        ((31 - bits.max(1).leading_zeros()) as usize).min(self.levels.len() - 1)
    }

    /// Eight places in a row of the screen, of which the first `count` matter: colour, and how solid. Between four
    /// pixels each. It goes on over its borders.
    #[inline(always)]
    pub fn eight<W: Wide>(&self, u: W, v: W, count: usize) -> ([W; 3], W) {
        let (us, vs) = (u.array(), v.array());
        let level = self.level(us[LANES - 1] - us[0], vs[LANES - 1] - vs[0]);
        self.eight_at(u, v, level, count)
    }

    #[inline(always)]
    pub fn eight_at<W: Wide>(&self, u: W, v: W, level: usize, count: usize) -> ([W; 3], W) {
        let Level { size: [w, h], pixels } = &self.levels[level];
        // Within the first round, and one more so that nothing is below 0.
        let on = |v: W, size: usize| {
            let v = v.more(W::all(-1000.0)).less(W::all(1000.0)) + W::all(1024.0);
            let v = (v - W::of_whole(v.cut())).times_plus(W::all(size as f32), W::all(size as f32 - 0.5));
            let whole = v.cut();
            (W::whole_array(whole), (v - W::of_whole(whole)).array())
        };
        let ((xs, fx), (ys, fy)) = (on(u, *w), on(v, *h));
        let mut out = [[0.0; LANES]; 4];
        for k in 0..count {
            let round = |v: i32, size: usize| {
                let v = v as usize;
                let a = if v >= size { v - size } else { v };
                (a.min(size - 1), if a + 1 >= size { 0 } else { a + 1 })
            };
            let ((x0, x1), (y0, y1)) = (round(xs[k], *w), round(ys[k], *h));
            let (above, below) = (&pixels[y0 * w..y0 * w + w], &pixels[y1 * w..y1 * w + w]);
            let (a, b, c, d) = (&above[x0], &above[x1], &below[x0], &below[x1]);
            for n in 0..4 {
                let (up, low) = (a[n] + (b[n] - a[n]) * fx[k], c[n] + (d[n] - c[n]) * fx[k]);
                out[n][k] = up + (low - up) * fy[k];
            }
        }
        ([W::from(out[0]), W::from(out[1]), W::from(out[2])], W::from(out[3]))
    }
}

/// Pictures by their numbers.
pub(crate) type Pictures = BTreeMap<u32, Arc<Seen>>;

type Answer = (PathBuf, std::result::Result<Seen, String>);

struct Beside {
    ask: Sender<PathBuf>,
    hear: Mutex<Receiver<Answer>>,
}

/// All of them by their numbers, which begin with 1.
#[derive(Default)]
pub(crate) struct PaintPictures {
    numbers: BTreeMap<PathBuf, u32>,
    pub known: Pictures,
    waiting: usize,
    beside: Option<Beside>,
    pub changes: u64,
    pub troubles: Vec<String>,
}

impl PaintPictures {
    /// The picture's number, or 0 while it is being unpacked.
    pub fn number(&mut self, file: &PictureFile) -> u32 {
        let PictureFile::Ready(path) = file else { return 0 };
        if let Some(number) = self.numbers.get(path) {
            return if self.known.contains_key(number) { *number } else { 0 };
        }
        self.numbers.insert(path.clone(), self.numbers.len() as u32 + 1);
        let beside = self.beside.get_or_insert_with(|| {
            let (ask, asked) = channel::<PathBuf>();
            let (answer, hear) = channel();
            let work = move || while let Ok(path) = asked.recv() {
                let seen = Seen::read(&path);
                if answer.send((path, seen)).is_err() {
                    break;
                }
            };
            // Without the thread nothing comes, and things keep their plain colours.
            let _ = std::thread::Builder::new().name("pictures".into()).spawn(work);
            Beside { ask, hear: Mutex::new(hear) }
        });
        if beside.ask.send(path.clone()).is_ok() {
            self.waiting += 1;
        }
        0
    }

    pub fn has_holes(&self, file: &PictureFile) -> bool {
        let PictureFile::Ready(path) = file else { return false };
        self.numbers.get(path).and_then(|n| self.known.get(n)).is_some_and(|s| s.has_holes)
    }

    /// Takes in what is ready. If somebody `waits` for a picture without gaps, all of it.
    pub fn load(&mut self, waits: bool) {
        let Some(beside) = &mut self.beside else { return };
        let Ok(hear) = beside.hear.get_mut() else { return };
        while self.waiting > 0 {
            let answer = if waits { hear.recv().ok() } else { hear.try_recv().ok() };
            let Some((path, seen)) = answer else { break };
            self.waiting -= 1;
            self.changes += 1;
            match (seen, self.numbers.get(&path)) {
                (Ok(seen), Some(number)) => {
                    self.known.insert(*number, Arc::new(seen));
                }
                (Err(why), _) => self.troubles.push(why),
                _ => {}
            }
        }
    }
}

/// Pages of letters.
#[derive(Default)]
pub(crate) struct PaintPages {
    pub known: Pictures,
    changes: u64,
}

impl PaintPages {
    pub fn follow(&mut self, letters: &crate::flat::Letters) {
        if self.changes == letters.changes {
            return;
        }
        self.changes = letters.changes;
        self.known.clear();
        for (number, (w, h, far)) in (1..).zip(letters.sheets()) {
            let pixels = far.iter().map(|v| [*v as f32 / 255.0; 4]).collect();
            // Smaller copies would close the letters.
            let level = Level { size: [w as usize, h as usize], pixels };
            self.known.insert(number, Arc::new(Seen { levels: vec![level], has_holes: true }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wide::Plain8;

    #[test]
    fn far_pictures_are_looked_at_in_small() {
        let level = |n: usize| Level { size: [n, n], pixels: (0..n * n).map(|i| [(i % n) as f32, 0.0, 0.0, 1.0]).collect() };
        let seen = Seen { levels: vec![level(8), level(4), level(2)], has_holes: false };
        assert_eq!(seen.level(7.0 / 8.0, 0.0), 0, "a pixel for a pixel");
        assert_eq!(seen.level(14.0 / 8.0, 0.0), 1);
        assert_eq!(seen.level(1e9, 0.0), 2);
        // The middle of its third pixel, one round further.
        let at = |u: f32| seen.eight_at(Plain8::all(u), Plain8::all(0.1), 0, LANES).0[0].array()[LANES - 1];
        assert!((at(1.0 + 2.5 / 8.0) - 2.0).abs() < 1e-3 && (at(2.5 / 8.0 - 3.0) - 2.0).abs() < 1e-3);
        // Between the last pixel and the first.
        assert!((at(0.0) - 3.5).abs() < 1e-3);
    }
}
