//! Runs the Rattle compiler's steps, redoing only those whose inputs changed.
use crate::plan::{Crate, Plan};
use crate::sdk::{Sdk, LIBRARY};
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

struct Build<'a> {
    plan: &'a Plan,
    sdk: Sdk,
    release: bool,
    /// The crate that becomes a script module, and so exports its functions to C.
    exports: Option<String>,
}

/// One crate's compiled files, and a hash of all that went into them.
#[derive(Clone)]
struct Unit {
    ident: String,
    base: PathBuf,
    hash: u64,
    edition: bool,
}

impl Unit {
    fn file(&self, extension: &str) -> PathBuf {
        self.base.with_extension(extension)
    }
}

pub fn test(plan: &Plan, names: &[&str]) -> Result<(), String> {
    let build = Build { plan, sdk: Sdk::find(&plan.root)?, release: false, exports: None };
    let all: Vec<&str> = if names.is_empty() {
        plan.crates.values().filter(|c| c.rattle).map(|c| c.name.as_str()).collect()
    } else {
        names.to_vec()
    };
    let mut failures = 0;
    for name in all {
        // One crate that can't be built must not hide what the others do.
        failures += build.test(plan.get(name)?).unwrap_or_else(|why| {
            println!("rattle  {name:<12} NOT BUILT\n{why}");
            1
        });
    }
    if failures == 0 { Ok(()) } else { Err(format!("{failures} FAILED with Rattle")) }
}

pub fn binary(plan: &Plan, name: &str, release: bool) -> Result<PathBuf, String> {
    let build = Build { plan, sdk: Sdk::find(&plan.root)?, release, exports: None };
    let units = build.units(&[name.to_string()])?;
    build.executable(&units, &build.libraries(&[name.to_string()])?, name)
}

pub fn module(plan: &Plan, name: &str) -> Result<PathBuf, String> {
    let build = Build { plan, sdk: Sdk::find(&plan.root)?, release: true, exports: Some(name.replace('-', "_")) };
    let units = build.units(&[name.to_string()])?;
    build.shared_object(&units, &build.libraries(&[name.to_string()])?, name)
}

