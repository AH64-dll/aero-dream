//! Words as flat pictures: one page of letters for all sizes, and lines that are only shaped once.
use crate::flat::{Flat, Patch, LETTER};
use crate::{Library, Result};
use aero_assets::{load_font_chain, read_font_file, DynamicSdfFont, PositionedGlyph};
use aero_gpu::{Commands, Format, Gpu, Image, ImageDesc};
use aero_math::{Vec3, Vec4};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Lines that are kept although nobody shows them any more.
const SPARE: usize = 256;

pub(crate) struct Letters {
    font: DynamicSdfFont,
    pages: Vec<Image>,
    game_dir: Option<PathBuf>,
    lines: Lines,
    /// Files that labels name, and which font each of them is.
    named: BTreeMap<String, Option<usize>>,
    /// Goes up when letters are added.
    pub changes: u64,
}

/// A line with its letters where they belong, for a size of 1.
struct Line {
    letters: Vec<PositionedGlyph>,
    width: f32,
    /// Its letters touch, as Arabic ones do.
    is_joined: bool,
    used: u64,
}

/// Shaping a line costs more than drawing it, and most lines stay the same from picture to picture.
#[derive(Default)]
struct Lines {
    known: BTreeMap<Option<usize>, BTreeMap<String, Line>>,
    turn: u64,
}

impl Lines {
    fn get(&mut self, font: &mut DynamicSdfFont, text: &str, first: Option<usize>) -> &Line {
        let lines = self.known.entry(first).or_default();
        if !lines.contains_key(text) {
            let letters = font.shape_text_in(text, 1.0, None, first);
            let width = letters.iter().map(|l| l.glyph.advance).sum();
            let is_joined = text.contains(|c| ('\u{600}'..='\u{8ff}').contains(&c));
            lines.insert(text.to_string(), Line { letters, width, is_joined, used: 0 });
        }
        let line = lines.get_mut(text).expect("it was put there just now");
        line.used = self.turn;
        line.letters.iter().for_each(|l| font.keep_page(l.page));
        line
    }

    /// A clock writes another line each second, so old ones go.
    fn turn(&mut self) {
        self.turn += 1;
        if self.known.values().map(BTreeMap::len).sum::<usize>() > SPARE {
            let turn = self.turn;
            self.known.values_mut().for_each(|lines| lines.retain(|_, l| l.used + 2 >= turn));
        }
    }
}

fn font_of(game_dir: Option<&Path>) -> DynamicSdfFont {
    let (primary, fallbacks) = load_font_chain(game_dir);
    let mut font = DynamicSdfFont::new(primary, 512, 512, 48);
    fallbacks.into_iter().for_each(|f| font.add_fallback(f));
    font
}

impl Letters {
    pub fn new(gpu: &mut Gpu) -> Result<Letters> {
        Self::for_game(gpu, None)
    }

    /// Loads game fonts first, then built-in Aero Sans, then fontconfig system fallbacks.
    pub fn for_game(gpu: &mut Gpu, game_dir: Option<&Path>) -> Result<Letters> {
        let mut font = font_of(game_dir);
        let (width, height, pixels) = font.page_r8(0).ok_or("no font page 0")?;
        let image = gpu.image(&ImageDesc { width, height, format: Format::R8, ..Default::default() })?;
        gpu.now(|c| c.write_image(&image, 0, 0, pixels))?;
        let _ = font.take_dirty_pages();
        Ok(Letters { font, pages: vec![image], game_dir: game_dir.map(Path::to_path_buf), lines: Lines::default(), named: BTreeMap::new(), changes: 1 })
    }

    /// Reloads fonts inside an active command buffer if the game folder changed.
    /// Old page images retire safely once in-flight frames finish.
    pub fn use_game_dir(&mut self, c: &mut Commands, game_dir: Option<&Path>) -> Result<()> {
        if self.game_dir.as_deref() == game_dir {
            return Ok(());
        }
        let mut font = font_of(game_dir);
        let (width, height, pixels) = font.page_r8(0).ok_or("no font page 0")?;
        let image = c.gpu.image(&ImageDesc { width, height, format: Format::R8, ..Default::default() })?;
        c.write_image(&image, 0, 0, pixels)?;
        c.barrier(Commands::COPY, Commands::RASTER);
        let _ = font.take_dirty_pages();
        let (game_dir, changes) = (game_dir.map(Path::to_path_buf), self.changes + 1);
        let next = Letters { font, pages: vec![image], game_dir, lines: Lines::default(), named: BTreeMap::new(), changes };
        let old = std::mem::replace(self, next);
        old.destroy(c.gpu);
        Ok(())
    }

