//! Keeps compiled shaders on disk, for all games on this machine. What was kept counts only as long as the source, all
//! that it includes and this compiler are exactly the same.
use crate::{compile, validate, IncludeFn, Options, Stage};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// This compiler itself, so that an old result of it is never taken for a new one.
const COMPILER: [&str; 34] = [
    include_str!("ast.rs"), include_str!("const_eval.rs"), include_str!("diag.rs"), include_str!("emit_builtin.rs"),
    include_str!("emit_builtins_var.rs"), include_str!("emit_decl.rs"), include_str!("emit_expr.rs"), include_str!("emit_ext.rs"),
    include_str!("emit_ops.rs"), include_str!("emit.rs"), include_str!("emit_stmt.rs"), include_str!("emit_tex.rs"),
    include_str!("encode.rs"), include_str!("interp.rs"), include_str!("interp_math.rs"), include_str!("ir.rs"),
    include_str!("kept.rs"), include_str!("lexer.rs"), include_str!("lib.rs"), include_str!("opt_cse.rs"), include_str!("opt_fold.rs"),
    include_str!("opt_hoist.rs"), include_str!("opt_inline.rs"), include_str!("opt_mem2reg.rs"), include_str!("opt.rs"),
    include_str!("opt_sroa.rs"), include_str!("opt_unroll.rs"), include_str!("parser_expr.rs"), include_str!("parser_qual.rs"),
    include_str!("parser.rs"), include_str!("parser_stmt.rs"), include_str!("pp_expr.rs"), include_str!("pp.rs"),
    concat!(include_str!("reflect.rs"), include_str!("spirv.rs"), include_str!("spirv_ext.rs"), include_str!("types.rs"), include_str!("validate.rs")),
];

fn hash(from: u64, bytes: &[u8]) -> u64 {
    let mix = |h: u64, v: u64| (h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
    let (whole, rest) = bytes.as_chunks::<8>();
    let h = whole.iter().fold(from ^ bytes.len() as u64, |h, v| mix(h, u64::from_le_bytes(*v)));
    let h = rest.iter().fold(h, |h, v| mix(h, u64::from(*v)));
    (h ^ (h >> 32)).wrapping_mul(0xd6e8_feb8_6659_fd93)
}

fn compiler() -> u64 {
    static NUMBER: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *NUMBER.get_or_init(|| COMPILER.iter().fold(1, |h, text| hash(h, text.as_bytes())))
}

/// Where they are for everybody who uses this machine as this person.
fn folder() -> Option<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(windows) { set("LOCALAPPDATA")? } else { set("XDG_CACHE_HOME").or_else(|| Some(set("HOME")?.join(".cache")))? };
    Some(base.join("aero").join("shaders"))
}

/// What came along with a finished game or an installed engine, so that the first start is as fast as all others:
/// compiled shaders, and pictures that take long to make.
pub fn brought() -> Option<&'static Path> {
    static FOLDER: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let find = || {
        let own = std::env::current_exe().ok()?;
        own.ancestors().skip(1).take(4).map(|f| f.join("shaders").join(READY)).find(|f| f.is_dir())
    };
    FOLDER.get_or_init(find).as_deref()
}

/// The folder for them in the folder `shaders`.
pub const READY: &str = "ready";

/// Like `compile`, for those who only need the code. It is checked before it is kept.
pub fn compile_kept(source: &str, name: &str, stage: Stage, options: &Options<'_>, include: IncludeFn<'_>) -> Result<Vec<u32>, String> {
    kept_in([folder().as_deref(), brought()], source, name, stage, options, include)
}

