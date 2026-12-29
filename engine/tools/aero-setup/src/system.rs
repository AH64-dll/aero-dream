//! What Windows has to know: where programs are looked for, and what stands in the list of installed programs.
use std::ffi::c_void;
use std::ptr::{null, null_mut};

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegCreateKeyExW(
        key: *mut c_void, name: *const u16, zero: u32, class: *const u16, options: u32, access: u32,
        security: *const c_void, out: *mut *mut c_void, was: *mut u32,
    ) -> i32;
    fn RegQueryValueExW(key: *mut c_void, name: *const u16, zero: *mut u32, kind: *mut u32, data: *mut u8, size: *mut u32) -> i32;
    fn RegSetValueExW(key: *mut c_void, name: *const u16, zero: u32, kind: u32, data: *const u8, size: u32) -> i32;
    fn RegDeleteTreeW(key: *mut c_void, name: *const u16) -> i32;
    fn RegCloseKey(key: *mut c_void) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn AllocConsole() -> i32;
    fn SetConsoleTitleW(title: *const u16) -> i32;
    fn GetStdHandle(which: u32) -> *mut c_void;
    fn SetConsoleMode(handle: *mut c_void, mode: u32) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(owner: *mut c_void, text: *const u16, title: *const u16, kind: u32) -> i32;
    fn SendMessageTimeoutW(
        window: *mut c_void, message: u32, first: usize, second: *const u16, how: u32, ms: u32, out: *mut usize,
    ) -> isize;
}

/// `HKEY_CURRENT_USER`. A 32-bit number whose sign goes on through all 64 bits.
const USER: *mut c_void = 0x8000_0001_u32 as i32 as isize as *mut c_void;
const READ_AND_WRITE: u32 = 0x2_001f;
const TEXT: u32 = 1;
/// May hold `%NAME%`, which Windows fills in.
const OPEN_TEXT: u32 = 2;
const NUMBER: u32 = 4;
const NOT_THERE: i32 = 2;
const LISTED: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\AeroEngine";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

struct Key(*mut c_void);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

impl Key {
    /// Opens it, or makes it if there is none.
    fn open(name: &str) -> Result<Key, String> {
        let mut key = null_mut();
        let name16 = wide(name);
        // All pointers are valid during the call, and `key` is only used if it went well.
        let bad = unsafe { RegCreateKeyExW(USER, name16.as_ptr(), 0, null(), 0, READ_AND_WRITE, null(), &mut key, null_mut()) };
        if bad == 0 { Ok(Key(key)) } else { Err(format!("Windows doesn't open its settings {name} (error {bad})")) }
    }

    /// The words as they are written, with their kind. `None` if there are none.
    fn text(&self, name: &str) -> Result<Option<(String, u32)>, String> {
        let name16 = wide(name);
        let (mut kind, mut size) = (0, 0);
        let failed = |bad: i32| format!("Windows doesn't tell its setting {name} (error {bad})");
        let bad = unsafe { RegQueryValueExW(self.0, name16.as_ptr(), null_mut(), &mut kind, null_mut(), &mut size) };
        if bad == NOT_THERE {
            return Ok(None);
        }
        if bad != 0 || (kind != TEXT && kind != OPEN_TEXT) {
            return Err(failed(bad));
        }
        let mut words = vec![0u16; size as usize / 2 + 1];
        let mut room = (words.len() * 2) as u32;
        let bad = unsafe { RegQueryValueExW(self.0, name16.as_ptr(), null_mut(), &mut kind, words.as_mut_ptr().cast(), &mut room) };
        if bad != 0 {
            return Err(failed(bad));
        }
        let end = words.iter().position(|w| *w == 0).unwrap_or(words.len());
        // Whatever can't be read as text would be lost when it is written again.
        String::from_utf16(&words[..end]).map(|text| Some((text, kind))).map_err(|_| failed(0))
    }

