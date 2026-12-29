//! What the engine calls and Windows doesn't have: Rust for games with code, Python for the environment tools, FFmpeg for
//! films. Each comes from those who make it, into the engine's own folder `deps`, and only if this computer has none that
//! works. Nothing outside of that folder changes, and it goes when the engine is taken away.
use crate::archive::Archive;
use crate::system;
use aero_codec::sha256;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// `aero` looks for this folder when it starts.
pub const FOLDER: &str = "deps";
/// Says that the folder was made here, so that taking it away can't hit anything else.
const MARK: &str = "MADE-BY-AERO-SETUP.txt";
const RUST: &str = "1.93.0-x86_64-pc-windows-gnu";

struct Source {
    url: &'static str,
    sum: &'static str,
}

const RUSTUP: Source = Source {
    url: "https://static.rust-lang.org/rustup/archive/1.29.0/x86_64-pc-windows-gnu/rustup-init.exe",
    sum: "03dbaae1d33a4d220bd0d202e5092955dae859c119074192ca513f8c4713fff7",
};
const PYTHON: Source = Source {
    url: "https://www.python.org/ftp/python/3.13.17/python-3.13.17-embed-amd64.zip",
    sum: "9e35319bffedab8b36ad44d8f377cb4f1733bcec257a0b6d04d94f01486ddb38",
};
const NUMPY: Source = Source {
    url: "https://files.pythonhosted.org/packages/dd/8e/9fadd0a3e0d1b55537c201c2e7381366b1588a4e48f54dd99ae50d856232/numpy-2.6.0-cp313-cp313-win_amd64.whl",
    sum: "7fb5108428ca11eee17d8323ffaa75a9e3b27dcf5a24d59195eaecbbc7a7a6a3",
};
const OPENCV: Source = Source {
    url: "https://files.pythonhosted.org/packages/26/d1/a52c8d8e1cecf86725930170dfba1c7c1f59674ac8f131e96583aa41433d/opencv_python_headless-5.1.0.95-cp37-abi3-win_amd64.whl",
    sum: "2fd11ce2e88feb28869ad5762a31546ce0062e7c55c130c425ccd3918a19e4fa",
};
const FFMPEG: Source = Source {
    url: "https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-essentials_build.zip",
    sum: "b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd",
};

#[derive(Clone, Copy, PartialEq)]
pub enum Need {
    Rust,
    Python,
    Ffmpeg,
}

impl Need {
    pub fn about(self) -> &'static str {
        match self {
            Need::Rust => "Rust, for the code of games (about 200 MB)",
            Need::Python => "Python with NumPy and OpenCV, for the environment tools (75 MB)",
            Need::Ffmpeg => "FFmpeg, for films as MP4 (120 MB)",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Need::Rust => "rust",
            Need::Python => "python",
            Need::Ffmpeg => "ffmpeg",
        }
    }
}

/// A program that shows no window of its own.
fn quiet(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command
}

fn works(command: &mut Command) -> bool {
    command.status().is_ok_and(|s| s.success())
}

/// What neither this computer nor the engine's folder has. A compiler that can't link, or a Python without its packages,
/// is as good as none.
pub fn missing(folder: &Path, asks_computer: bool) -> Vec<Need> {
    let own = folder.join(FOLDER);
    let is_there = |need: &Need| {
        if own.join(need.name()).join("ready").is_file() {
            return true;
        }
        asks_computer && match need {
            Need::Rust => links("rustc".as_ref()) && works(quiet("cargo").arg("--version")),
            Need::Python => works(quiet("python").args(["-c", "import sys, numpy, cv2; sys.exit(sys.version_info < (3, 9))"])),
            Need::Ffmpeg => {
                let said = quiet("ffmpeg").args(["-hide_banner", "-encoders"]).stdout(Stdio::piped()).output();
                said.is_ok_and(|s| String::from_utf8_lossy(&s.stdout).contains("libx264")) && works(quiet("ffprobe").arg("-version"))
            }
        }
    };
    [Need::Rust, Need::Python, Need::Ffmpeg].into_iter().filter(|n| !is_there(n)).collect()
}

/// Rust for Visual Studio needs a linker that it doesn't bring, so only a try tells.
fn links(compiler: &Path) -> bool {
    let place = std::env::temp_dir().join(format!("aero-setup-{}", std::process::id()));
    if std::fs::create_dir_all(&place).is_err() {
        return false;
    }
    let code = place.join("a.rs");
    let done = std::fs::write(&code, "#[no_mangle] pub extern \"C\" fn a() -> usize { vec![1; 3].len() }").is_ok()
        && works(quiet(compiler).args(["--edition=2021", "--crate-type=cdylib", "-o"]).arg(place.join("a.dll")).arg(&code));
    let _ = std::fs::remove_dir_all(&place);
    done
}

/// Fetches all of these. What fails is told, and the others still come.
pub fn fetch(folder: &Path, needs: &[Need], is_quiet: bool) -> Vec<String> {
    if needs.is_empty() {
        return Vec::new();
    }
    if !is_quiet {
        system::console("Aero Engine is getting what it needs");
    }
    let own = folder.join(FOLDER);
    let note = "Fetched by the setup of Aero Engine. It is removed together with the engine.\r\n";
    if let Err(e) = std::fs::create_dir_all(&own).and_then(|()| std::fs::write(own.join(MARK), note)) {
        return vec![format!("{}: {e}", own.display())];
    }
    let mut bad = Vec::new();
    for (i, need) in needs.iter().enumerate() {
        if !is_quiet {
            println!("\n{} of {}: {}", i + 1, needs.len(), need.about());
        }
        let place = own.join(need.name());
        // Half of an earlier try.
        let _ = std::fs::remove_dir_all(&place);
        let done = std::fs::create_dir_all(&place).map_err(|e| e.to_string()).and_then(|()| match need {
            Need::Rust => rust(&place, is_quiet),
            Need::Python => python(&place, is_quiet),
            Need::Ffmpeg => ffmpeg(&place, is_quiet),
        });
        match done.and_then(|()| std::fs::write(place.join("ready"), "").map_err(|e| e.to_string())) {
            Ok(()) => {}
            Err(why) => {
                let _ = std::fs::remove_dir_all(&place);
                bad.push(format!("{}: {why}", need.name()));
            }
        }
    }
    bad
}

