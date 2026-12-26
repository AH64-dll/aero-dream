//! Moving pictures for other programs, such as the editor, through a file in memory. The viewer says how large they
//! should be and where they are seen from, so that moving its camera changes nothing in the world. It must go on asking,
//! or the pictures end.
//!
//! The game writes frames to three places by turns. Whoever reads one checks its number before and after.
use crate::Result;
use std::fs::{File, OpenOptions};
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Where something is seen from. `angle` is the whole vertical one in radians. `flat` is the height in metres of a view
/// without perspective, or 0.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Eyes {
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub angle: f32,
    pub flat: f32,
}

/// What a viewer wants to see.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Wish {
    pub size: [u32; 2],
    /// From here, or from the game's own camera.
    pub eyes: Option<Eyes>,
}

/// Real-time player input sent from viewer to game every frame.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct LiveInput {
    pub walk: [f32; 2],
    /// Cumulative mouse-look radians (game consumes delta from its last seen value).
    pub look: [f32; 2],
    pub held: u32,
    pub active: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Frame {
    pub number: u64,
    pub tick: u64,
    pub size: [u32; 2],
    /// From where it was really seen.
    pub eyes: Eyes,
    /// Four bytes for each pixel: red, green, blue and nothing.
    pub pixels: Vec<u8>,
}

pub const MOST: [u32; 2] = [3840, 2160];
const MAGIC: u32 = 0x3156_4541; // AEV1
const PLACES: u64 = 3;
const HEAD: usize = 64;
const FIRST: u64 = 4096;
const ROOM: u64 = HEAD as u64 + MOST[0] as u64 * MOST[1] as u64 * 4;
// The game writes here,
const NEWEST: u64 = 16;
const GAME_BEAT: u64 = 24;
const PICKED: u64 = 256;
// and the viewer here.
const WISH: u64 = 64;
const WISH_BYTES: usize = 56;
const PICK: u64 = 128;
const INPUT: u64 = 512;
const INPUT_BYTES: usize = 28;
/// A viewer that is quiet for so long is gone.
const QUIET: Duration = Duration::from_secs(3);

fn put(out: &mut Vec<u8>, words: &[u32]) {
    words.iter().for_each(|w| out.extend_from_slice(&w.to_le_bytes()));
}
fn word(bytes: &[u8], i: usize) -> u32 {
    let b = &bytes[i * 4..i * 4 + 4];
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}
fn long(bytes: &[u8], i: usize) -> u64 {
    word(bytes, i) as u64 | (word(bytes, i + 1) as u64) << 32
}
fn halves(n: u64) -> [u32; 2] {
    [n as u32, (n >> 32) as u32]
}
impl Eyes {
    fn put(&self, out: &mut Vec<u8>) {
        put(out, &self.position.map(f32::to_bits));
        put(out, &self.rotation.map(f32::to_bits));
        put(out, &[self.angle.to_bits(), self.flat.to_bits()]);
    }
    fn read(bytes: &[u8], i: usize) -> Eyes {
        let f = |k: usize| f32::from_bits(word(bytes, i + k));
        Eyes { position: [f(0), f(1), f(2)], rotation: [f(3), f(4), f(5), f(6)], angle: f(7), flat: f(8) }
    }
    /// A turn without length or a place that isn't one would break the picture for everybody.
    fn is_good(&self) -> bool {
        let r = self.rotation;
        let length = r.iter().map(|x| x * x).sum::<f32>();
        self.position.iter().all(|x| x.is_finite() && x.abs() < 1e7)
            && (0.9..1.1).contains(&length)
            && (0.01..3.1).contains(&self.angle)
            && (0.0..1e6).contains(&self.flat)
    }
}

/// The game's end.
pub struct Feed {
    file: File,
    pub path: PathBuf,
    beat: u32,
    heard: Instant,
    told: Instant,
    pulse: u64,
    newest: u64,
    picked: u32,
    input_seq: u32,
    input_look: [f32; 2],
}

