//! Installing and taking away.
use crate::archive::Archive;
use crate::{fetch, system};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Behind the archive: its size in 8 bytes, then this.
const MARK: &[u8; 8] = b"AEROZIP1";
/// All files that were installed, one in each line. Only these are ever removed.
const LIST: &str = "installed.txt";
const UNINSTALL: &str = "uninstall.exe";

struct Wish {
    quiet: bool,
    path: bool,
    downloads: bool,
    /// Fetches everything, also what this computer has already.
    own: bool,
    folder: Option<PathBuf>,
    /// This is a copy outside of the folder, which a program can't remove while it runs from there.
    remove: Option<PathBuf>,
}

fn read(args: &[String]) -> Result<Wish, String> {
    let mut wish = Wish { quiet: false, path: true, downloads: true, own: false, folder: None, remove: None };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut folder = || args.next().map(PathBuf::from).ok_or(format!("{arg} needs a folder"));
        match arg.as_str() {
            "--quiet" => wish.quiet = true,
            "--no-path" => wish.path = false,
            "--no-downloads" => wish.downloads = false,
            "--own" => wish.own = true,
            "--folder" => wish.folder = Some(folder()?),
            "--remove" => wish.remove = Some(folder()?),
            other => return Err(format!("'{other}'? This knows --quiet, --no-path, --no-downloads, --own and --folder FOLDER")),
        }
    }
    Ok(wish)
}

pub fn run(args: &[String]) -> i32 {
    let is_quiet = args.iter().any(|a| a == "--quiet");
    let done = read(args).and_then(|wish| {
        let own = std::env::current_exe().map_err(|e| e.to_string())?;
        if let Some(folder) = &wish.remove {
            return remove(folder, &wish);
        }
        let bytes = std::fs::read(&own).map_err(|e| format!("{}: {e}", own.display()))?;
        match packed(&bytes) {
            Some((program, archive)) => install(program, archive, &wish),
            None => leave(&own, &wish),
        }
    });
    match done {
        Ok(said) => {
            if !is_quiet && !said.is_empty() {
                system::say(&said, false);
            }
            0
        }
        Err(why) => {
            if !is_quiet {
                system::say(&why, true);
            }
            eprintln!("{why}");
            1
        }
    }
}

/// This program alone, and the archive behind it.
fn packed(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let rest = bytes.strip_suffix(MARK)?;
    let (rest, size) = rest.split_at_checked(rest.len().checked_sub(8)?)?;
    let size = u64::from_le_bytes(size.try_into().ok()?) as usize;
    rest.split_at_checked(rest.len().checked_sub(size)?)
}

fn usual() -> Result<PathBuf, String> {
    let own = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()).ok_or("Windows doesn't say where programs go. Use --folder FOLDER")?;
    Ok(PathBuf::from(own).join("Programs").join("Aero Engine"))
}

fn install(program: &[u8], archive: &[u8], wish: &Wish) -> Result<String, String> {
    let archive = Archive::read(archive)?;
    let folder = wish.folder.clone().map_or_else(usual, Ok)?;
    let folder = std::path::absolute(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let size: u64 = archive.files.iter().map(|f| f.size as u64).sum();
    let is_there = folder.join(LIST).is_file();
    if !is_there && std::fs::read_dir(&folder).is_ok_and(|mut d| d.next().is_some()) {
        return Err(format!("{} holds other things. Choose an empty folder with --folder", folder.display()));
    }
    let path = if wish.path { "\n\nIt also puts the command `aero` into your PATH." } else { "" };
    let what = if is_there { "Replace" } else { "Install" };
    let needs = if wish.downloads { fetch::missing(&folder, !wish.own) } else { Vec::new() };
    let gets = match needs.as_slice() {
        [] => String::new(),
        some => format!("\n\nIt then downloads what this computer lacks, from those who make it:\n{}", some.iter().map(|n| format!("- {}", n.about())).collect::<Vec<_>>().join("\n")),
    };
    let question = format!("{what} Aero Engine {} in\n{}\n({} MB)?{path}{gets}", env!("CARGO_PKG_VERSION"), folder.display(), size / 1_000_000);
    if !wish.quiet && !system::ask(&question) {
        return Ok(String::new());
    }
    if is_there {
        clear(&folder)?;
    }
    // The list first, so that whatever stops this in the middle can still be taken away.
    let mut names: Vec<&str> = archive.files.iter().map(|f| f.path.as_str()).collect();
    names.push(UNINSTALL);
    put(&folder.join(LIST), names.join("\n").as_bytes())?;
    for file in &archive.files {
        put(&folder.join(&file.path), &archive.unpack(file)?)?;
    }
    put(&folder.join(UNINSTALL), program)?;
    let bad = fetch::fetch(&folder, &needs, wish.quiet);
    let place = folder.display().to_string();
    if wish.path {
        system::in_path(&format!("{place}\\bin"), true)?;
        system::list(&place, env!("CARGO_PKG_VERSION"), size)?;
    }
    let how = if wish.path { "Open a new terminal and write:" } else { "Its programs are in the folder bin. In a terminal there write:" };
    if !bad.is_empty() {
        return Err(format!("Aero Engine is in {place}, but this is still missing:\n\n{}\n\nStart this setup again to fetch it.", bad.join("\n")));
    }
    let card = if fetch::has_vulkan() { "" } else { "\n\nThis computer has no Vulkan yet. Get the newest driver from the maker of the graphics card." };
    Ok(format!("Aero Engine is in {place}.{card}\n\n{how}\n\naero new my-game\naero play my-game\n\nThe guide is docs\\FIRST-GAME.md there."))
}

fn put(to: &Path, bytes: &[u8]) -> Result<(), String> {
    let failed = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::PermissionDenied => format!("{} is in use. Close the engine's programs and try again", to.display()),
        _ => format!("{}: {e}", to.display()),
    };
    std::fs::create_dir_all(to.parent().ok_or("no folder")?).map_err(failed)?;
    std::fs::write(to, bytes).map_err(failed)
}