/// With the `curl` that is a part of Windows. What arrives must be exactly what was tried when this was made.
fn download(from: &Source, to: &Path, is_quiet: bool) -> Result<Vec<u8>, String> {
    let system = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let curl = system.join(r"System32\curl.exe");
    let mut command = if is_quiet { quiet(&curl) } else { Command::new(&curl) };
    command.args(["--fail", "--location", "--proto", "=https", "--proto-redir", "=https", "--retry", "3", "--connect-timeout", "20"]);
    command.args(["--speed-limit", "1000", "--speed-time", "60", if is_quiet { "--silent" } else { "--progress-bar" }]);
    let done = command.arg("--output").arg(to).arg(from.url).status().map_err(|e| format!("{}: {e}", curl.display()))?;
    if !done.success() {
        return Err(format!("{} can't be reached", from.url));
    }
    let bytes = std::fs::read(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let sum: String = sha256(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    if sum != from.sum {
        let _ = std::fs::remove_file(to);
        return Err(format!("{} isn't the file that was expected, so it isn't used", from.url));
    }
    Ok(bytes)
}

/// Unpacks what `wants` gives a place.
fn unpack(from: &Source, place: &Path, is_quiet: bool, wants: impl Fn(&str) -> Option<String>) -> Result<(), String> {
    let part = place.join("part");
    let bytes = download(from, &part, is_quiet)?;
    let archive = Archive::read(&bytes)?;
    for file in &archive.files {
        let Some(name) = wants(&file.path) else { continue };
        let to = place.join(name);
        std::fs::create_dir_all(to.parent().unwrap_or(place)).map_err(|e| format!("{}: {e}", to.display()))?;
        std::fs::write(&to, archive.unpack(file)?).map_err(|e| format!("{}: {e}", to.display()))?;
    }
    std::fs::remove_file(&part).map_err(|e| e.to_string())
}

fn rust(place: &Path, is_quiet: bool) -> Result<(), String> {
    let program = place.join("rustup-init.exe");
    download(&RUSTUP, &program, is_quiet)?;
    let (home, cargo) = (place.join("home"), place.join("cargo"));
    let mut command = if is_quiet { quiet(&program) } else { Command::new(&program) };
    // Its own homes, so that a Rust that is there for other work stays as it is.
    command.env("RUSTUP_HOME", &home).env("CARGO_HOME", &cargo).env("RUSTUP_INIT_SKIP_PATH_CHECK", "yes").env_remove("RUSTUP_TOOLCHAIN");
    let (host, version) = ("x86_64-pc-windows-gnu", RUST.split('-').next().unwrap_or(RUST));
    command.args(["-y", "--quiet", "--no-modify-path", "--profile", "minimal", "--default-host", host, "--default-toolchain", version]);
    if !command.status().map_err(|e| e.to_string())?.success() {
        return Err("its own installer didn't finish".into());
    }
    let made = home.join("toolchains").join(RUST);
    let bin = place.join("toolchain");
    std::fs::rename(&made, &bin).map_err(|e| format!("{}: {e}", made.display()))?;
    // The compiler works alone. What only fetches and chooses compilers isn't needed.
    let _ = std::fs::remove_file(&program);
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&cargo);
    if links(&bin.join("bin/rustc.exe")) { Ok(()) } else { Err("the compiler doesn't work".into()) }
}

fn python(place: &Path, is_quiet: bool) -> Result<(), String> {
    unpack(&PYTHON, place, is_quiet, |p| Some(p.into()))?;
    for wheel in [NUMPY, OPENCV] {
        unpack(&wheel, place, is_quiet, |p| Some(format!("site-packages/{p}")))?;
    }
    // Where this kind of Python looks for modules.
    let paths = place.join("python313._pth");
    std::fs::write(&paths, "python313.zip\r\n.\r\nsite-packages\r\n").map_err(|e| format!("{}: {e}", paths.display()))?;
    if works(quiet(place.join("python.exe")).args(["-c", "import numpy, cv2"])) { Ok(()) } else { Err("its packages don't start".into()) }
}

fn ffmpeg(place: &Path, is_quiet: bool) -> Result<(), String> {
    // All is in one folder with the version in its name.
    unpack(&FFMPEG, place, is_quiet, |p| {
        let (_, p) = p.split_once('/')?;
        (p == "bin/ffmpeg.exe" || p == "bin/ffprobe.exe" || p.starts_with("LICENSE") || p.starts_with("README")).then(|| p.into())
    })?;
    if works(quiet(place.join("bin/ffmpeg.exe")).arg("-version")) { Ok(()) } else { Err("it doesn't start".into()) }
}

/// Takes the folder away, if it was made here.
pub fn remove(folder: &Path) -> Result<(), String> {
    let own = folder.join(FOLDER);
    if !own.join(MARK).is_file() {
        return Ok(());
    }
    std::fs::remove_dir_all(&own).map_err(|e| format!("{}: {e}. Close the engine's programs and try again", own.display()))
}

/// The engine draws with Vulkan, which only the driver of the graphics card can bring.
pub fn has_vulkan() -> bool {
    let system = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    system.join(r"System32\vulkan-1.dll").is_file()
}