    fn put(&self, name: &str, kind: u32, bytes: &[u8]) -> Result<(), String> {
        let name16 = wide(name);
        let bad = unsafe { RegSetValueExW(self.0, name16.as_ptr(), 0, kind, bytes.as_ptr(), bytes.len() as u32) };
        if bad == 0 { Ok(()) } else { Err(format!("Windows doesn't keep its setting {name} (error {bad})")) }
    }

    fn put_text(&self, name: &str, kind: u32, text: &str) -> Result<(), String> {
        let bytes: Vec<u8> = wide(text).iter().flat_map(|w| w.to_le_bytes()).collect();
        self.put(name, kind, &bytes)
    }
}

fn is_same(a: &str, b: &str) -> bool {
    a.trim_end_matches('\\').eq_ignore_ascii_case(b.trim_end_matches('\\'))
}

/// Puts a folder into this person's PATH, or takes it out. All others stay as they are.
pub fn in_path(folder: &str, wants: bool) -> Result<(), String> {
    let key = Key::open("Environment")?;
    let (old, kind) = key.text("Path")?.unwrap_or((String::new(), OPEN_TEXT));
    let is_there = old.split(';').any(|p| is_same(p, folder));
    if is_there == wants {
        return Ok(());
    }
    let new = if wants {
        let gap = if old.is_empty() || old.ends_with(';') { "" } else { ";" };
        format!("{old}{gap}{folder}")
    } else {
        old.split(';').filter(|p| !is_same(p, folder)).collect::<Vec<_>>().join(";")
    };
    key.put_text("Path", kind, &new)?;
    // Terminals that are opened from now on know it.
    const EVERYBODY: *mut c_void = 0xffff as *mut c_void;
    const SETTING_CHANGED: u32 = 0x1a;
    const UNLESS_HUNG: u32 = 2;
    let what = wide("Environment");
    unsafe { SendMessageTimeoutW(EVERYBODY, SETTING_CHANGED, 0, what.as_ptr(), UNLESS_HUNG, 2000, null_mut()) };
    Ok(())
}

/// An entry under Settings, Apps.
pub fn list(folder: &str, version: &str, bytes: u64) -> Result<(), String> {
    let key = Key::open(LISTED)?;
    key.put_text("DisplayName", TEXT, "Aero Engine")?;
    key.put_text("DisplayVersion", TEXT, version)?;
    key.put_text("InstallLocation", TEXT, folder)?;
    key.put_text("UninstallString", TEXT, &format!("\"{folder}\\uninstall.exe\""))?;
    key.put_text("QuietUninstallString", TEXT, &format!("\"{folder}\\uninstall.exe\" --quiet"))?;
    key.put("EstimatedSize", NUMBER, &((bytes / 1024) as u32).to_le_bytes())?;
    key.put("NoModify", NUMBER, &1u32.to_le_bytes())?;
    key.put("NoRepair", NUMBER, &1u32.to_le_bytes())
}

pub fn unlist() {
    let name = wide(LISTED);
    unsafe { RegDeleteTreeW(USER, name.as_ptr()) };
}

/// A window for text, where long downloads show how far they are.
pub fn console(title: &str) {
    let title = wide(title);
    unsafe {
        AllocConsole();
        SetConsoleTitleW(title.as_ptr());
        // Without this a click into the window stops everything until a key is pressed, which looks like a crash.
        const INPUT: u32 = -10_i32 as u32;
        const NO_SELECTING_BY_MOUSE: u32 = 0x80 | 0x1;
        SetConsoleMode(GetStdHandle(INPUT), NO_SELECTING_BY_MOUSE);
    }
}

pub fn say(text: &str, is_bad: bool) {
    let sign = if is_bad { 0x10 } else { 0x40 };
    let (text, title) = (wide(text), wide("Aero Engine"));
    unsafe { MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), sign) };
}

pub fn ask(text: &str) -> bool {
    const YES_OR_NO: u32 = 0x4 | 0x20;
    const YES: i32 = 6;
    let (text, title) = (wide(text), wide("Aero Engine"));
    unsafe { MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), YES_OR_NO) == YES }
}
