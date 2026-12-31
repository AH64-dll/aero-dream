//! The game's surfaces: asphalt, plaster, bricks. Sheets that repeat, listed in `surfaces/surfaces.txt`, one a line:
//! `NUMBER NAME METRES BUMP SHINE`. A corner of a model says in the last number of its colour which sheet its face takes,
//! and its place on the sheet in metres. So one thing with one material has as many surfaces as it needs.
//! A sheet is multiplied onto the colour: 128 leaves it, 255 doubles what the screen shows, 0 is black.
use crate::paint_light::each_of;
use crate::wide::Wide;
use aero_jobs::Pool;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Numbers go from 1 to one less.
pub(crate) const SHEETS: usize = 32;
/// The files' dates are looked at no more often than this. Pictures don't count: an open game may take one a minute.
const LOOKS: Duration = Duration::from_millis(400);
/// Sheets are no larger than this, or a computer would spend its time on fetching them.
const MOST: usize = 1024;

/// One size of a sheet: four bytes for each pixel, square.
pub(crate) struct Level {
    pub side: usize,
    pub pixels: Vec<u32>,
}

pub(crate) struct Surface {
    /// Rounds for one metre.
    pub over: f32,
    /// How strong the bumps are, and how much smoother it is where it is low.
    pub bump: f32,
    pub shine: f32,
    /// From the largest to a single pixel.
    pub levels: Vec<Level>,
    /// How high each pixel of the largest one is.
    pub heights: Option<Vec<u8>>,
}

/// How a place on a sheet changes over a pixel of the screen, in rounds: to the right, and down.
pub(crate) type Slopes = [[f32; 2]; 2];

/// How a sheet is looked at: the finer of two sizes, how much the coarser one counts, and the way to a second look.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Look {
    level: usize,
    part: f32,
    beside: Option<[f32; 2]>,
}

fn light_of(v: u8) -> f32 {
    v as f32 * v as f32
}

impl Surface {
    /// `pixels` are four bytes each.
    pub fn new(metres: f32, side: usize, pixels: &[u8]) -> Surface {
        let whole = pixels.chunks_exact(4).map(|p| u32::from_le_bytes([p[0], p[1], p[2], p[3]])).collect();
        let mut levels = vec![Level { side, pixels: whole }];
        while let Some(Level { side, pixels }) = levels.last().filter(|l| l.side > 1) {
            let half = side / 2;
            let mean = |i: usize| {
                let at = i / half * 2 * side + i % half * 2;
                let four = [at, at + 1, at + side, at + side + 1].map(|i| pixels[i].to_le_bytes());
                // Light is what gets mixed far away, not its roots.
                u32::from_le_bytes(std::array::from_fn(|n| (four.iter().map(|p| light_of(p[n])).sum::<f32>() * 0.25).sqrt().round() as u8))
            };
            let pixels = (0..half * half).map(mean).collect();
            levels.push(Level { side: half, pixels });
        }
        Surface { over: 1.0 / metres.max(1e-3), bump: 0.0, shine: 0.0, levels, heights: None }
    }

    /// Which sizes to look at. On the ground far away a pixel shows a long narrow piece: two looks along it keep it sharp.
    #[inline(always)]
    pub fn look(&self, [[ux, vx], [uy, vy]]: Slopes) -> Look {
        let side = self.levels[0].side as f32;
        let (across, down) = (ux * ux + vx * vx, uy * uy + vy * vy);
        let half = (across - down) * 0.5;
        let both = ux * uy + vx * vy;
        let long = ((across + down) * 0.5 + (half * half + both * both).sqrt()).sqrt().max(1e-9);
        let narrow = (ux * vy - uy * vx).abs() / long;
        let is_long = long > narrow * 1.5;
        let wide = if is_long { narrow.max(long * 0.4) } else { long };
        let size = (wide * side).clamp(1.0, side).log2();
        let level = (size as usize).min(self.levels.len() - 1);
        // Near a whole number one size is enough, which nobody sees.
        let part = ((size - level as f32) * 1.4 - 0.2).clamp(0.0, 1.0);
        let (level, part) = if part >= 1.0 { ((level + 1).min(self.levels.len() - 1), 0.0) } else { (level, part) };
        let beside = (is_long && long * side > 1.0).then(|| if across > down { [ux * 0.25, vx * 0.25] } else { [uy * 0.25, vy * 0.25] });
        Look { level, part, beside }
    }

    /// What to multiply eight colours with, by their places in rounds.
    #[inline(always)]
    pub fn eight<W: Wide>(&self, u: W, v: W, look: &Look) -> [W; 3] {
        let roots = match look.beside {
            Some([x, y]) => {
                let (x, y) = (W::all(x), W::all(y));
                let (a, b) = (self.between(u + x, v + y, look), self.between(u - x, v - y, look));
                each_of!(i => (a[i] + b[i]) * W::all(0.5 / 128.0))
            }
            None => {
                let a = self.between(u, v, look);
                each_of!(i => a[i] * W::all(1.0 / 128.0))
            }
        };
        each_of!(i => roots[i] * roots[i])
    }

