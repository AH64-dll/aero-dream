//! Levels that are written as rows of letters, as in `"....|..=.|####"`. Physics and pictures read them the same way.

/// Most tiles on a side.
const MOST: usize = 256;

/// A map that was read. The first row is the lowest one, as heights are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tiles {
    pub width: usize,
    pub height: usize,
    /// For each tile 0 if it is empty, or else 1 and the number of its picture.
    pub cells: Vec<u16>,
    /// 1 where nothing can pass.
    pub solid: Vec<u8>,
}

impl Tiles {
    /// `rows` go from the top to the bottom, with `|`, `/` or a new line between them. A dot or a space is empty.
    /// The place of a letter in `letters` is the number of its picture, and one that isn't there gets the first.
    /// Those in `open` are only seen. What is beyond 256 tiles is left out.
    pub fn read(rows: &str, letters: &str, open: &str) -> Tiles {
        let mut lines: Vec<&str> = rows.split(['|', '/', '\n']).map(|l| l.trim_end_matches('\r')).collect();
        // A quote that begins or ends on a line of its own adds no row.
        if lines.first().is_some_and(|l| l.is_empty()) {
            lines.remove(0);
        }
        if lines.last().is_some_and(|l| l.trim().is_empty()) {
            lines.pop();
        }
        lines.truncate(MOST);
        let width = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0).min(MOST);
        let height = lines.len();
        let mut out = Tiles { width, height, cells: vec![0; width * height], solid: vec![0; width * height] };
        for (y, line) in lines.iter().rev().enumerate() {
            for (x, letter) in line.chars().take(width).enumerate() {
                if matches!(letter, '.' | ' ') {
                    continue;
                }
                let picture = letters.chars().position(|l| l == letter).unwrap_or(0);
                out.cells[y * width + x] = picture.min(u16::MAX as usize - 1) as u16 + 1;
                out.solid[y * width + x] = !open.contains(letter) as u8;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::Tiles;

    #[test]
    fn the_last_row_is_the_floor() {
        let t = Tiles::read("..~|.=|###", "#=~", "~");
        assert_eq!((t.width, t.height), (3, 3));
        assert_eq!(t.cells, [1, 1, 1, 0, 2, 0, 0, 0, 3]);
        assert_eq!(t.solid, [1, 1, 1, 0, 1, 0, 0, 0, 0]);
        assert_eq!(t, Tiles::read("\n..~\r\n.=\n###\n", "#=~", "~"));
        assert_eq!(Tiles::read("", "", ""), Tiles::default());
        assert_eq!(Tiles::read(&"#".repeat(999), "", "").width, 256);
    }
}
