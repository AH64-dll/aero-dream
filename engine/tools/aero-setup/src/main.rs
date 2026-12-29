//! The Windows installer. `scripts/package.py` puts the zip archive of the engine behind the end of this program, which
//! unpacks it for the person who starts it. Nothing needs an administrator.
//! Then it fetches what the engine calls and this computer lacks: Rust, Python and FFmpeg (`fetch.rs`).
//!
//! `aero-setup [--quiet] [--folder FOLDER] [--no-path] [--no-downloads] [--own]`, and `uninstall.exe [--quiet]` in the installed folder.
#![windows_subsystem = "windows"]
#[cfg(any(windows, test))]
mod archive;
#[cfg(windows)]
mod fetch;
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
    eprintln!("This installs the engine on Windows. On Linux unpack the archive and put its folder bin into PATH.");
    std::process::exit(2);
}