    #[inline(always)]
    fn between<W: Wide>(&self, u: W, v: W, look: &Look) -> [W; 3] {
        let fine = self.levels[look.level].at(u, v);
        match self.levels.get(look.level + 1) {
            Some(coarse) if look.part > 0.0 => {
                let (coarse, part) = (coarse.at(u, v), W::all(look.part));
                each_of!(i => fine[i].mix(coarse[i], part))
            }
            _ => fine,
        }
    }
}

impl Level {
    /// Eight places, each between four pixels. It goes on over its borders.
    #[inline(always)]
    fn at<W: Wide>(&self, u: W, v: W) -> [W; 3] {
        let (side, last) = (W::all(self.side as f32), W::whole_all(self.side as i32 - 1));
        // Half a pixel off, as pixels are seen at their middles.
        let on = |v: W| {
            let v = v.times_plus(side, W::all(-0.5));
            let low = W::of_whole(v.cut());
            let low = W::pick(v.at_least(low), low, low - W::all(1.0));
            let first = low.cut();
            (W::whole_and(first, last), W::whole_and(W::whole_add(first, W::whole_all(1)), last), v - low)
        };
        let ((x0, x1, right), (y0, y1, down)) = (on(u), on(v));
        let row = |y| W::whole_mul(y, W::whole_all(self.side as i32));
        let (above, below) = (row(y0), row(y1));
        let get = |y, x| W::texels(&self.pixels, W::whole_add(y, x));
        let (a, b, c, d) = (get(above, x0), get(above, x1), get(below, x0), get(below, x1));
        each_of!(n => a[n].mix(b[n], right).mix(c[n].mix(d[n], right), down))
    }
}

/// The sheets of a game by their numbers.
#[derive(Default)]
pub(crate) struct Surfaces {
    pub all: Vec<Option<Surface>>,
    /// Goes up when any was read again.
    pub changes: u32,
    folder: Option<PathBuf>,
    seen: Vec<(PathBuf, Option<SystemTime>)>,
    looked: Option<Instant>,
}

fn date(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

struct Line {
    number: usize,
    name: String,
    metres: f32,
    bump: f32,
    shine: f32,
}

fn line_of(line: &str) -> std::result::Result<Line, String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let wrong = || format!("surfaces/surfaces.txt: '{line}' should be NUMBER NAME METRES BUMP SHINE, with a number from 1 to {}", SHEETS - 1);
    let [number, name, metres, more @ ..] = &words[..] else { return Err(wrong()) };
    let get = |i: usize| more.get(i).map_or(Ok(0.0), |v| v.parse::<f32>()).ok().filter(|v| v.is_finite()).ok_or_else(wrong);
    let number = number.parse::<usize>().ok().filter(|n| (1..SHEETS).contains(n)).ok_or_else(wrong)?;
    let metres = metres.parse::<f32>().ok().filter(|m| *m > 0.0 && m.is_finite()).ok_or_else(wrong)?;
    if !name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') {
        return Err(wrong());
    }
    Ok(Line { number, name: name.to_string(), metres, bump: get(0)?.clamp(0.0, 4.0), shine: get(1)?.clamp(-1.0, 1.0) })
}

fn read(folder: &Path, line: &Line) -> std::result::Result<Surface, String> {
    let picture = |path: &Path| {
        let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        aero_assets::decode_picture(&data).map_err(|e| format!("{}: {e}", path.display()))
    };
    let path = folder.join(format!("{}.png", line.name));
    let image = picture(&path)?;
    let side = image.width as usize;
    if image.width != image.height || !side.is_power_of_two() || side > MOST {
        return Err(format!("{} is {} by {}, and should be square: 64, 128, 256, 512 or 1024", path.display(), image.width, image.height));
    }
    let mut out = Surface::new(line.metres, side, &image.pixels);
    (out.bump, out.shine) = (line.bump, line.shine);
    let path = folder.join(format!("{}-h.png", line.name));
    if path.is_file() {
        let heights = picture(&path)?;
        if [heights.width, heights.height] != [image.width; 2] {
            return Err(format!("{} should be as large as {}.png", path.display(), line.name));
        }
        out.heights = Some(heights.pixels.chunks_exact(4).map(|p| p[0]).collect());
    }
    Ok(out)
}