/// The first folder is written to, the second only read.
fn kept_in([folder, brought]: [Option<&Path>; 2], source: &str, name: &str, stage: Stage, options: &Options<'_>, include: IncludeFn<'_>) -> Result<Vec<u32>, String> {
    let how = hash(2, format!("{stage:?} {options:?}").as_bytes());
    let plain: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' { c } else { '-' }).collect();
    let named = |f: &Path| f.join(format!("{plain}-{how:016x}.spirv"));
    let file = folder.map(named);
    let first = hash(hash(compiler(), &how.to_le_bytes()), source.as_bytes());
    for file in file.iter().cloned().chain(brought.map(named)) {
        if let Some(code) = std::fs::read(file).ok().and_then(|bytes| read(&bytes, first, include)) {
            return Ok(code);
        }
    }
    let used: RefCell<Vec<(String, u64)>> = RefCell::default();
    let noting = |file: &str, from: &str, is_system: bool| {
        let text = include(file, from, is_system)?;
        used.borrow_mut().push((file.to_string(), hash(3, text.as_bytes())));
        Ok(text)
    };
    let code = compile(source, name, stage, options, Some(&noting)).map_err(|e| e.to_string())?.spirv;
    validate(&code).map_err(|e| e.join("\n"))?;
    if let (Some(folder), Some(file)) = (folder, &file) {
        // If this can't be written, only time is lost.
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let part = file.with_extension(format!("{}-{}.part", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::create_dir_all(folder);
        let _ = std::fs::write(&part, write(first, &used.into_inner(), &code)).and_then(|()| std::fs::rename(&part, file));
    }
    Ok(code)
}

/// A number for the compiler and the source, the names and numbers of what was included, the code, and a number for all.
fn write(first: u64, used: &[(String, u64)], code: &[u32]) -> Vec<u8> {
    let mut out = first.to_le_bytes().to_vec();
    out.extend((used.len() as u32).to_le_bytes());
    for (name, number) in used {
        out.extend((name.len() as u32).to_le_bytes());
        out.extend(name.as_bytes());
        out.extend(number.to_le_bytes());
    }
    code.iter().for_each(|w| out.extend(w.to_le_bytes()));
    out.extend(hash(4, &out).to_le_bytes());
    out
}

fn read(bytes: &[u8], first: u64, include: IncludeFn<'_>) -> Option<Vec<u32>> {
    let (all, last) = bytes.split_last_chunk::<8>()?;
    let (start, mut rest) = all.split_first_chunk::<8>()?;
    if u64::from_le_bytes(*start) != first || u64::from_le_bytes(*last) != hash(4, all) {
        return None;
    }
    let mut take = |count: usize| {
        let (some, others) = rest.split_at_checked(count)?;
        rest = others;
        Some(some)
    };
    let count = u32::from_le_bytes(take(4)?.try_into().ok()?);
    for _ in 0..count {
        let long = u32::from_le_bytes(take(4)?.try_into().ok()?);
        let name = std::str::from_utf8(take(long as usize)?).ok()?;
        let number = u64::from_le_bytes(take(8)?.try_into().ok()?);
        if hash(3, include(name, "", false).ok()?.as_bytes()) != number {
            return None;
        }
    }
    let (words, _) = rest.as_chunks::<4>();
    (!words.is_empty()).then(|| words.iter().map(|w| u32::from_le_bytes(*w)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_compiler_counts() {
        for file in std::fs::read_dir("src").into_iter().flatten().flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(file.path()).unwrap_or_default();
            assert!(!name.ends_with(".rs") || name.starts_with("tests") || COMPILER.iter().any(|c| c.contains(&text)), "{name} is missing in COMPILER");
        }
    }

    #[test]
    fn what_was_kept_counts_only_while_nothing_changed() {
        let folder = std::env::temp_dir().join(format!("aero-kept-shaders-{}", std::process::id()));
        let source = "#version 460\n#extension GL_GOOGLE_include_directive : require\nlayout(local_size_x = 1) in;\nlayout(set = 0, binding = 0) buffer B { float b[]; };\n#include \"a.glsl\"\nvoid main() { b[0] = A; }\n";
        let make = |source: &str, a: &'static str| kept_in([Some(&folder), None], source, "x/y.comp", Stage::Compute, &Options::default(), &move |_, _, _| Ok(a.to_string())).unwrap();
        let one = make(source, "const float A = 1.5;\n");
        let path = std::fs::read_dir(&folder).unwrap().next().unwrap().unwrap().path();
        let written = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert!(make(source, "const float A = 1.5;\n") == one);
        assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), written, "it was made again");
        let two = make(source, "const float A = 2.5;\n");
        assert!(two != one, "a change of an included file was missed");
        assert!(make(&source.replace("b[0]", "b[1]"), "const float A = 2.5;\n") != two, "a change of the source was missed");
        let mut bytes = std::fs::read(&path).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 1;
        std::fs::write(&path, bytes).unwrap();
        assert!(make(source, "const float A = 1.5;\n") == one, "damage was missed");
        let _ = std::fs::remove_dir_all(folder);
    }
}
