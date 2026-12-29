//! One source selection for the editor's player, agents, and shipping.
//! Pinned overrides are materialized in immutable, content-addressed directories.
//! Editing a project never mutates a cached set or the engine's shaders.
use aero_codec::{parse_json, write_json, JsonValue as J, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

type Files = BTreeMap<String, String>;
pub struct Selection {
    pub root: PathBuf,
    pub digest: String,
    pub base: String,
    pub mode: &'static str,
    pub changed: Vec<String>,
    pub includes: BTreeMap<String, Vec<String>>,
}
fn read(root: &Path) -> Result<Files, String> {
    fn walk(dir: &Path, prefix: &str, files: &mut Files) -> Result<(), String> {
        let entries = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| e.to_string())?;
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            let name = format!("{prefix}{}", entry.file_name().to_str().ok_or("invalid shader name")?);
            if kind.is_dir() {
                walk(&entry.path(), &format!("{name}/"), files)?
            } else if name.ends_with(".glsl") && !name.contains("check_") {
                if !kind.is_file() {
                    return Err(format!("expected a regular file for shader {name}"));
                }
                files.insert(
                    name,
                    // Git may check out the same sources with CRLF or LF.
                    fs::read_to_string(entry.path()).map_err(|e| format!("{}: {e}", entry.path().display()))?.replace("\r\n","\n"),
                );
            }
        }
        Ok(())
    }
    let mut files = BTreeMap::new();
    walk(root, "", &mut files)?;
    Ok(files)
}
fn digest(files: &Files) -> String {
    let mut hash = Sha256::new();
    for (name, src) in files {
        for data in [name.as_bytes(), src.as_bytes()] {
            hash.update(&(data.len() as u64).to_le_bytes());
            hash.update(data);
        }
    }
    hash.finish().iter().map(|b| format!("{b:02x}")).collect()
}
pub fn hash(root: &Path) -> Result<String, String> {
    Ok(digest(&read(root)?))
}

fn edges(files: &Files) -> Result<BTreeMap<String, Vec<String>>, String> {
    let mut graph = BTreeMap::new();
    for (name, src) in files {
        let mut refs = Vec::new();
        for line in src.lines() {
            let Some(inc) = line.trim_start().strip_prefix("#include") else {
                continue;
            };
            let target = inc
                .trim_start()
                .strip_prefix('"')
                .and_then(|v| v.split_once('"'))
                .map(|v| v.0)
                .ok_or_else(|| format!("{name}: expected a quoted include in {line}"))?;
            if target != "aero.glsl" {
                refs.push(target.to_string());
            }
        }
        graph.insert(name.clone(), refs);
    }
    fn visit(
        name: &str,
        g: &BTreeMap<String, Vec<String>>,
        done: &mut BTreeSet<String>,
        stack: &mut Vec<String>,
    ) -> Result<(), String> {
        if done.contains(name) {
            return Ok(());
        }
        if stack.len() >= 128 || stack.iter().any(|n| n == name) {
            return Err(format!("circular or too deep shader include: {} -> {name}", stack.join(" -> ")));
        }
        let next = g
            .get(name)
            .ok_or_else(|| format!("missing shader include: {} -> {name}", stack.join(" -> ")))?;
        stack.push(name.to_owned());
        for n in next {
            visit(n, g, done, stack)?;
        }
        stack.pop();
        done.insert(name.to_owned());
        Ok(())
    }
    let mut done = BTreeSet::new();
    // Start at stages so diagnostics point back to the shader using the missing header.
    for name in files.keys().filter(|n| n.matches('.').count() > 1).chain(files.keys()) {
        visit(name, &graph, &mut done, &mut Vec::new())?;
    }
    Ok(graph)
}

