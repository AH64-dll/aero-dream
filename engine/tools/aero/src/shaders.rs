//! Compiles `shaders/NAME.STAGE.glsl` to `.aero/spirv/NAME.STAGE.spv`, only those that changed.
use crate::plan::Plan;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::SystemTime;

pub fn build() -> Result<(), String> {
    let plan = Plan::read()?;
    let (from, to) = (plan.root.join("shaders"), plan.root.join(".aero/spirv"));
    fs::create_dir_all(&to).map_err(|e| e.to_string())?;
    let mut sources = Vec::new();
    let mut included = SystemTime::UNIX_EPOCH;
    for entry in fs::read_dir(&from).map_err(|e| format!("{}: {e}", from.display()))?.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let changed = entry.metadata().and_then(|m| m.modified()).map_err(|e| e.to_string())?;
        // A name with no stage is only for `#include`, so every shader depends on it.
        match name.strip_suffix(".glsl") {
            Some(stem) if stem.contains('.') => sources.push((stem.to_string(), changed)),
            Some(_) => included = included.max(changed),
            None => {}
        }
    }
    sources.sort();
    let (mut built, mut errors) = (0, Vec::new());
    for (stem, changed) in &sources {
        let out = to.join(format!("{stem}.spv"));
        let done = fs::metadata(&out).and_then(|m| m.modified()).is_ok_and(|t| t > *changed && t > included);
        if done {
            continue;
        }
        built += 1;
        if let Err(why) = one(&plan.root, &from.join(format!("{stem}.glsl")), stem, &out) {
            errors.push(why);
        }
    }
    println!("{} shaders, {built} compiled", sources.len());
    if errors.is_empty() { Ok(()) } else { Err(errors.join("\n")) }
}

fn one(root: &Path, source: &Path, stem: &str, out: &Path) -> Result<(), String> {
    let stage = stem.rsplit('.').next().unwrap_or("");
    let part = out.with_extension("part");
    let borrowed = root.join(".aero/borrowed/usr/bin/glslang");
    let tool = if borrowed.exists() { borrowed } else { "glslang".into() };
    let result = Command::new(tool)
        .args(["--target-env", "vulkan1.3", "--quiet", "-S", stage, "-g0", "-P#extension GL_GOOGLE_include_directive : require"])
        .arg(format!("-I{}", root.join("shaders").display()))
        .arg("-o")
        .arg(&part)
        .arg(source)
        .output()
        .map_err(|e| format!("glslang: {e}"))?;
    if !result.status.success() {
        return Err(String::from_utf8_lossy(&result.stdout).trim().to_string());
    }
    fs::rename(&part, out).map_err(|e| e.to_string())
}