impl Surfaces {
    /// Reads them when the game begins and when somebody has saved one. Gives what is wrong with them.
    pub fn follow(&mut self, game: Option<PathBuf>) -> Vec<String> {
        let folder = game.map(|g| g.join("surfaces"));
        if folder == self.folder && self.looked.is_some_and(|t| t.elapsed() < LOOKS) {
            return Vec::new();
        }
        self.looked = Some(Instant::now());
        if folder == self.folder && self.seen.iter().all(|(path, old)| date(path) == *old) {
            return Vec::new();
        }
        self.folder = folder;
        self.all.clear();
        self.changes += 1;
        self.seen.clear();
        let Some(folder) = &self.folder else { return Vec::new() };
        let list = folder.join("surfaces.txt");
        self.seen.push((list.clone(), date(&list)));
        let Ok(text) = std::fs::read_to_string(&list) else { return Vec::new() };
        let mut troubles = Vec::new();
        let mut lines = Vec::new();
        for line in text.lines().map(|l| l.split('#').next().unwrap_or("").trim()).filter(|l| !l.is_empty()) {
            match line_of(line) {
                Ok(line) => lines.push(line),
                Err(why) => troubles.push(why),
            }
        }
        for end in ["", "-h"] {
            self.seen.extend(lines.iter().map(|l| folder.join(format!("{}{end}.png", l.name))).map(|path| (path.clone(), date(&path))));
        }
        let mut made: Vec<_> = lines.iter().map(|l| (l, None)).collect();
        // There are none most of the time, and then once.
        let pool = Pool::for_this_machine();
        pool.slices(&mut made, 1, |_, some| some.iter_mut().for_each(|(line, out)| *out = Some(read(folder, line))));
        self.all.resize_with(SHEETS, || None);
        for (line, made) in made {
            match made {
                Some(Ok(surface)) => self.all[line.number] = Some(surface),
                Some(Err(why)) => troubles.push(why),
                None => {}
            }
        }
        troubles
    }

    /// Those of a game that has some.
    pub fn some(&self) -> Option<&[Option<Surface>]> {
        (!self.all.is_empty()).then_some(&self.all[..])
    }
}

/// The number of the sheet in the last byte of a corner's colour, or 0.
#[inline(always)]
pub(crate) fn number_of(byte: u8) -> u32 {
    if (byte as usize) < SHEETS { byte as u32 } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wide::{Plain8, LANES};

    fn checks(side: usize) -> Surface {
        let pixels: Vec<u8> = (0..side * side).flat_map(|i| if (i % side / 4 + i / side / 4) % 2 == 0 { [128, 128, 128, 255] } else { [255, 0, 64, 255] }).collect();
        Surface::new(2.0, side, &pixels)
    }

    #[test]
    fn a_sheet_multiplies_and_goes_on_over_its_borders() {
        let s = checks(16);
        assert_eq!(s.levels.len(), 5);
        let near = s.look([[1e-4, 0.0], [0.0, 1e-4]]);
        let at = |u: f32, v: f32| s.eight(Plain8::all(u), Plain8::all(v), &near).map(|c| c.array()[LANES - 1]);
        assert_eq!(at(0.1, 0.1), [1.0; 3], "128 leaves a colour as it is");
        for (u, v) in [(0.35, 0.1), (-0.65, 0.1), (3.35, -7.9)] {
            let c = at(u, v);
            assert!((c[0] - 3.97).abs() < 0.01 && c[1] == 0.0 && (c[2] - 0.25).abs() < 1e-3, "{u} {v}: {c:?}");
        }
    }

    #[test]
    fn far_away_only_the_mean_light_is_left() {
        let s = checks(16);
        let far = s.look([[3.0, 0.0], [0.0, 3.0]]);
        let c = s.eight(Plain8::count() * Plain8::all(0.37), Plain8::all(0.2), &far).map(|c| c.array());
        assert!(c[0].iter().all(|r| (r - 2.48).abs() < 0.03), "{c:?}");
        // Ground at a low angle: two looks at a finer size than for something round.
        let (round, long) = (s.look([[0.25, 0.0], [0.0, 0.25]]), s.look([[0.06, 0.0], [0.0, 0.25]]));
        assert!(long.level < round.level && long.beside.is_some() && round.beside.is_none());
    }

    #[test]
    fn a_sheet_that_was_saved_again_is_read_again() {
        let game = std::env::temp_dir().join(format!("aero-surfaces-{}", std::process::id()));
        std::fs::create_dir_all(game.join("surfaces")).unwrap();
        let mut all = Surfaces::default();
        assert!(all.follow(Some(game.clone())).is_empty() && all.some().is_none(), "a game without any");
        let list = game.join("surfaces/surfaces.txt");
        std::fs::write(&list, "# the first\n4 gone 2 0 0\n").unwrap();
        all.looked = None;
        let troubles = all.follow(Some(game.clone()));
        assert!(troubles.len() == 1 && troubles[0].contains("gone.png") && all.some().is_some(), "{troubles:?}");
        let before = all.changes;
        assert!(all.follow(Some(game.clone())).is_empty() && all.changes == before, "not at once again");
        all.looked = None;
        assert!(all.follow(Some(game.clone())).is_empty() && all.changes == before, "nothing is new");
        std::fs::remove_file(&list).unwrap();
        all.looked = None;
        all.follow(Some(game.clone()));
        assert!(all.some().is_none() && all.changes > before);
        std::fs::remove_dir_all(game).unwrap();
    }

    #[test]
    fn a_line_says_what_is_wrong() {
        assert!(line_of("3 bricks 2.5 0.4 0.1").is_ok_and(|l| l.number == 3 && l.metres == 2.5 && l.bump == 0.4));
        assert!(line_of("3 bricks 2.5").is_ok());
        for bad in ["bricks", "0 bricks 2", "32 bricks 2", "3 bricks 0", "3 ../x 2", "3 bricks 2 x"] {
            assert!(line_of(bad).is_err(), "{bad}");
        }
    }
}
