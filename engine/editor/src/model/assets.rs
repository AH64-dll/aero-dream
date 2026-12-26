//! Asset folder discovery and classification (zero GUI dependency).

use crate::model::commands::{AssetKind, classify_asset};
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct AssetEntry {
    pub rel_path: String,
    pub abs_path: String,
    pub name: String,
    pub kind: AssetKind,
    pub bytes: u64,
}

pub fn scan_assets(folder: &Path) -> Vec<AssetEntry> {
    let mut out = Vec::new();
    walk_dir(folder, folder, 0, &mut out);
    out.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    out
}

fn walk_dir(root: &Path, dir: &Path, depth: usize, out: &mut Vec<AssetEntry>) {
    if depth > 4 || out.len() >= 512 { return; }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let path = entry.path();
        let Some(fname) = path.file_name().and_then(|n| n.to_str()) else { continue };
        if fname.starts_with('.') { continue; }
        if path.is_dir() {
            walk_dir(root, &path, depth + 1, out);
            continue;
        }
        if depth == 0 && fname == "start.aero" { continue; }
        let kind = classify_asset(fname);
        if kind == AssetKind::Other { continue; }
        let Ok(rel) = path.strip_prefix(root) else { continue };
        let rel_path = rel.to_string_lossy().replace('\\', "/");
        let bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
        out.push(AssetEntry {
            rel_path,
            abs_path: path.to_string_lossy().to_string(),
            name: fname.to_string(),
            kind,
            bytes,
        });
    }
}

pub fn format_bytes(b: u64) -> String {
    if b < 1024 {
        format!("{b} B")
    } else if b < 1024 * 1024 {
        format!("{:.1} KB", b as f64 / 1024.0)
    } else {
        format!("{:.1} MB", b as f64 / (1024.0 * 1024.0))
    }
}
