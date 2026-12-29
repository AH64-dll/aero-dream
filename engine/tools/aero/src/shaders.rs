//! Build the same SPIR-V as the live renderer, preserving subdirectories and checking cache hits.
use crate::plan::Plan;
use aero_shader::Stage;
use std::collections::BTreeMap;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::process::Command;

fn discover(root: &Path, folder: &Path, files: &mut BTreeMap<String, String>) -> Result<(), String> {
    for entry in fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        let path = entry.path();
        if kind.is_dir() {
            discover(root, &path, files)?;
        }
        if path.is_file() && path.extension().is_some_and(|ext| ext == "glsl") {
            // Includes and stamps name shaders with slashes on every system.
            let name = crate::code::slashes(path.strip_prefix(root).map_err(|e| e.to_string())?);
            let source = fs::read_to_string(&path).map_err(|e| format!("{name}: {e}"))?;
            files.insert(name, source);
        }
    }
    Ok(())
}

fn stage(name: &str) -> Result<Option<Stage>, String> {
    let stem = name.strip_suffix(".glsl").ok_or("missing .glsl")?;
    Ok(match Path::new(stem).extension().and_then(|s| s.to_str()) {
        None => None,
        Some("comp") => Some(Stage::Compute),
        Some("mesh") => Some(Stage::Mesh),
        Some("frag") => Some(Stage::Fragment),
        Some("vert") => Some(Stage::Vertex),
        Some("task") => Some(Stage::Task),
        _ => return Err(format!("unknown shader stage: {name}")),
    })
}

fn key(value: impl Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

pub fn build(validate: bool) -> Result<(), String> {
    let plan = Plan::read()?;
    let root = plan.root.join("shaders");
    let mut files = BTreeMap::new();
    discover(&root, &root, &mut files)?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let compiler = fs::metadata(exe)
        .and_then(|m| m.modified())
        .map_err(|e| e.to_string())?;
    let headers = key(files
        .iter()
        .filter(|(name, _)| matches!(stage(name), Ok(None)))
        .collect::<Vec<_>>());
    let include = |file: &str, _: &str, _: bool| {
        files
            .get(file)
            .cloned()
            .ok_or_else(|| format!("missing include {file}"))
    };
    let mut count = 0;
    let mut built = 0;
    for (name, source) in &files {
        let Some(stage) = stage(name)? else { continue };
        count += 1;
        let stem = name.strip_suffix(".glsl").unwrap();
        let out = plan.out.join("spirv").join(format!("{stem}.spv"));
        let stamp = out.with_extension("stamp");
        let id = key((compiler, name, source, headers));
        let cached = fs::read(&out)
            .ok()
            .is_some_and(|data| fs::read_to_string(&stamp).is_ok_and(|s| s == format!("{id} {}", key(data))));
        if !cached {
            fs::create_dir_all(out.parent().unwrap()).map_err(|e| e.to_string())?;
            let part = out.with_extension(format!("{}.part", std::process::id()));
            let mut bytes = Vec::new();
            // For GPUs that trace rays, which is what most run, then for the light level, and then for the others.
            for defines in [&[("RAYS", "1")][..], &[("LEAN", "1"), ("SIMPLE", "1")][..], &[][..]] {
                let options = aero_shader::Options { defines, ..Default::default() };
                let compiled = aero_shader::compile(source, stem, stage, &options, Some(&include))
                    .map_err(|e| format!("{name} {defines:?}: {e}"))?;
                aero_shader::validate(&compiled.spirv).map_err(|e| format!("{name} {defines:?}: {}", e.join("\n")))?;
                bytes = compiled.spirv.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
                fs::write(&part, &bytes).map_err(|e| e.to_string())?;
                if validate {
                    if let Err(e) = check(&plan.root, &part) {
                        let _ = fs::remove_file(&part);
                        return Err(format!("{name} {defines:?}: {e}"));
                    }
                }
            }
            fs::rename(part, &out).map_err(|e| e.to_string())?;
            fs::write(stamp, format!("{id} {}", key(bytes))).map_err(|e| e.to_string())?;
            built += 1;
        } else if validate {
            check(&plan.root, &out)?;
        }
    }
    if count == 0 {
        return Err("no shader stages found".into());
    }
    println!(
        "{count} shaders, {built} compiled, {} externally validated",
        if validate { count } else { 0 }
    );
    Ok(())
}

fn check(root: &Path, path: &Path) -> Result<(), String> {
    let local = root.join(".aero/borrowed/usr/bin/spirv-val");
    let tool = if local.exists() { local } else { "spirv-val".into() };
    let result = Command::new(tool)
        .args(["--target-env", "vulkan1.4", "--scalar-block-layout"])
        .arg(path)
        .output()
        .map_err(|e| format!("spirv-val: {e}"))?;
    if !result.status.success() {
        return Err(format!(
            "{}: {}{}",
            path.display(),
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        ));
    }
    Ok(())
}

#[test]
fn render_stages_and_headers() {
    let root = Path::new("../../shaders");
    let mut files = BTreeMap::new();
    discover(root, root, &mut files).unwrap();
    assert!(files.contains_key("render/meter.comp.glsl"));
    assert_eq!(stage("render/frame.glsl").unwrap(), None);
    assert_eq!(stage("render/cluster.mesh.glsl").unwrap(), Some(Stage::Mesh));
    assert!(files.keys().filter(|n| stage(n).unwrap().is_some()).count() >= 19);
}
