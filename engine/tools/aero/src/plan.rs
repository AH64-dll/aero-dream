//! Reads the workspace: which crates exist, what they depend on and which C libraries they call.
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

pub struct Crate {
    pub name: String,
    pub dir: PathBuf,
    pub deps: Vec<String>,
    pub test_deps: Vec<String>,
    /// C libraries, from `[package.metadata.aero] link = ["vulkan"]`.
    pub link: Vec<String>,
    /// Tools for the developer's machine say `rattle = false` there.
    pub rattle: bool,
}

pub struct Plan {
    pub root: PathBuf,
    /// Where builds go: `$AERO_OUT`, so that people who work at the same time don't collide, or `.aero`.
    pub out: PathBuf,
    pub crates: BTreeMap<String, Crate>,
}

impl Crate {
    /// `aero-math` is `aero_math` in code.
    pub fn ident(&self) -> String {
        self.name.replace('-', "_")
    }

    pub fn root_file(&self) -> PathBuf {
        let lib = self.dir.join("src/lib.rs");
        if lib.exists() { lib } else { self.dir.join("src/main.rs") }
    }

    pub fn is_binary(&self) -> bool {
        !self.dir.join("src/lib.rs").exists()
    }
}

impl Plan {
    pub fn read() -> Result<Plan, String> {
        let mut root = std::env::current_dir().map_err(|e| e.to_string())?;
        while !root.join("tools/aero").exists() {
            if !root.pop() {
                return Err("run this inside the engine folder".into());
            }
        }
        let mut crates = BTreeMap::new();
        for group in ["crates", "apps"] {
            let Ok(entries) = fs::read_dir(root.join(group)) else { continue };
            for entry in entries.flatten() {
                if let Ok(text) = fs::read_to_string(entry.path().join("Cargo.toml")) {
                    let one = parse(&text, entry.path())?;
                    crates.insert(one.name.clone(), one);
                }
            }
        }
        let out = std::env::var_os("AERO_OUT").map(PathBuf::from).unwrap_or_else(|| root.join(".aero"));
        Ok(Plan { root, out, crates })
    }

    pub fn get(&self, name: &str) -> Result<&Crate, String> {
        self.crates.get(name).ok_or_else(|| {
            let all: Vec<&str> = self.crates.keys().map(String::as_str).collect();
            format!("no crate '{name}'. There are: {}", all.join(" "))
        })
    }

    /// Every crate that these need, each after its own dependencies. The crates themselves come last.
    pub fn order(&self, names: &[String]) -> Result<Vec<&Crate>, String> {
        let mut out = Vec::new();
        for name in names {
            self.visit(name, &mut out, &mut Vec::new())?;
        }
        Ok(out)
    }

    fn visit<'a>(&'a self, name: &str, out: &mut Vec<&'a Crate>, path: &mut Vec<String>) -> Result<(), String> {
        if out.iter().any(|c| c.name == name) {
            return Ok(());
        }
        if path.iter().any(|p| p == name) {
            return Err(format!("crates depend on each other: {} {name}", path.join(" ")));
        }
        path.push(name.to_string());
        let one = self.get(name)?;
        for dep in &one.deps {
            self.visit(dep, out, path)?;
        }
        path.pop();
        out.push(one);
        Ok(())
    }
}

/// Reads the little of TOML that our manifests use.
fn parse(text: &str, dir: PathBuf) -> Result<Crate, String> {
    let mut one =
        Crate { name: String::new(), dir, deps: Vec::new(), test_deps: Vec::new(), link: Vec::new(), rattle: true };
    let mut section = "";
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[') {
            section = name.trim_end_matches(']');
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let (key, value) = (key.trim(), value.trim());
        match (section, key) {
            ("package", "name") => one.name = value.trim_matches('"').to_string(),
            ("package.metadata.aero", "rattle") => one.rattle = value != "false",
            ("package.metadata.aero", "link") => {
                one.link = value.split('"').skip(1).step_by(2).map(str::to_string).collect();
            }
            ("dependencies", _) if value.contains("path") => one.deps.push(key.to_string()),
            ("dependencies", _) if one.rattle => {
                return Err(format!("{}: '{key}' is not a crate of ours, so Rattle can't use it", one.name));
            }
            ("dev-dependencies", _) if value.contains("path") => one.test_deps.push(key.to_string()),
            _ => {}
        }
    }
    if one.name.is_empty() { Err(format!("{} has no name", one.dir.display())) } else { Ok(one) }
}
