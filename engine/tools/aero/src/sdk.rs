//! A small copy of what the Rattle compiler needs, taken from the big bootstrapped tree.
use crate::plan::Plan;
use std::fs;
use std::path::{Path, PathBuf};

pub const LIBRARY: [&str; 7] = ["core", "os", "access", "global", "alloc", "heap", "std"];
const EXTENSIONS: [&str; 6] = ["rti", "rtc", "rtb", "rtg", "rto", "rts"];

pub struct Sdk {
    pub compiler: PathBuf,
    library: PathBuf,
    pub harness: PathBuf,
}

impl Sdk {
    pub fn find(root: &Path) -> Result<Sdk, String> {
        let at = match std::env::var_os("AERO_SDK") {
            Some(path) => PathBuf::from(path),
            None => root.join(".aero/sdk"),
        };
        if !at.join("rattle").exists() {
            return Err(format!("no Rattle SDK in {}. Run `cargo aero sdk` once.", at.display()));
        }
        Ok(Sdk { compiler: at.join("rattle"), library: at.join("library"), harness: at.join("harness") })
    }

    pub fn file(&self, name: &str, extension: &str) -> PathBuf {
        self.library.join(format!("{name}.{extension}"))
    }
}

pub fn copy() -> Result<(), String> {
    let root = Plan::read()?.root;
    let repo = root.parent().ok_or("the engine folder has no parent")?;
    let mut from = None;
    for entry in fs::read_dir(repo.join(".rattle/out")).map_err(|_| "run live/rattle.py first")?.flatten() {
        let built = entry.path().join("execroot/_main/bazel-out/k8-fastbuild/bin/external/rattle+");
        if built.join("rattle").exists() {
            from = Some(built);
        }
    }
    let from = from.ok_or("no built compiler under .rattle/out. Run live/rattle.py first.")?;
    let to = root.join(".aero/sdk");
    let failed = |e: std::io::Error| e.to_string();
    fs::create_dir_all(to.join("library")).map_err(failed)?;
    fs::create_dir_all(to.join("harness")).map_err(failed)?;
    let copy = |a: PathBuf, b: PathBuf| {
        let _ = fs::remove_file(&b);
        fs::copy(&a, &b).map(|_| ()).map_err(|e| format!("{}: {e}", a.display()))
    };
    copy(from.join("rattle"), to.join("rattle"))?;
    for name in LIBRARY {
        for extension in EXTENSIONS {
            let file = format!("{name}.{extension}");
            copy(from.join("library").join(name).join(&file), to.join("library").join(&file))?;
        }
    }
    let harness = repo.join("source/rattle/rattle/bazel/harness");
    for file in ["plain.rt", "protocol.rt"] {
        copy(harness.join(file), to.join("harness").join(file))?;
    }
    println!("{}", to.display());
    Ok(())
}