    /// Reads the font files that labels name, each once. Those that aren't there are looked for again.
    pub fn learn<'a>(&mut self, names: impl Iterator<Item = &'a str>, library: &Library, troubles: &mut Vec<String>) {
        for name in names {
            if name.is_empty() || self.named.get(name).is_some_and(Option::is_some) {
                continue;
            }
            let font = library.find(name).as_deref().and_then(read_font_file);
            let number = font.and_then(|f| self.font.add_named(f));
            if number.is_none() {
                troubles.push(format!("label.font '{name}' is no .ttf or .otf file of the game"));
            }
            self.named.insert(name.to_string(), number);
        }
    }

    /// Uploads finished SDF glyph pages. Returns `true` if any page changed.
    pub fn sync(&mut self, c: &mut Commands, waits: bool) -> Result<bool> {
        self.font.begin_frame();
        self.lines.turn();
        if waits && self.font.pending_count() > 0 {
            self.font.flush_all(Duration::from_secs(5));
        } else {
            let _ = self.font.poll_uploads(400);
        }
        let dirty = self.font.take_dirty_pages();
        if dirty.is_empty() {
            return Ok(false);
        }
        // Prevent overwriting an atlas page while an earlier frame's fragment shader reads it.
        if dirty.iter().any(|&pi| pi < self.pages.len()) {
            c.barrier(Commands::RASTER, Commands::COPY);
        }
        for pi in dirty {
            let Some((width, height, pixels)) = self.font.page_r8(pi) else { continue };
            while self.pages.len() <= pi {
                let desc = ImageDesc { width, height, format: Format::R8, ..Default::default() };
                self.pages.push(c.gpu.image(&desc)?);
            }
            c.write_image(&self.pages[pi], 0, 0, pixels)?;
        }
        c.barrier(Commands::COPY, Commands::RASTER);
        self.changes += 1;
        // Their letters may have moved, or were still missing.
        self.lines.known.clear();
        Ok(true)
    }

    /// The page of letters that is this texture, counted from 1.
    pub fn page_of(&self, texture: u32) -> Option<u32> {
        self.pages.iter().position(|p| p.texture == texture).map(|n| n as u32 + 1)
    }

    /// Width, height and how far borders are, for each page.
    pub fn sheets(&self) -> impl Iterator<Item = (u32, u32, &[u8])> {
        (0..self.pages.len()).map_while(|n| self.font.page_r8(n))
    }

    #[allow(dead_code)]
    pub fn has_pending(&self) -> bool {
        self.font.pending_count() > 0
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        self.pages.iter().for_each(|img| gpu.destroy_image(img));
    }

    pub fn width(&mut self, line: &str) -> f32 {
        self.lines.get(&mut self.font, line, None).width
    }

    /// Lines of words with kerning, Arabic shaping, RTL visual ordering, and fallback pages.
    #[allow(clippy::too_many_arguments)]
    pub fn put(&mut self, out: &mut Vec<Flat>, text: &str, font: &str, align: f32, start: Vec3, right: Vec3, down: Vec3, base: Flat) -> Patch {
        let mut widest = 0.0f32;
        let mut rows = 0;
        let first = self.named.get(font).copied().flatten();
        for line in text.lines() {
            let line = self.lines.get(&mut self.font, line, first);
            widest = widest.max(line.width);
            let x0 = -align * line.width;
            let row_y = rows as f32 * 1.25 + 0.85;
            let mut draw = |look: Flat| {
                for pg in &line.letters {
                    let g = &pg.glyph;
                    let Some(img) = self.pages.get(pg.page as usize).filter(|_| g.w > 0.0) else { continue };
                    // `gpos` y_offset is Y-up while `down` points Y-down.
                    out.push(Flat {
                        corner: start + right * (x0 + pg.x + g.offset_x) + down * (row_y - pg.y + g.offset_y),
                        across: right * g.w,
                        down: down * g.h,
                        uv: Vec4::from_array(g.uv),
                        image: img.texture,
                        how: look.how | LETTER,
                        ..look
                    });
                }
            };
            if line.is_joined && base.soft > 0.0 {
                // First all outlines, or that of each letter would cut through the one before.
                draw(Flat { color: base.edge.xyz().extend(base.edge.w * base.color.w), ..base });
                draw(Flat { soft: 0.0, ..base });
            } else {
                draw(base);
            }
            rows += 1;
        }
        let across = right * widest;
        Patch { corner: start - across * align, across, down: down * (rows as f32 * 1.25), how: base.how, ..Default::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_shaped_once_and_old_ones_go() {
        let (mut font, mut lines) = (DynamicSdfFont::with_builtin(512, 512, 48), Lines::default());
        let width = lines.get(&mut font, "Score", None).width;
        assert!(width > 1.0 && !lines.get(&mut font, "Score", None).is_joined);
        assert_eq!(lines.known[&None].len(), 1);
        // The same words in another font are another line.
        let other = font.add_named(load_font_chain(None).0);
        lines.get(&mut font, "Score", other);
        assert_eq!(lines.known.len(), 2);
        for n in 0..2 * SPARE {
            lines.turn();
            lines.get(&mut font, &format!("{n} m"), None);
            assert_eq!(lines.get(&mut font, "Score", None).width, width);
        }
        assert!(lines.known[&None].len() <= SPARE + 1, "a clock would fill the memory");
        assert!(lines.known[&None].contains_key("Score") && lines.known[&other].is_empty());
    }
}
