//! Letters of all scripts, from the engine's own font, a font of the game, or one of the computer. Each is drawn once
//! into a page as distances to its edge, so that it stays sharp at any size.
use crate::{Library, Result};
use aero_assets::DynamicSdfFont;
use aero_font::Font;
use aero_gpu::{Commands, Format, Gpu, Image, ImageDesc};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

/// Pixels on a side of a page, and of the square for one letter.
const PAGE: u32 = 1024;
const CELL: u32 = 64;
/// With 256 letters each.
const MOST_PAGES: usize = 8;
/// From one end of the distances to the other, in pixels of a page. The same as in `aero_assets::sdf_font`.
const RANGE: f32 = 8.0;
/// From the top of a line to the feet of its letters, as a part of its height.
const FEET: f32 = 0.82;
/// Frames that a line is kept for after nobody has shown it.
const KEEPS: u32 = 600;

/// Fonts that come with computers, for scripts that no font of the game has. The first with a letter is taken.
#[cfg(windows)]
const COMPUTER: [&str; 8] = [
    "C:/Windows/Fonts/segoeui.ttf", "C:/Windows/Fonts/arial.ttf", "C:/Windows/Fonts/msyh.ttc", "C:/Windows/Fonts/YuGothM.ttc",
    "C:/Windows/Fonts/malgun.ttf", "C:/Windows/Fonts/Nirmala.ttf", "C:/Windows/Fonts/LeelawUI.ttf", "C:/Windows/Fonts/seguisym.ttf",
];
#[cfg(not(windows))]
const COMPUTER: [&str; 8] = [
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "/usr/share/fonts/TTF/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/noto/NotoSansArabic-Regular.ttf", "/usr/share/fonts/noto/NotoSansArabic-Regular.ttf",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/noto/NotoSansDevanagari-Regular.ttf", "/usr/share/fonts/truetype/freefont/FreeSans.ttf",
];

/// One letter, for a line that is 1 high. Down is positive.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Letter {
    pub image: u32,
    pub uv: [f32; 4],
    pub at: [f32; 2],
    pub size: [f32; 2],
    /// How much an outline that is as wide as a line is high would take of the distances.
    pub reach: f32,
}

#[derive(Debug, Default)]
pub(crate) struct Line {
    pub letters: Vec<Letter>,
    pub width: f32,
}

struct Kept {
    line: Rc<Line>,
    seen: u32,
}

struct Family {
    font: DynamicSdfFont,
    pages: Vec<Image>,
    lines: BTreeMap<String, Kept>,
    /// Letters that no font has.
    unknown: BTreeSet<char>,
    added: BTreeSet<PathBuf>,
}

/// What there is to read in a picture, by font. The name of the engine's own font is empty.
pub(crate) type Wanted<'a> = BTreeSet<(&'a str, &'a str)>;

#[derive(Default)]
pub(crate) struct Letters {
    families: BTreeMap<String, Family>,
    frame: u32,
    nothing: Rc<Line>,
}

impl Family {
    fn new(font: Font) -> Family {
        let font = DynamicSdfFont::new_with_max_pages(font, PAGE, PAGE, CELL, MOST_PAGES);
        Family { font, pages: Vec::new(), lines: BTreeMap::new(), unknown: BTreeSet::new(), added: BTreeSet::new() }
    }

    /// Looks for fonts that have what is missing: first the engine's own, then those of the game, then the computer's.
    fn complete(&mut self, lines: &[&str], library: &Library, troubles: &mut Vec<String>) {
        let known = |c: &char| c.is_whitespace() || c.is_control() || self.unknown.contains(c) || self.font.has(*c);
        let mut missing: BTreeSet<char> = lines.iter().flat_map(|l| l.chars()).filter(|c| !known(c)).collect();
        if missing.is_empty() {
            return;
        }
        let own = std::iter::once((PathBuf::new(), Some(Font::builtin())));
        let files = library.fonts().into_iter().chain(COMPUTER.iter().map(PathBuf::from));
        let read = files.map(|path| {
            let font = std::fs::read(&path).ok().and_then(|bytes| Font::parse(bytes, 0).ok());
            (path, font)
        });
        for (path, font) in own.chain(read) {
            if missing.is_empty() {
                break;
            }
            let Some(font) = font else { continue };
            let before = missing.len();
            missing.retain(|c| font.glyph_id(*c) == 0);
            if missing.len() < before && self.added.insert(path) {
                self.font.add_fallback(font);
            }
        }
        if !missing.is_empty() {
            let list: String = missing.iter().collect();
            troubles.push(format!("no font has the letters {list}. Put a .ttf or .otf file that has them into the game's folder"));
            self.unknown.extend(missing);
        }
    }

    fn shape(&mut self, text: &str) -> Line {
        let mut line = Line::default();
        for g in self.font.shape_text(text, 1.0, None) {
            if g.glyph.w > 0.0 {
                let up = g.y + g.glyph.offset_y + g.glyph.h;
                line.letters.push(Letter {
                    // The page for now. Its image may not exist yet.
                    image: g.page as u32,
                    uv: g.glyph.uv,
                    at: [g.x + g.glyph.offset_x, FEET - up],
                    size: [g.glyph.w, g.glyph.h],
                    reach: CELL as f32 / g.glyph.w / RANGE,
                });
            }
            line.width += g.glyph.advance;
        }
        line
    }

