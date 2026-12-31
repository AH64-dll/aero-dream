//! Recursive folder index: finds assets by name with or without extension, flags clashes, suggests fixes.
use crate::types::{AssetError, Result};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct IndexedFile {
    /// Forward-slash path relative to the asset root (e.g. `chars/robot.glb`).
    pub rel_path: String,
    /// Full filesystem path.
    pub abs_path: PathBuf,
    /// Relative path without final extension, lowercased (e.g. `chars/robot`).
    pub rel_stem_lower: String,
    /// File name without directory, lowercased (e.g. `robot.glb`).
    pub file_lower: String,
    /// Base stem without directory or extension, lowercased (e.g. `robot`).
    pub stem_lower: String,
}

#[derive(Clone, Debug, Default)]
pub struct FolderIndex {
    pub root: PathBuf,
    pub entries: Vec<IndexedFile>,
    by_rel_lower: BTreeMap<String, Vec<usize>>,
    by_rel_stem: BTreeMap<String, Vec<usize>>,
    by_file: BTreeMap<String, Vec<usize>>,
    by_stem: BTreeMap<String, Vec<usize>>,
}

impl FolderIndex {
    /// Scans `root` recursively in deterministic sorted order.
    pub fn scan(root: &Path) -> Self {
        let mut idx = Self { root: root.to_path_buf(), ..Self::default() };
        let mut paths = Vec::new();
        walk_dir(root, root, &mut paths);
        paths.sort();
        for (rel_path, abs_path) in paths {
            let rel_lower = rel_path.to_ascii_lowercase();
            let file_name = rel_path.rsplit('/').next().unwrap_or(&rel_path);
            let file_lower = file_name.to_ascii_lowercase();
            let rel_stem_lower = strip_ext(&rel_lower).to_string();
            let stem_lower = strip_ext(&file_lower).to_string();
            let id = idx.entries.len();
            idx.by_rel_lower.entry(rel_lower).or_default().push(id);
            idx.by_rel_stem.entry(rel_stem_lower.clone()).or_default().push(id);
            idx.by_file.entry(file_lower.clone()).or_default().push(id);
            idx.by_stem.entry(stem_lower.clone()).or_default().push(id);
            idx.entries.push(IndexedFile {
                rel_path,
                abs_path,
                rel_stem_lower,
                file_lower,
                stem_lower,
            });
        }
        idx
    }

    /// Resolves `query` with or without extension in any subfolder, reporting clashes or near names.
    pub fn resolve(&self, query: &str) -> Result<&IndexedFile> {
        let clean = normalize_query(query);
        if clean.is_empty() {
            return Err(AssetError::new(
                format!("empty asset name '{query}'"),
                "pass a relative filename or stem such as 'robot' or 'textures/wall.png'",
            ));
        }
        let lower = clean.to_ascii_lowercase();
        let candidates = if let Some(v) = self.by_rel_lower.get(&lower) {
            Some(v)
        } else if let Some(v) = self.by_rel_stem.get(&lower) {
            Some(v)
        } else if let Some(v) = self.by_file.get(&lower) {
            Some(v)
        } else {
            self.by_stem.get(&lower)
        };
        if let Some(hits) = candidates {
            if hits.len() == 1 {
                return Ok(&self.entries[hits[0]]);
            }
            // Prefer primary assets over matching .mtl/.bin sidecars when looking up by stem.
            let non_sidecars: Vec<usize> = hits
                .iter()
                .copied()
                .filter(|&i| !is_sidecar(&self.entries[i].file_lower))
                .collect();
            if non_sidecars.len() == 1 {
                return Ok(&self.entries[non_sidecars[0]]);
            }
            let list: Vec<&str> = hits.iter().map(|&i| self.entries[i].rel_path.as_str()).collect();
            return Err(AssetError::new(
                format!("asset name '{query}' is ambiguous ({} matches): {}", hits.len(), list.join(", ")),
                "include the subfolder or file extension to pick one file",
            ));
        }
        // Whole recipes of shapes come here too. Nobody meant a file by those, and comparing them takes long.
        let near = if lower.len() > 200 { Vec::new() } else { self.suggest(&lower, 3) };
        let hint = if near.is_empty() {
            "check that the file exists under the asset folder".to_string()
        } else {
            format!("did you mean: {}?", near.join(", "))
        };
        Err(AssetError::new(format!("asset '{query}' not found"), hint))
    }

    /// Whether `resolve` finds a file, without looking for names like it.
    pub fn has(&self, query: &str) -> bool {
        let lower = normalize_query(query).to_ascii_lowercase();
        let hits = [self.by_rel_lower.get(&lower), self.by_rel_stem.get(&lower), self.by_file.get(&lower), self.by_stem.get(&lower)];
        !lower.is_empty() && hits.iter().any(|h| h.is_some()) && self.resolve(query).is_ok()
    }

    /// Lists up to `limit` nearest asset paths/stems using Levenshtein edit distance.
    pub fn suggest(&self, query_lower: &str, limit: usize) -> Vec<String> {
        let qstem = strip_ext(query_lower.rsplit('/').next().unwrap_or(query_lower));
        let mut scored: Vec<(usize, &str)> = Vec::with_capacity(self.entries.len());
        for e in &self.entries {
            let d1 = levenshtein(qstem, &e.stem_lower);
            let d2 = levenshtein(query_lower, &e.rel_stem_lower);
            let d = d1.min(d2);
            let max_ok = (qstem.len().max(3) / 2) + 2;
            if d <= max_ok {
                scored.push((d, e.rel_path.as_str()));
            }
        }
        scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
        scored.into_iter().take(limit).map(|(_, p)| p.to_string()).collect()
    }

    /// Returns all groups of assets sharing the same bare stem (useful for diagnostics/reports).
    pub fn clashes(&self) -> Vec<Vec<String>> {
        self.by_stem
            .values()
            .filter(|v| v.len() > 1)
            .map(|v| v.iter().map(|&i| self.entries[i].rel_path.clone()).collect())
            .collect()
    }
}

fn walk_dir(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            // Caches, version control and compiled code aren't assets.
            let name = entry.file_name();
            if name.as_encoded_bytes().first() == Some(&b'.') || name == "target" {
                continue;
            }
            walk_dir(root, &path, out);
        } else if ft.is_file() {
            if let Ok(rel) = path.strip_prefix(root) {
                let norm = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                if !norm.is_empty() {
                    out.push((norm, path));
                }
            }
        }
    }
}

fn normalize_query(q: &str) -> String {
    let replaced = q.replace('\\', "/");
    let parts: Vec<&str> = replaced
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    parts.join("/")
}

fn is_sidecar(file_lower: &str) -> bool {
    file_lower.ends_with(".mtl") || file_lower.ends_with(".bin")
}

fn strip_ext(s: &str) -> &str {
    let slash = s.rfind('/').map(|i| i + 1).unwrap_or(0);
    if let Some(dot) = s[slash..].rfind('.') {
        if dot > 0 {
            return &s[..slash + dot];
        }
    }
    s
}

pub(crate) fn levenshtein(a: &str, b: &str) -> usize {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.is_empty() {
        return bb.len();
    }
    if bb.is_empty() {
        return ab.len();
    }
    let mut prev: Vec<usize> = (0..=bb.len()).collect();
    let mut cur = vec![0usize; bb.len() + 1];
    for (i, &ca) in ab.iter().enumerate() {
        cur[0] = i + 1;
        for (j, &cb) in bb.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[bb.len()]
}
