//! What is left of a crash for whoever has to find out why: a file beside the saves that a player can send.
use crate::rescue::Folder;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// The file with all crashes, the newest first.
pub const REPORT: &str = "crash.txt";
/// What the program said when it broke, until the supervisor puts it into the report.
const LAST_WORDS: &str = "last-words";
/// What it runs on.
const ABOUT: &str = "about";
/// Older crashes than fit are forgotten.
const MOST: usize = 64 << 10;
/// Panics of threads could come at the same time.
static ONCE: Mutex<bool> = Mutex::new(false);

/// From now on a panic also leaves its words in the folder. `about` tells which game this is.
pub fn begin(folder: &Folder, about: &str) {
    let _ = std::fs::remove_file(folder.path().join(LAST_WORDS));
    let _ = folder.write(ABOUT, about.as_bytes());
    let folder = folder.clone();
    // On Linux new code is tried in a copy of this program, whose panics are no crash of the game.
    let own = std::process::id();
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        before(info);
        let Ok(mut said) = ONCE.lock() else { return };
        // The first one says why. What follows is mostly a consequence.
        if *said || std::process::id() != own {
            return;
        }
        *said = true;
        let thread = std::thread::current();
        let words = format!("{} (thread '{}')", info, thread.name().unwrap_or("without a name"));
        let _ = std::fs::write(folder.path().join(LAST_WORDS), words);
    }));
}

/// More about what it runs on, as soon as that is known.
pub fn add(folder: &Folder, line: &str) {
    let old = folder.read(ABOUT).unwrap_or_default();
    let _ = folder.write(ABOUT, format!("{}\n{line}", String::from_utf8_lossy(&old)).as_bytes());
}

/// Puts one ending on top of the report.
pub(crate) fn report(folder: &Folder, why: &str) {
    let text = |name: &str| folder.read(name).map(|b| String::from_utf8_lossy(&b).trim().to_string()).ok();
    let words = text(LAST_WORDS).unwrap_or_else(|| "It left no words, as when a script or a driver touches memory that isn't its own.".into());
    let about = text(ABOUT).unwrap_or_default();
    let mut all = format!("{}  {why}\n{words}\n{about}\n\n", date());
    all += &text(REPORT).unwrap_or_default();
    if all.len() > MOST {
        let cut = (0..=MOST).rev().find(|i| all.is_char_boundary(*i)).unwrap_or(0);
        all.truncate(cut);
    }
    let _ = folder.write(REPORT, all.as_bytes());
    let _ = std::fs::remove_file(folder.path().join(LAST_WORDS));
}

/// Why a game couldn't begin, or ended with an error. Not a crash, but it belongs there, too.
pub fn failed(folder: &Folder, why: &str) {
    let _ = std::fs::write(folder.path().join(LAST_WORDS), why);
    report(folder, "the game ended with an error");
}

/// `2026-12-28 17:03:55 UTC`
fn date() -> String {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, rest) = ((seconds / 86_400) as i64, seconds % 86_400);
    // Years begin in March here, so that the odd day of a leap year is the last one.
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day = days.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let (d, m) = (day - (153 * month + 2) / 5 + 1, if month < 10 { month + 3 } else { month - 9 });
    let y = era * 400 + year + (m <= 2) as i64;
    format!("{y}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC", rest / 3600, rest / 60 % 60, rest % 60)
}