impl Feed {
    /// In memory if this system has a folder for that, and otherwise in `folder`.
    pub fn new(folder: &Path) -> Result<Feed> {
        let memory = Path::new("/dev/shm");
        forget_dead(memory);
        let me = std::process::id();
        let mut why = String::new();
        for place in [memory, folder] {
            for number in 0..64 {
                let path = place.join(format!("aero-view-{me}-{number}"));
                match OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&path) {
                    Ok(file) => return Self::start(file, path),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(e) => {
                        why = format!("{}: {e}", path.display());
                        break;
                    }
                }
            }
        }
        Err(why)
    }

    fn start(file: File, path: PathBuf) -> Result<Feed> {
        let now = Instant::now();
        let feed = Feed { file, path, beat: 0, heard: now, told: now, pulse: 0, newest: 0, picked: 0, input_seq: 0, input_look: [0.0; 2] };
        // Only the pages that are written take memory.
        feed.file.set_len(FIRST + ROOM * PLACES).map_err(|e| e.to_string())?;
        let mut head = Vec::new();
        put(&mut head, &[MAGIC, PLACES as u32]);
        feed.write(&head, 0)?;
        Ok(feed)
    }

    fn write(&self, bytes: &[u8], at: u64) -> Result<()> {
        self.file.write_all_at(bytes, at).map_err(|e| format!("{}: {e}", self.path.display()))
    }

    /// What the viewer wants now, or `None` once it is gone.
    pub fn wish(&mut self) -> Option<Wish> {
        let mut bytes = [0u8; WISH_BYTES];
        self.file.read_exact_at(&mut bytes, WISH).ok()?;
        if word(&bytes, 0) != self.beat {
            self.beat = word(&bytes, 0);
            self.heard = Instant::now();
        } else if self.heard.elapsed() > QUIET {
            return None;
        }
        if self.told.elapsed() > Duration::from_millis(100) {
            self.told = Instant::now();
            self.pulse += 1;
            let _ = self.write(&self.pulse.to_le_bytes(), GAME_BEAT);
        }
        let eyes = Eyes::read(&bytes, 4);
        let size = [word(&bytes, 1).clamp(64, MOST[0]), word(&bytes, 2).clamp(64, MOST[1])];
        // It has said nothing yet.
        let size = if self.beat == 0 { [640, 360] } else { size };
        Some(Wish { size, eyes: Some(eyes).filter(|e| word(&bytes, 3) != 0 && e.is_good()) })
    }

    pub fn send(&mut self, tick: u64, size: [u32; 2], eyes: Eyes, pixels: &[u8]) -> Result<()> {
        if size[0] > MOST[0] || size[1] > MOST[1] || pixels.len() != size[0] as usize * size[1] as usize * 4 {
            return Err("a frame of the wrong size".into());
        }
        let number = self.newest + 1;
        let at = FIRST + ROOM * (number % PLACES);
        self.write(&0u64.to_le_bytes(), at)?;
        self.write(pixels, at + HEAD as u64)?;
        let mut head = Vec::with_capacity(HEAD);
        put(&mut head, &halves(number));
        put(&mut head, &halves(tick));
        put(&mut head, &size);
        eyes.put(&mut head);
        // The number comes last, since it says that the rest is right.
        self.write(&head[8..], at + 8)?;
        self.write(&head[..8], at)?;
        self.write(&number.to_le_bytes(), NEWEST)?;
        self.newest = number;
        Ok(())
    }

    /// A point of the picture, from 0 to 1, that the viewer has just asked about.
    pub fn question(&mut self) -> Option<[f32; 2]> {
        let mut bytes = [0u8; 12];
        self.file.read_exact_at(&mut bytes, PICK).ok()?;
        let at = [f32::from_bits(word(&bytes, 1)), f32::from_bits(word(&bytes, 2))];
        if word(&bytes, 0) == self.picked {
            return None;
        }
        self.picked = word(&bytes, 0);
        at.iter().all(|x| (0.0..1.0).contains(x)).then_some(at)
    }

    /// Latest per-frame player input if the viewer wrote a newer sequence.
    /// Returns `(input, look_delta)` so mouse deltas are never dropped or double-counted.
    pub fn take_input(&mut self) -> Option<(LiveInput, [f32; 2])> {
        let mut bytes = [0u8; INPUT_BYTES];
        self.file.read_exact_at(&mut bytes, INPUT).ok()?;
        let seq = word(&bytes, 0);
        if seq == 0 || seq == self.input_seq {
            return None;
        }
        self.input_seq = seq;
        let f = |k: usize| f32::from_bits(word(&bytes, k));
        let look = [f(4), f(5)];
        let delta = if look[0].is_finite() && look[1].is_finite() {
            [look[0] - self.input_look[0], look[1] - self.input_look[1]]
        } else { [0.0; 2] };
        if look[0].is_finite() && look[1].is_finite() { self.input_look = look; }
        let input = LiveInput {
            active: word(&bytes, 1) != 0,
            walk: [f(2), f(3)].map(|v| if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 }),
            look: self.input_look,
            held: word(&bytes, 6),
        };
        Some((input, delta))
    }

    /// The name of what is there, or nothing.
    pub fn answer(&mut self, name: &str) -> Result<()> {
        let mut bytes = Vec::new();
        let name = &name.as_bytes()[..name.len().min(200)];
        put(&mut bytes, &[name.len() as u32]);
        bytes.extend_from_slice(name);
        self.write(&bytes, PICKED + 4)?;
        self.write(&self.picked.to_le_bytes(), PICKED)
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Games that crashed couldn't clean up.
fn forget_dead(folder: &Path) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let owner = name.strip_prefix("aero-view-").and_then(|r| r.split('-').next()?.parse::<u32>().ok());
        if owner.is_some_and(|id| !Path::new(&format!("/proc/{id}")).exists()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The other end: what `view` answered is the path. Call `wish` for each picture that you show, or at least each second.
pub struct Viewer {
    file: File,
    beat: u32,
    shown: u64,
    asked: u32,
    game: (u64, Instant),
    input_seq: u32,
    input_look: [f32; 2],
}

impl Viewer {
    pub fn open(path: &Path) -> Result<Viewer> {
        let file = OpenOptions::new().read(true).write(true).open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut head = [0u8; 8];
        file.read_exact_at(&mut head, 0).map_err(|e| e.to_string())?;
        if word(&head, 0) != MAGIC || word(&head, 1) != PLACES as u32 {
            return Err(format!("{} isn't a view of this version", path.display()));
        }
        Ok(Viewer { file, beat: 0, shown: 0, asked: 0, game: (0, Instant::now()), input_seq: 0, input_look: [0.0; 2] })
    }

    pub fn wish(&mut self, wish: &Wish) -> Result<()> {
        self.beat = self.beat.wrapping_add(1).max(1);
        let mut bytes = Vec::with_capacity(WISH_BYTES);
        put(&mut bytes, &[self.beat, wish.size[0], wish.size[1], wish.eyes.is_some() as u32]);
        wish.eyes.unwrap_or_default().put(&mut bytes);
        self.file.write_all_at(&bytes, WISH).map_err(|e| e.to_string())
    }

    /// Sends real-time play input (walk, cumulative look delta in radians, held button bits).
    pub fn send_input(&mut self, walk: [f32; 2], look_delta: [f32; 2], held: u32, active: bool) -> Result<()> {
        self.input_look[0] += look_delta[0];
        self.input_look[1] += look_delta[1];
        self.input_seq = self.input_seq.wrapping_add(1).max(1);
        let mut bytes = Vec::with_capacity(INPUT_BYTES);
        put(&mut bytes, &[
            self.input_seq, active as u32,
            walk[0].clamp(-1.0, 1.0).to_bits(), walk[1].clamp(-1.0, 1.0).to_bits(),
            self.input_look[0].to_bits(), self.input_look[1].to_bits(),
            held,
        ]);
        self.file.write_all_at(&bytes, INPUT).map_err(|e| e.to_string())
    }

    /// The newest frame, if there is one that this viewer hasn't had. `into` keeps its memory.
    pub fn latest(&mut self, into: &mut Frame) -> bool {
        for _ in 0..4 {
            let mut newest = [0u8; 8];
            if self.file.read_exact_at(&mut newest, NEWEST).is_err() || long(&newest, 0) <= self.shown {
                return false;
            }
            let number = long(&newest, 0);
            let at = FIRST + ROOM * (number % PLACES);
            let mut head = [0u8; HEAD];
            if self.file.read_exact_at(&mut head, at).is_err() || long(&head, 0) != number {
                continue;
            }
            let size = [word(&head, 4), word(&head, 5)];
            if size[0] > MOST[0] || size[1] > MOST[1] {
                return false;
            }
            into.pixels.resize(size[0] as usize * size[1] as usize * 4, 0);
            let read = self.file.read_exact_at(&mut into.pixels, at + HEAD as u64).is_ok();
            // Written over meanwhile?
            let mut again = [0u8; 8];
            if !read || self.file.read_exact_at(&mut again, at).is_err() || long(&again, 0) != number {
                continue;
            }
            (into.number, into.tick, into.size) = (number, long(&head, 2), size);
            into.eyes = Eyes::read(&head, 6);
            self.shown = number;
            return true;
        }
        false
    }

    /// Asks what is at a point of the picture, from 0 to 1. The answer comes from `picked` some frames later.
    pub fn pick(&mut self, x: f32, y: f32) -> Result<()> {
        self.asked = self.asked.wrapping_add(1).max(1);
        let mut bytes = Vec::new();
        put(&mut bytes, &[x.to_bits(), y.to_bits()]);
        self.file.write_all_at(&bytes, PICK + 4).map_err(|e| e.to_string())?;
        self.file.write_all_at(&self.asked.to_le_bytes(), PICK).map_err(|e| e.to_string())
    }

    /// `None` while there is no answer to the last question. An empty name is the sky.
    pub fn picked(&self) -> Option<String> {
        let mut bytes = [0u8; 208];
        self.file.read_exact_at(&mut bytes, PICKED).ok()?;
        if self.asked == 0 || word(&bytes, 0) != self.asked {
            return None;
        }
        let length = (word(&bytes, 1) as usize).min(200);
        Some(String::from_utf8_lossy(&bytes[8..8 + length]).to_string())
    }

    /// Whether the game still looks after this view. If not, ask it for a new one. A picture that stands still is
    /// sent only now and then.
    pub fn is_alive(&mut self) -> bool {
        let mut bytes = [0u8; 8];
        let now = if self.file.read_exact_at(&mut bytes, GAME_BEAT).is_ok() { long(&bytes, 0) } else { self.game.0 };
        if now != self.game.0 {
            self.game = (now, Instant::now());
        }
        self.game.1.elapsed() < Duration::from_secs(2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_arrive_whole_and_wishes_go_back() {
        let mut feed = Feed::new(&std::env::temp_dir()).unwrap();
        let mut viewer = Viewer::open(&feed.path).unwrap();
        let mut frame = Frame { number: 0, tick: 0, size: [0; 2], eyes: Eyes::default(), pixels: Vec::new() };
        assert!(!viewer.latest(&mut frame));
        assert_eq!(feed.wish(), Some(Wish { size: [640, 360], eyes: None }));
        let eyes = Eyes { position: [1.0, 2.0, 3.0], rotation: [0.0, 0.0, 0.0, 1.0], angle: 1.0, flat: 0.0 };
        viewer.wish(&Wish { size: [100, 9], eyes: Some(eyes) }).unwrap();
        assert_eq!(feed.wish(), Some(Wish { size: [100, 64], eyes: Some(eyes) }));
        // A broken turn is no wish.
        viewer.wish(&Wish { size: [100, 100], eyes: Some(Eyes { rotation: [f32::NAN; 4], ..eyes }) }).unwrap();
        assert_eq!(feed.wish(), Some(Wish { size: [100, 100], eyes: None }));
        for n in 1..=5u8 {
            feed.send(n as u64 * 10, [2, 2], eyes, &[n; 16]).unwrap();
        }
        assert!(viewer.latest(&mut frame));
        assert_eq!((frame.number, frame.tick, frame.size, frame.eyes, &frame.pixels[..]), (5, 50, [2, 2], eyes, &[5u8; 16][..]));
        assert!(!viewer.latest(&mut frame));
        assert!(feed.send(0, [2, 2], eyes, &[0; 15]).is_err());
        assert_eq!((viewer.picked(), feed.question()), (None, None));
        viewer.pick(0.25, 0.5).unwrap();
        assert_eq!((viewer.picked(), feed.question(), feed.question()), (None, Some([0.25, 0.5]), None));
        feed.answer("crate-2").unwrap();
        assert_eq!(viewer.picked().as_deref(), Some("crate-2"));
        let path = feed.path.clone();
        drop(feed);
        assert!(!path.exists());
    }
}
