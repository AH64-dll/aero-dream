//! The Windows installer. `scripts/package.py` puts the zip archive of the engine behind the end of this program, which
//! unpacks it for the person who starts it. Nothing needs an administrator, and nothing is fetched from anywhere.
//!
//! `aero-setup [--quiet] [--folder FOLDER] [--no-path]`, and `uninstall.exe [--quiet]` in the installed folder.
#![windows_subsystem = "windows"]
mod archive;
#[cfg(windows)]
mod system;
#[cfg(windows)]
mod work;

#[cfg(windows)]
fn main() {
    std::process::exit(work::run(&std::env::args().skip(1).collect::<Vec<_>>()));
}

#[cfg(not(windows))]
fn main() {
    let _ = archive::Archive::read;
    eprintln!("This installs the engine on Windows. On Linux unpack the archive and put its folder bin into PATH.");
    std::process::exit(2);
}
