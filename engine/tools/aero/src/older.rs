//! Lets a program for Linux start on older systems than the one that built it.
//!
//! Rust's library asks for a few new functions of the C library only weakly: without them it takes another way. But the
//! linker writes their version down as needed, and an older system then refuses the whole program.
use std::collections::BTreeSet;
use std::path::Path;

const SYMBOLS: u32 = 11;
const VERSIONS_NEEDED: u32 = 0x6fff_fffe;
const VERSION_OF_EACH: u32 = 0x6fff_ffff;
const WEAK: u16 = 2;

struct Elf(Vec<u8>);

impl Elf {
    fn number(&self, at: usize, size: usize) -> Option<usize> {
        let bytes = self.0.get(at..at.checked_add(size)?)?;
        Some(bytes.iter().rev().fold(0, |sum, b| sum << 8 | *b as usize))
    }

    fn text(&self, at: usize) -> Option<String> {
        let rest = self.0.get(at..)?;
        let end = rest.iter().position(|b| *b == 0)?;
        Some(String::from_utf8_lossy(&rest[..end]).into_owned())
    }

    /// Where a section of this kind begins, its size, and the number of the one that it belongs to.
    fn section(&self, kind: u32) -> Option<(usize, usize, usize)> {
        (0..self.number(0x3c, 2)?).find(|i| self.header(*i, 4, 4) == Some(kind as usize)).and_then(|i| {
            Some((self.header(i, 0x18, 8)?, self.header(i, 0x20, 8)?, self.header(i, 0x28, 4)?))
        })
    }

    fn header(&self, section: usize, field: usize, size: usize) -> Option<usize> {
        self.number(self.number(0x28, 8)?.checked_add(section * 64 + field)?, size)
    }

    /// Marks what is only wanted, and gives the newest version of glibc that is still needed.
    fn loosen(&mut self) -> Option<(u32, u32)> {
        let (symbols, size, _) = self.section(SYMBOLS)?;
        let (each, ..) = self.section(VERSION_OF_EACH)?;
        let mut needed = BTreeSet::new();
        for i in 0..size / 24 {
            let (info, home) = (self.number(symbols + i * 24 + 4, 1)?, self.number(symbols + i * 24 + 6, 2)?);
            // From elsewhere, and not weak.
            if home == 0 && info >> 4 != 2 {
                needed.insert(self.number(each + i * 2, 2)? & 0x7fff);
            }
        }
        let (mut file, _, texts) = self.section(VERSIONS_NEEDED)?;
        let texts = self.header(texts, 0x18, 8)?;
        let mut newest = (0, 0);
        loop {
            let mut one = file + self.number(file + 8, 4)?;
            for _ in 0..self.number(file + 2, 2)? {
                let name = self.text(texts + self.number(one + 8, 4)?)?;
                let version = name.strip_prefix("GLIBC_").and_then(|v| {
                    let mut parts = v.split('.').map(|n| n.parse().ok());
                    Some((parts.next()??, parts.next()??))
                });
                if needed.contains(&self.number(one + 6, 2)?) {
                    newest = newest.max(version.unwrap_or_default());
                } else {
                    let flags = self.number(one + 4, 2)? as u16 | WEAK;
                    self.0.get_mut(one + 4..one + 6)?.copy_from_slice(&flags.to_le_bytes());
                }
                one += self.number(one + 12, 4)?;
            }
            match self.number(file + 12, 4)? {
                0 => return Some(newest),
                next => file += next,
            }
        }
    }
}

/// Gives the oldest glibc that the file now starts with, such as `(2, 35)`.
pub fn loosen(file: &Path) -> Result<(u32, u32), String> {
    let fail = |e: std::io::Error| format!("{}: {e}", file.display());
    let mut elf = Elf(std::fs::read(file).map_err(fail)?);
    if !elf.0.starts_with(b"\x7fELF\x02\x01") {
        return Err(format!("{} isn't a program for Linux with 64 bits", file.display()));
    }
    let newest = elf.loosen().ok_or_else(|| format!("{} has no list of versions", file.display()))?;
    std::fs::write(file, elf.0).map_err(fail)?;
    Ok(newest)
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn an_older_system_starts_it() {
    let file = std::env::temp_dir().join(format!("aero-test-older-{}", std::process::id()));
    std::fs::copy(std::env::current_exe().unwrap(), &file).unwrap();
    let newest = loosen(&file).unwrap();
    assert!(newest > (2, 16) && newest < (2, 39), "{newest:?}");
    let done = std::process::Command::new(&file).args(["--list", "an_older"]).output().unwrap();
    assert!(String::from_utf8_lossy(&done.stdout).contains("an_older_system_starts_it"));
    assert_eq!(loosen(&file).unwrap(), newest, "the second time changes nothing");
    std::fs::remove_file(file).unwrap();
}
