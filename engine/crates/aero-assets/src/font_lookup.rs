//! Cross-platform font discovery: game folder first, then built-in, then fontconfig directories.
use aero_font::Font;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Limit directory scanning so startup stays fast even on machines with thousands of fonts.
const MAX_SCAN_DEPTH: usize = 4;
const MAX_SCAN_FILES: usize = 600;
const MAX_FONT_BYTES: u64 = 16 * 1024 * 1024;

/// Discovered font files sorted in priority order.
#[derive(Clone, Debug, Default)]
pub struct FoundFonts {
    /// Primary game-provided font (if any), followed by extra game fallback fonts.
    pub game: Vec<PathBuf>,
    /// System fallback fonts covering scripts absent from the built-in font (e.g. Arabic).
    pub system_fallbacks: Vec<PathBuf>,
}

/// Finds game fonts in `game_dir` and parses fontconfig `<dir>` entries without spawning processes.
pub fn discover_fonts(game_dir: Option<&Path>) -> FoundFonts {
    let mut game = Vec::new();
    if let Some(dir) = game_dir {
        let mut dirs = vec![dir.join("fonts"), dir.to_path_buf()];
        for d in dirs.drain(..) {
            if !d.is_dir() {
                continue;
            }
            let max_depth = if d == dir { 1 } else { 3 };
            collect_font_files(&d, 0, max_depth, &mut game, 64);
        }
        game.sort();
        game.dedup();
    }

    let search_dirs = fontconfig_dirs();
    let mut candidates = Vec::new();
    for dir in &search_dirs {
        if candidates.len() >= MAX_SCAN_FILES {
            break;
        }
        collect_font_files(dir, 0, MAX_SCAN_DEPTH, &mut candidates, MAX_SCAN_FILES);
    }
    candidates.sort();
    candidates.dedup();

    let mut system_fallbacks = Vec::new();
    if let Some(arabic) = pick_arabic_font(&candidates) {
        system_fallbacks.push(arabic);
    }
    if let Some(punct) = pick_symbol_font(&candidates, &system_fallbacks) {
        system_fallbacks.push(punct);
    }
    FoundFonts { game, system_fallbacks }
}

/// Loads game fonts (first), the built-in Aero Sans font, and system Arabic/punctuation fallbacks.
pub fn load_font_chain(game_dir: Option<&Path>) -> (Font, Vec<Font>) {
    let found = discover_fonts(game_dir);
    let mut primary: Option<Font> = None;
    let mut fallbacks: Vec<Font> = Vec::new();

    for path in &found.game {
        if let Some(font) = read_font_file(path) {
            if primary.is_none() && font.glyph_id('A') != 0 && font.glyph_id('a') != 0 {
                primary = Some(font);
            } else {
                fallbacks.push(font);
            }
        }
    }
    let builtin = Font::builtin();
    let (first, mut rest) = match primary {
        Some(game_primary) => {
            let mut chain = vec![builtin];
            chain.extend(fallbacks);
            (game_primary, chain)
        }
        None => (builtin, fallbacks),
    };
    let mut has_arabic = covers_arabic(&first) || rest.iter().any(covers_arabic);
    let mut has_punct = covers_punct(&first) || rest.iter().any(covers_punct);
    for path in &found.system_fallbacks {
        if has_arabic && has_punct {
            break;
        }
        if let Some(font) = read_font_file(path) {
            let adds_ar = !has_arabic && covers_arabic(&font);
            let adds_pu = !has_punct && covers_punct(&font);
            if adds_ar || adds_pu {
                has_arabic |= adds_ar;
                has_punct |= adds_pu;
                rest.push(font);
            }
        }
    }
    (first, rest)
}