    fn prepare(&mut self, c: &mut Commands, lines: &[&str], frame: u32, waits: bool) -> Result<()> {
        self.font.begin_frame();
        let evicted = self.font.evictions();
        // Twice, since the first time only tells the font which letters are needed.
        for _ in 0..2 {
            let mut fresh: Vec<(&str, Line)> = Vec::new();
            for text in lines {
                match self.lines.get_mut(*text) {
                    Some(kept) => kept.seen = frame,
                    None => fresh.push((text, self.shape(text))),
                }
            }
            if fresh.is_empty() {
                break;
            }
            if self.font.pending_count() == 0 {
                self.upload(c)?;
                for (text, mut line) in fresh {
                    line.letters.iter_mut().for_each(|l| l.image = self.pages[l.image as usize].texture);
                    self.lines.insert(text.into(), Kept { line: Rc::new(line), seen: frame });
                }
                break;
            }
            if waits {
                self.font.flush_all(Duration::from_secs(10));
            } else {
                self.font.poll_uploads(2000);
            }
        }
        // Letters of a page that made room are elsewhere now. The next frame looks for them again.
        if self.font.evictions() != evicted {
            self.lines.clear();
        }
        if frame % 64 == 0 {
            self.lines.retain(|_, l| frame - l.seen < KEEPS);
        }
        Ok(())
    }

    fn upload(&mut self, c: &mut Commands) -> Result<()> {
        while self.pages.len() < self.font.page_count() {
            let desc = ImageDesc { width: PAGE, height: PAGE, format: Format::R8, ..Default::default() };
            self.pages.push(c.gpu.image(&desc)?);
        }
        let changed = self.font.take_dirty_pages();
        if changed.is_empty() {
            return Ok(());
        }
        c.barrier(Commands::RASTER, Commands::COPY);
        for page in changed {
            if let Some((_, _, pixels)) = self.font.page_r8(page) {
                c.write_image(&self.pages[page], 0, 0, pixels)?;
            }
        }
        c.barrier(Commands::COPY, Commands::RASTER);
        Ok(())
    }
}

impl Letters {
    /// Gets everything ready that is shown in this frame. If it doesn't wait, new words appear a few frames later.
    pub fn prepare(&mut self, c: &mut Commands, wanted: &Wanted, library: &Library, waits: bool) -> Result<Vec<String>> {
        self.frame += 1;
        let mut troubles = Vec::new();
        let mut by_font: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (font, line) in wanted.iter().filter(|w| !w.1.is_empty()) {
            by_font.entry(font).or_default().push(line);
        }
        for (name, lines) in by_font {
            if !self.families.contains_key(name) {
                let font = own_font(name, library).unwrap_or_else(|why| {
                    troubles.push(why);
                    Font::builtin()
                });
                self.families.insert(name.into(), Family::new(font));
            }
            let Some(family) = self.families.get_mut(name) else { continue };
            family.complete(&lines, library, &mut troubles);
            family.prepare(c, &lines, self.frame, waits)?;
        }
        Ok(troubles)
    }

    /// A line that was prepared. Nothing, if it isn't there yet.
    pub fn line(&self, font: &str, text: &str) -> Rc<Line> {
        let kept = self.families.get(font).and_then(|f| f.lines.get(text));
        kept.map_or_else(|| self.nothing.clone(), |k| k.line.clone())
    }

    pub fn destroy(&self, gpu: &mut Gpu) {
        self.families.values().flat_map(|f| &f.pages).for_each(|page| gpu.destroy_image(page));
    }
}

fn own_font(name: &str, library: &Library) -> Result<Font> {
    if name.is_empty() {
        return Ok(Font::builtin());
    }
    let path = library.find(name).ok_or_else(|| format!("{name}: no such font"))?;
    let bytes = std::fs::read(&path).map_err(|e| format!("{name}: {e}"))?;
    Font::parse(bytes, 0).map_err(|e| format!("{name}: {e:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_stand_on_their_feet() {
        let mut family = Family::new(Font::builtin());
        let line = family.shape("Hxg");
        assert_eq!(line.letters.len(), 3);
        // The square around each letter has the same margin on all sides, so its middle is the letter's.
        let middle = |l: &Letter| l.at[1] + l.size[1] * 0.5;
        let [h, x, g] = [0, 1, 2].map(|i| middle(&line.letters[i]));
        assert!(h < x && x < g && h > 0.2 && g < 1.1, "{h} {x} {g}");
        assert!(line.letters.windows(2).all(|w| w[0].at[0] < w[1].at[0]) && line.width > 1.0);
        assert!(line.letters.iter().all(|l| l.reach > 5.0));
    }

    #[test]
    fn words_of_two_fonts_go_from_right_to_left() {
        let mut family = Family::new(Font::builtin());
        // Only where a computer has a font for them.
        family.complete(&["\u{645}\u{631} \u{628}"], &Library::default(), &mut Vec::new());
        if family.font.has('\u{645}') {
            let line = family.font.shape_text("a \u{645}\u{631}-\u{628}", 1.0, Some(0));
            let at = |cluster: u32| line.iter().find(|g| g.cluster == cluster).map(|g| g.x);
            assert!(at(0) < at(5) && at(5) < at(2), "{line:?}");
        }
    }

    #[test]
    fn missing_letters_are_told_once() {
        let mut family = Family::new(Font::builtin());
        let (library, mut troubles) = (Library::default(), Vec::new());
        // Nobody has a letter for this one: it is for private use.
        family.complete(&["ok \u{F8D7}"], &library, &mut troubles);
        family.complete(&["ok \u{F8D7}"], &library, &mut troubles);
        assert_eq!(troubles.len(), 1, "{troubles:?}");
    }
}