fn materialize(game: &Path, files: &Files, key: &str) -> Result<PathBuf, String> {
    let sets = game.join(".aero/shader-sets");
    let dest = sets.join(key);
    if dest.is_dir() {
        if hash(&dest)? != key {
            return Err(format!(
                "cached shader set changed on disk: {}. Move it aside and retry",
                dest.display()
            ));
        }
        return Ok(dest);
    }
    fs::create_dir_all(&sets).map_err(|e| e.to_string())?;
    let temp = sets.join(format!(
        "{key}.{}.{}.part",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    fs::create_dir(&temp).map_err(|e| e.to_string())?;
    let result = (|| -> std::io::Result<()> {
        for (name, src) in files {
            let path = temp.join(name);
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            fs::write(path, src)?;
        }
        fs::rename(&temp, &dest)
    })();
    if let Err(e) = result {
        let _ = fs::remove_dir_all(&temp);
        if !dest.is_dir() || hash(&dest)? != key {
            return Err(format!("{}: {e}", dest.display()));
        }
    }
    Ok(dest)
}

pub fn init(game: &Path, engine: &Path) -> Result<(), String> {
    if !game.join("start.aero").is_file() {
        return Err("expected a game with start.aero".into());
    }
    if game.join("shaders").exists() {
        return Err("this project already has a full shaders directory. Keep it or migrate its changed files first".into());
    }
    let dir = game.join("shader-overrides");
    let pin = J::Object(vec![
        ("version".into(), J::Number(1.)),
        ("base_sha256".into(), J::String(hash(engine)?)),
    ]);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    use std::io::Write;
    fs::File::create_new(dir.join("base.json"))
        .and_then(|mut f| f.write_all(write_json(&pin, true).as_bytes()))
        .map_err(|e| format!("creating shader-overrides/base.json: {e}"))
}
pub fn resolve(game: &Path, engine: &Path) -> Result<Selection, String> {
    let full = game.join("shaders");
    let over = game.join("shader-overrides");
    if full.is_dir() && over.is_dir() {
        return Err("choose either shaders or shader-overrides in this project".into());
    }
    let defaults = read(engine)?;
    let base = digest(&defaults);
    let (mode, mut root, all, changed) = if full.is_dir() {
        let all = read(&full)?;
        let changed = all
            .iter()
            .filter(|(k, v)| defaults.get(*k) != Some(*v))
            .map(|(k, _)| k.clone())
            .collect();
        ("full", full, all, changed)
    } else if over.is_dir() {
        let pinned = fs::read_to_string(over.join("base.json"))
            .map_err(|e| format!("shader-overrides/base.json: {e}. Initialize with aero shader-info GAME --init"))?;
        let data = parse_json(pinned.trim_start_matches('\u{feff}'), 8).map_err(|e| e.to_string())?;
        if data.get("version").and_then(J::as_usize) != Some(1) {
            return Err("unsupported shader-overrides/base.json version, expected 1".into());
        }
        let pin = data
            .get("base_sha256")
            .and_then(J::as_str)
            .ok_or("missing base_sha256 in shader-overrides/base.json")?;
        if pin != base {
            return Err(format!(
                "shader base changed from {pin} to {base}. Review the engine changes before updating shader-overrides/base.json"
            ));
        }
        let overrides = read(&over)?;
        let names = overrides.keys().cloned().collect();
        let mut all = defaults.clone();
        all.extend(overrides);
        ("overrides", over, all, names)
    } else {
        ("engine", engine.to_owned(), defaults.clone(), Vec::new())
    };
    let includes = edges(&all)?;
    if !all.contains_key("render/frame.glsl") {
        return Err(format!(
            "{} missing render/frame.glsl. For a few files use shader-overrides",
            root.display()
        ));
    }
    if let Some(missing) = defaults
        .keys()
        .find(|name| name.matches('.').count() > 1 && !all.contains_key(*name))
    {
        return Err(format!(
            "{} missing stage {missing}. For a few files use shader-overrides",
            root.display()
        ));
    }
    let digest = digest(&all);
    if mode == "overrides" {
        root = materialize(game, &all, &digest)?;
    }
    Ok(Selection {
        root,
        mode,
        digest,
        base,
        changed,
        includes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_override_preserves_includes_and_detects_drift() {
        let game = std::env::temp_dir().join(format!("aero-overlay-test-{}", std::process::id()));
        fs::create_dir(&game).unwrap();
        let base = game.join("base");
        fs::create_dir_all(base.join("render")).unwrap();
        fs::write(base.join("render/frame.glsl"), "// original").unwrap();
        fs::write(base.join("test.comp.glsl"), "#include \"render/frame.glsl\"").unwrap();
        fs::write(game.join("start.aero"), "").unwrap();
        let before = hash(&base).unwrap();
        fs::write(base.join("render/frame.glsl"), "// original\r\n").unwrap();
        let with_newline = hash(&base).unwrap();
        assert_ne!(before,with_newline);
        fs::write(base.join("render/frame.glsl"), "// original\n").unwrap();
        assert_eq!(hash(&base).unwrap(),with_newline);
        init(&game, &base).unwrap();
        let dir = game.join("shader-overrides/render");
        fs::create_dir(&dir).unwrap();
        let header = dir.join("frame.glsl");
        fs::write(&header, "// changed").unwrap();
        let s = resolve(&game, &base).unwrap();
        assert_ne!(s.base, s.digest);
        assert_eq!(s.changed, ["render/frame.glsl"]);
        assert!(s.root.join("test.comp.glsl").is_file());
        assert_eq!(resolve(&game, &base).unwrap().root, s.root);
        fs::write(&header, "#include \"more.glsl\"").unwrap();
        assert!(resolve(&game, &base)
            .err()
            .unwrap()
            .contains("test.comp.glsl -> render/frame.glsl -> more.glsl"));
        fs::write(base.join("render/frame.glsl"), "// v2").unwrap();
        assert!(resolve(&game, &base).err().unwrap().contains("base changed"));
        fs::remove_dir_all(game).unwrap();
    }
}