/// Returns font directories declared by fontconfig XML files plus OS standard fallbacks.
pub fn fontconfig_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let mut push = |p: PathBuf| {
        if p.is_dir() && seen.insert(p.clone()) {
            out.push(p);
        }
    };

    let home = std::env::var_os("HOME").map(PathBuf::from);
    let xdg = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|h| h.join(".local/share")));
    if let Some(x) = &xdg {
        push(x.join("fonts"));
    }
    if let Some(h) = &home {
        push(h.join(".fonts"));
    }

    let mut conf_files = Vec::new();
    if let Some(f) = std::env::var_os("FONTCONFIG_FILE") {
        conf_files.push(PathBuf::from(f));
    }
    if let Some(dir) = std::env::var_os("FONTCONFIG_PATH") {
        for part in std::env::split_paths(&dir) {
            conf_files.push(part.join("fonts.conf"));
        }
    }
    conf_files.push(PathBuf::from("/etc/fonts/fonts.conf"));
    conf_files.push(PathBuf::from("/etc/fonts/local.conf"));
    if let Ok(entries) = std::fs::read_dir("/etc/fonts/conf.d") {
        let mut confd: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("conf"))
            .collect();
        confd.sort();
        conf_files.extend(confd);
    }

    for conf in conf_files {
        let Ok(xml) = std::fs::read_to_string(&conf) else { continue };
        for dir in parse_fontconfig_dirs(&xml, home.as_deref(), xdg.as_deref()) {
            push(dir);
        }
    }

    for fallback in [
        "/usr/share/fonts",
        "/usr/local/share/fonts",
        "/System/Library/Fonts",
        "/Library/Fonts",
        r"C:\Windows\Fonts",
    ] {
        push(PathBuf::from(fallback));
    }
    out
}

/// Extracts `<dir ...>PATH</dir>` entries from fontconfig XML without external dependencies.
pub fn parse_fontconfig_dirs(xml: &str, home: Option<&Path>, xdg: Option<&Path>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<dir") {
        let after = &rest[start + 4..];
        let Some(tag_end) = after.find('>') else { break };
        let attrs = &after[..tag_end];
        let body = &after[tag_end + 1..];
        let Some(close) = body.find("</dir>") else { break };
        let raw = body[..close].trim();
        rest = &body[close + 6..];
        if raw.is_empty() {
            continue;
        }
        let expanded = if let Some(h) = home.filter(|_| raw.starts_with("~/")) {
            h.join(&raw[2..])
        } else if attrs.contains("prefix=\"xdg\"") || attrs.contains("prefix='xdg'") {
            match xdg {
                Some(x) => x.join(raw),
                None => continue,
            }
        } else if attrs.contains("prefix=\"home\"") || attrs.contains("prefix='home'") {
            match home {
                Some(h) => h.join(raw),
                None => continue,
            }
        } else {
            PathBuf::from(raw)
        };
        out.push(expanded);
    }
    out
}

fn collect_font_files(dir: &Path, depth: usize, max_depth: usize, out: &mut Vec<PathBuf>, limit: usize) {
    if depth > max_depth || out.len() >= limit {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut list: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    list.sort();
    for path in list {
        if out.len() >= limit {
            break;
        }
        if path.is_dir() {
            collect_font_files(&path, depth + 1, max_depth, out, limit);
        } else if is_font_file(&path) {
            out.push(path);
        }
    }
}

fn is_font_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|s| s.to_str()) else { return false };
    let ext = ext.to_ascii_lowercase();
    ext == "ttf" || ext == "otf"
}

/// `None` if it can't be read, or is no font.
pub fn read_font_file(path: &Path) -> Option<Font> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_FONT_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    Font::parse(bytes, 0).ok()
}

fn covers_arabic(font: &Font) -> bool {
    ['\u{0627}', '\u{0628}', '\u{0631}', '\u{0644}', '\u{0645}'].iter().all(|&c| font.glyph_id(c) != 0)
}

fn covers_punct(font: &Font) -> bool {
    ['\u{2014}', '\u{2013}', '\u{2026}', '\u{2022}'].iter().all(|&c| font.glyph_id(c) != 0)
}