/// Asks, and goes on from a copy in the folder for temporary files.
fn leave(own: &Path, wish: &Wish) -> Result<String, String> {
    let folder = own.parent().filter(|f| f.join(LIST).is_file());
    let folder = folder.ok_or("this program has no engine in it. scripts/package.py makes the installer")?;
    if !wish.quiet && !system::ask(&format!("Take Aero Engine away from\n{}?\n\nYour own games stay.", folder.display())) {
        return Ok(String::new());
    }
    let copy = std::env::temp_dir().join(format!("aero-uninstall-{}.exe", std::process::id()));
    std::fs::copy(own, &copy).map_err(|e| format!("{}: {e}", copy.display()))?;
    let mut command = Command::new(&copy);
    command.arg("--remove").arg(folder).current_dir(std::env::temp_dir());
    if wish.quiet {
        command.arg("--quiet");
    }
    command.spawn().map_err(|e| format!("{}: {e}", copy.display()))?;
    Ok(String::new())
}

fn remove(folder: &Path, wish: &Wish) -> Result<String, String> {
    if !folder.join(LIST).is_file() {
        return Err(format!("no Aero Engine in {}", folder.display()));
    }
    let started = std::time::Instant::now();
    // The program that started this one may take a moment to end.
    while let Err(why) = clear(folder) {
        if started.elapsed().as_secs() >= 5 {
            return Err(why);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    fetch::remove(folder)?;
    let _ = std::fs::remove_dir(folder);
    system::in_path(&format!("{}\\bin", folder.display()), false)?;
    system::unlist();
    let is_left = folder.exists();
    let more = if is_left && !wish.quiet { format!("\n\n{} still has files that aren't the engine's.", folder.display()) } else { String::new() };
    Ok(format!("Aero Engine is gone.{more}"))
}

/// Takes away what was installed, and what the compiler made of it. Folders go only if nothing is left in them.
fn clear(folder: &Path) -> Result<(), String> {
    let list = std::fs::read_to_string(folder.join(LIST)).map_err(|e| format!("{}: {e}", folder.join(LIST).display()))?;
    let is_inside = |p: &str| !p.is_empty() && !p.contains(['\\', ':']) && p.split('/').all(|p| !p.is_empty() && p != "." && p != "..");
    let mut folders: Vec<PathBuf> = Vec::new();
    // `cargo` marks what it makes.
    let target = folder.join("target");
    if target.join("CACHEDIR.TAG").is_file() {
        std::fs::remove_dir_all(&target).map_err(|e| format!("{}: {e}", target.display()))?;
    }
    for line in list.lines().filter(|l| is_inside(l)) {
        let file = folder.join(line);
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("{} is in use. Close the engine's programs and try again", file.display()));
            }
            _ => {}
        }
        folders.extend(file.ancestors().skip(1).take_while(|f| *f != folder).map(Path::to_path_buf));
    }
    let _ = std::fs::remove_file(folder.join("Cargo.lock"));
    std::fs::remove_file(folder.join(LIST)).map_err(|e| e.to_string())?;
    // The deepest first.
    folders.sort_by_key(|f| std::cmp::Reverse(f.components().count()));
    folders.dedup();
    folders.iter().for_each(|f| { let _ = std::fs::remove_dir(f); });
    let _ = std::fs::remove_dir(folder);
    Ok(())
}