impl Build<'_> {
    fn folder(&self) -> PathBuf {
        self.plan.out.join(if self.release { "release" } else { "dev" })
    }

    fn libraries(&self, names: &[String]) -> Result<Vec<String>, String> {
        let mut all: Vec<String> =
            self.plan.order(names)?.iter().flat_map(|c| c.link.clone()).collect();
        all.sort();
        all.dedup();
        Ok(all)
    }

    fn units(&self, names: &[String]) -> Result<Vec<Unit>, String> {
        let mut done: Vec<Unit> = Vec::new();
        for one in self.plan.order(names)? {
            let unit = self.compile(one, &done, false)?;
            done.push(unit);
        }
        Ok(done)
    }

    /// Checks one crate and writes its interface, layouts and bodies.
    fn compile(&self, one: &Crate, below: &[Unit], tests: bool) -> Result<Unit, String> {
        let mut hasher = DefaultHasher::new();
        (tests, self.release).hash(&mut hasher);
        fs::metadata(&self.sdk.compiler).and_then(|m| m.modified()).map_err(|e| e.to_string())?.hash(&mut hasher);
        hash_sources(&one.dir.join("src"), &mut hasher)?;
        for unit in below {
            unit.hash.hash(&mut hasher);
        }
        let exports = self.exports.as_deref() == Some(&one.ident());
        exports.hash(&mut hasher);
        let end = if tests { ".tests" } else if exports { ".module" } else { "" };
        let name = format!("{}{end}", one.name);
        let base = self.folder().join(name.replace('.', "-")).join(one.ident());
        let unit = Unit { ident: one.ident(), base, hash: hasher.finish(), edition: true };
        self.source(&unit, &one.root_file(), below, tests)?;
        Ok(unit)
    }

    fn source(&self, unit: &Unit, root: &Path, below: &[Unit], tests: bool) -> Result<(), String> {
        let stamp = unit.file("stamp");
        if fs::read_to_string(&stamp).is_ok_and(|s| s == unit.hash.to_string()) {
            return Ok(());
        }
        fs::create_dir_all(unit.base.parent().unwrap_or(root)).map_err(|e| e.to_string())?;
        let interface = self.step("interface", &unit.ident, below, unit.edition, tests, |c| {
            c.arg("--output").arg(unit.file("rti")).arg("--codegen-output").arg(unit.file("rtc")).arg(root);
        });
        interface?;
        self.step("bodies", &unit.ident, below, unit.edition, tests, |c| {
            c.arg("--output").arg(unit.file("rtb")).arg("--export-output").arg(unit.file("rtg")).arg(root);
        })?;
        for stale in ["rto", "rts"] {
            let _ = fs::remove_file(unit.file(stale));
        }
        fs::write(stamp, unit.hash.to_string()).map_err(|e| e.to_string())
    }

    /// A step that reads source, given the interfaces below it.
    fn step(
        &self,
        name: &str,
        ident: &str,
        below: &[Unit],
        edition: bool,
        tests: bool,
        more: impl FnOnce(&mut Command),
    ) -> Result<(), String> {
        let mut command = Command::new(&self.sdk.compiler);
        command.arg(name).args(["--crate-name", ident]);
        for library in ["core", "std"] {
            command.arg("--interface").arg(self.sdk.file(library, "rti"));
            command.arg("--codegen-interface").arg(self.sdk.file(library, "rtc"));
        }
        for unit in below {
            command.arg("--interface").arg(unit.file("rti"));
            command.arg("--codegen-interface").arg(unit.file("rtc"));
        }
        if edition {
            command.args(["--edition", &format!("{ident}/2021"), "--feature", &format!("{ident}/rattle")]);
            if self.exports.as_deref() == Some(ident) {
                command.args(["--feature", &format!("{ident}/module")]);
            }
            if self.release {
                command.args(["--no-debug-assertions", ident]);
            }
        }
        if tests {
            command.arg("--tests");
        }
        more(&mut command);
        run(command)
    }

    /// Machine code for each crate, or for all of them at once in a release.
    fn objects(&self, units: &[Unit]) -> Result<Vec<PathBuf>, String> {
        let last = units.last().ok_or("nothing to build")?;
        if self.release {
            let out = last.file("rts");
            if !out.exists() {
                let mut command = self.object(last, &out);
                command.args(LIBRARY.map(|l| self.sdk.file(l, "rtb")));
                command.args(units[..units.len() - 1].iter().map(|u| u.file("rtb")));
                command.args(["-O3", "--whole-program", "--threads", "6"]);
                run(command)?;
            }
            return Ok(vec![out]);
        }
        let mut all: Vec<PathBuf> = LIBRARY.iter().map(|l| self.sdk.file(l, "rto")).collect();
        for (i, unit) in units.iter().enumerate() {
            let out = unit.file("rto");
            if !out.exists() {
                let mut command = self.object(unit, &out);
                command.args(LIBRARY.map(|l| self.sdk.file(l, "rtg")));
                command.args(units[..i].iter().map(|u| u.file("rtg")));
                command.args(["--threads", "4"]);
                run(command)?;
            }
            all.push(out);
        }
        Ok(all)
    }

    fn object(&self, unit: &Unit, out: &Path) -> Command {
        let mut command = Command::new(&self.sdk.compiler);
        command.args(["object", "--crate-name", &unit.ident, "--output"]).arg(out).arg(unit.file("rtb"));
        command
    }

    fn executable(&self, units: &[Unit], libraries: &[String], name: &str) -> Result<PathBuf, String> {
        let objects = self.objects(units)?;
        let last = units.last().ok_or("nothing to build")?;
        let folder = self.plan.out.join("bin");
        fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let out = folder.join(if self.release { name.to_string() } else { format!("{name}-dev") });
        let image = self.image(last, &objects, libraries, false)?;
        self.join(last, &objects, &image, &out)?;
        Ok(out)
    }

    fn shared_object(&self, units: &[Unit], libraries: &[String], name: &str) -> Result<PathBuf, String> {
        let objects = self.objects(units)?;
        let last = units.last().ok_or("nothing to build")?;
        let folder = self.plan.out.join("bin");
        fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        // The live host never loads one path twice, so each build has its own name.
        let out = folder.join(format!("{name}-{:016x}.so", last.hash));
        let image = self.image(last, &objects, libraries, true)?;
        self.join(last, &objects, &image, &out)?;
        Ok(out)
    }

    /// What the system's linker makes of the C libraries, for Rattle's code to be added to.
    fn image(&self, last: &Unit, objects: &[PathBuf], libraries: &[String], shared: bool) -> Result<PathBuf, String> {
        let imports = last.file("imports.o");
        let mut command = Command::new(&self.sdk.compiler);
        command.args(["imports", "--crate-name", &last.ident, "--output"]).arg(&imports).args(objects);
        run(command)?;
        let image = last.file("image");
        let mut command = Command::new("cc");
        command.arg("-o").arg(&image).arg(&imports);
        command.args(if shared { &["-shared", "-Wl,-z,nodelete"][..] } else { &["-no-pie", "-rdynamic"][..] });
        command.args(libraries.iter().map(|l| format!("-l{l}")));
        command.args(["-lpthread", "-lm", "-ldl"]);
        run(command)?;
        Ok(image)
    }

    fn join(&self, last: &Unit, objects: &[PathBuf], image: &Path, out: &Path) -> Result<(), String> {
        let part = out.with_extension("part");
        let mut command = Command::new(&self.sdk.compiler);
        command.args(["link", "--unproved", "--crate-name", &last.ident, "--foreign-stack", "1048576", "--output"]);
        command.arg(&part).arg("--image").arg(image).args(objects);
        run(command)?;
        fs::rename(&part, out).map_err(|e| e.to_string())
    }

    /// Compiles a crate's `#[test]` functions with Rattle and runs each in its own process.
    fn test(&self, one: &Crate) -> Result<usize, String> {
        let started = Instant::now();
        let mut needs = one.deps.clone();
        needs.extend(one.test_deps.iter().cloned());
        let mut units = self.units(&needs)?;
        if one.is_binary() {
            units.push(self.compile(one, &units, false)?);
            self.objects(&units)?;
            println!("rattle  {:<12} compiles ({:.1} s)", one.name, started.elapsed().as_secs_f32());
            return Ok(0);
        }
        let unit = self.compile(one, &units, true)?;
        let list = unit.file("list");
        let listed = self.step("test-list", &unit.ident, &units, true, true, |c| {
            c.arg("--output").arg(&list).arg(one.root_file());
        });
        match listed {
            Err(why) if why.contains("has no tests") => fs::write(&list, "").map_err(|e| e.to_string())?,
            other => other?,
        }
        units.push(unit.clone());
        let tests = fs::read_to_string(&list).map_err(|e| e.to_string())?;
        if tests.trim().is_empty() {
            self.objects(&units)?;
            println!("rattle  {:<12} compiles, no tests", one.name);
            return Ok(0);
        }
        let base = unit.base.with_file_name("harness");
        let harness = Unit { ident: "harness".into(), base, hash: unit.hash, edition: false };
        self.source(&harness, &self.sdk.harness.join("plain.rt"), &units, false)?;
        units.push(harness);
        // Tests read their files from the crate's folder, as under cargo.
        let root = one.root_file();
        let folder = root.parent().and_then(Path::parent).unwrap_or(Path::new("."));
        needs.push(one.name.clone());
        let exe = self.executable(&units, &self.libraries(&needs)?, &format!("{}-tests", one.name))?;
        let (passed, failed) = run_tests(&exe, &tests, folder);
        println!(
            "rattle  {:<12} {passed} passed, {failed} failed ({:.1} s)",
            one.name,
            started.elapsed().as_secs_f32()
        );
        Ok(failed)
    }
}