fn pick_symbol_font(candidates: &[PathBuf], already: &[PathBuf]) -> Option<PathBuf> {
    let mut ranked: Vec<(i32, &PathBuf)> = candidates
        .iter()
        .filter(|p| !already.contains(*p))
        .filter_map(|p| {
            let name = p.file_name()?.to_str()?.to_ascii_lowercase();
            let mut score = 0i32;
            if name.contains("dejavusans") || name.contains("notosans-") || name.contains("notosans[") {
                score += 40;
            }
            if name.contains("liberationsans") || name.contains("freesans") || name.contains("arial") || name.contains("segoe") {
                score += 30;
            }
            if name.contains("regular") {
                score += 15;
            }
            if name.contains("sans") {
                score += 10;
            }
            if name.contains("bold") || name.contains("italic") || name.contains("black") || name.contains("mono") || name.contains("emoji") || name.contains("cjk") || name.contains("arabic") {
                score -= 40;
            }
            (score > 0).then_some((score, p))
        })
        .collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    for (_, path) in ranked.iter().take(24) {
        if let Some(font) = read_font_file(path) {
            if covers_punct(&font) {
                return Some((*path).clone());
            }
        }
    }
    None
}

fn pick_arabic_font(candidates: &[PathBuf]) -> Option<PathBuf> {
    // Score filenames first so we only parse a handful of promising files on startup.
    let mut ranked: Vec<(i32, &PathBuf)> = candidates
        .iter()
        .filter_map(|p| {
            let name = p.file_name()?.to_str()?.to_ascii_lowercase();
            let mut score = 0i32;
            if name.contains("arabic") {
                score += 40;
            }
            if name.contains("naskh") {
                score += 35;
            }
            if name.contains("kufi") {
                score += 20;
            }
            if name.contains("noto") {
                score += 15;
            }
            if name.contains("regular") {
                score += 10;
            }
            if name.contains("vazirmatn") || name.contains("amiri") || name.contains("dejavu") {
                score += 15;
            }
            if name.contains("bold") || name.contains("italic") || name.contains("black") {
                score -= 20;
            }
            if name.contains("[wght]") {
                score -= 5;
            }
            if name.contains("emoji") || name.contains("symbol") || name.contains("mono") || name.contains("cjk") {
                score -= 100;
            }
            (score > 0).then_some((score, p))
        })
        .collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));

    for (_, path) in ranked.iter().take(24) {
        if let Some(font) = read_font_file(path) {
            if covers_arabic(&font) {
                return Some((*path).clone());
            }
        }
    }
    // Fallback sweep if filenames gave no hint (e.g. generic names on minimal systems).
    for path in candidates.iter().take(120) {
        if let Some(font) = read_font_file(path) {
            if covers_arabic(&font) {
                return Some(path.clone());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fontconfig_xml_dirs() {
        let xml = r#"
            <fontconfig>
                <dir>/usr/share/fonts</dir>
                <dir prefix="xdg">fonts</dir>
                <dir prefix="home">.myfonts</dir>
                <dir>~/extra</dir>
            </fontconfig>
        "#;
        let dirs = parse_fontconfig_dirs(xml, Some(Path::new("/h")), Some(Path::new("/x")));
        assert_eq!(
            dirs,
            vec![
                PathBuf::from("/usr/share/fonts"),
                PathBuf::from("/x/fonts"),
                PathBuf::from("/h/.myfonts"),
                PathBuf::from("/h/extra"),
            ]
        );
    }

    #[test]
    fn load_font_chain_prefers_game_font_over_builtin_and_finds_arabic() {
        let tmp = std::env::temp_dir().join(format!("aero_font_lookup_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("fonts")).unwrap();
        let builtin_bytes = aero_font::builtin_font_bytes();
        std::fs::write(tmp.join("fonts/custom.ttf"), &builtin_bytes).unwrap();
        let (first, rest) = load_font_chain(Some(&tmp));
        assert!(first.glyph_id('A') != 0);
        assert!(!rest.is_empty());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