fn run_tests(exe: &Path, list: &str, folder: &Path) -> (usize, usize) {
    let (mut passed, mut failed) = (0, 0);
    for line in list.lines() {
        let mut words = line.split(' ');
        let (Some(id), Some(name)) = (words.next(), words.next()) else { continue };
        let expected = words.next().unwrap_or("");
        if expected == "ignored" {
            continue;
        }
        let why = match run_one(exe, id, folder) {
            Err(why) => why,
            Ok((Some(50), _)) if expected != "panics" => String::new(),
            Ok((None, 4)) if expected == "panics" => String::new(),
            Ok((code, signal)) => format!("exit {code:?}, signal {signal}"),
        };
        if why.is_empty() {
            passed += 1;
        } else {
            failed += 1;
            println!("FAILED  {name}: {why}");
        }
    }
    (passed, failed)
}

fn run_one(exe: &Path, id: &str, folder: &Path) -> Result<(Option<i32>, i32), String> {
    let mut child = Command::new(exe).arg(id).current_dir(folder).spawn().map_err(|e| e.to_string())?;
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            // Rattle makes programs only for Linux. Elsewhere this never runs.
            #[cfg(unix)]
            let signal = std::os::unix::process::ExitStatusExt::signal(&status).unwrap_or(0);
            #[cfg(not(unix))]
            let signal = 0;
            return Ok((status.code(), signal));
        }
        if Instant::now() > end {
            let _ = child.kill();
            let _ = child.wait();
            return Err("timed out".into());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn hash_sources(folder: &Path, hasher: &mut DefaultHasher) -> Result<(), String> {
    let mut entries: Vec<PathBuf> =
        fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            hash_sources(&path, hasher)?;
        } else {
            path.hash(hasher);
            fs::read(&path).map_err(|e| e.to_string())?.hash(hasher);
        }
    }
    Ok(())
}

fn run(mut command: Command) -> Result<(), String> {
    let out = command.output().map_err(|e| format!("{:?}: {e}", command.get_program()))?;
    if out.status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&out.stderr);
    let notes = |l: &&str| !l.starts_with("note: this ") && !l.contains("left to the baseline generator");
    let text: Vec<&str> = text.lines().filter(notes).collect();
    Err(if text.is_empty() { format!("{command:?} ended with {}", out.status) } else { text.join("\n") })
}
