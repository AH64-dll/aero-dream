//! A take owns a new directory. Readers may publish only a complete manifest.
//! The first unused legacy name is retained for scripts which capture once.
use crate::sound::Tape;
use crate::Result;
use aero_codec::{write_json, JsonValue};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const RESERVE: u64 = 64 * 1024 * 1024;
pub static OWNER_GONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn owner_gone() -> bool { OWNER_GONE.load(std::sync::atomic::Ordering::Acquire) }

pub struct Spec {
    pub size: [u32; 2],
    pub count: u32,
    pub ticks: u32,
    pub first: u64,
    pub dt: f32,
    pub mp4: bool,
    pub camera: String,
}

pub struct Take {
    spec: Spec,
    dir: PathBuf,
    child: Option<Child>,
    tape: Option<Tape>,
    /// What the manifest says about it.
    sound: String,
    written: u32,
    tick: u64,
    bytes: u64,
    last_check: Instant,
    complete: bool,
}

fn atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let part = path.with_added_extension("part");
    fs::write(&part, data)?;
    fs::rename(part, path)
}

#[cfg(windows)]
fn available(root: &Path) -> io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(path: *const u16, user: *mut u64, total: *mut u64, free: *mut u64) -> i32;
    }
    let dir: Vec<_> = root.as_os_str().encode_wide().chain([0]).collect();
    let mut bytes = 0;
    // The path is NUL terminated and the output buffer lives through the call.
    let ok = unsafe { GetDiskFreeSpaceExW(dir.as_ptr(), &mut bytes, std::ptr::null_mut(), std::ptr::null_mut()) };
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(bytes) }
}

#[cfg(not(windows))]
fn available(root: &Path) -> io::Result<u64> {
    let output = Command::new("df").env("LC_ALL", "C").arg("-Pk").arg(root.canonicalize()?).output()?;
    let report = String::from_utf8_lossy(&output.stdout);
    report.lines().nth(1).and_then(|l| l.split_whitespace().skip_while(|f| !f.ends_with('%')).next()
        .and_then(|pct| l.split_once(pct)?.0.split_whitespace().last()?.parse::<u64>().ok()))
        .map(|n| n.saturating_mul(1024)).filter(|_| output.status.success())
        .ok_or_else(|| io::Error::other("cannot read free space with df -Pk"))
}

fn encoder() -> Command {
    let mut cmd = Command::new(std::env::var_os("AERO_FFMPEG").unwrap_or_else(|| "ffmpeg".into()));
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    cmd.args(["-nostdin", "-loglevel", "error", "-n"]);
    cmd
}

fn reserve(first: &Path) -> io::Result<PathBuf> {
    let root = first.parent().ok_or_else(|| io::Error::other("capture needs a parent directory"))?;
    fs::create_dir_all(root)?;
    let id = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_micros();
    for n in 0..100 {
        let path = if n == 0 { first.to_owned() } else { root.join(format!("take-{id}-{}-{n}.film", std::process::id())) };
        match fs::create_dir(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("could not reserve a new film name"))
}

fn space(free: u64, estimate: u64) -> Result<()> {
    let need = RESERVE.saturating_add(estimate);
    if free < need {
        Err(format!("estimated {need} bytes needed including reserve, {free} available. Choose a larger AERO_CAPTURE_DIR before open, reduce the size or try format=mp4"))
    } else { Ok(()) }
}

impl Take {
    pub fn start(path: &Path, spec: Spec) -> Result<Self> {
        let target = match std::env::var_os("AERO_CAPTURE_DIR").filter(|p| !p.is_empty()) {
            Some(p) => {
                let root = PathBuf::from(p);
                if !root.is_absolute() { return Err("AERO_CAPTURE_DIR must be an absolute folder".into()); }
                root.join(path.file_name().ok_or("no shot name")?).with_extension("film")
            }
            None => path.with_extension("film"),
        };
        Self::create(&target, spec)
    }

    fn create(target: &Path, spec: Spec) -> Result<Self> {
        let [w,h] = spec.size;
        if spec.mp4 && (w % 2 != 0 || h % 2 != 0) {
            return Err("MP4 needs even width and height. Use an explicit size such as 840x840".into());
        }
        let dir = reserve(target).map_err(|e| format!("{}: {e}", target.display()))?;
        let mut take = Self { tick: spec.first, spec, dir, child: None, tape: None, sound: String::new(), written: 0, bytes: 0,
            last_check: Instant::now(), complete: false };
        take.manifest("incomplete").map_err(|e| take.error(e))?;
        take.preflight(0)?;
        if take.spec.mp4 {
            let log = fs::File::create(take.dir.join("encoder.log")).map_err(|e| take.error(e))?;
            let child = encoder().args(["-f","rawvideo","-pix_fmt","rgba",
                "-video_size",&format!("{w}x{h}"),"-framerate",&format!("{:.9}",take.rate()),
                "-i","pipe:0","-an","-c:v","libx264","-preset","veryfast","-crf","15","-pix_fmt","yuv420p",
                "-movflags","+faststart","-f","mp4"]).arg(take.dir.join("movie.mp4.part"))
                .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(log).spawn()
                .map_err(|e| take.error(format!("could not start ffmpeg ({e}). Set AERO_FFMPEG or use format=png")))?;
            take.child = Some(child);
        }
        Ok(take)
    }

    /// What is heard goes into the film too. `open` makes the file that it is given.
    pub fn with_sound(&mut self, open: impl FnOnce(&Path) -> Result<Tape>) -> Result<()> {
        self.tape = Some(open(&self.dir.join("sound.wav")).map_err(|e| self.error(e))?);
        Ok(())
    }

    /// After each tick, whether it has a picture or not.
    pub fn hear(&mut self) -> Result<()> {
        let Some(tape) = &mut self.tape else { return Ok(()) };
        tape.go_on(self.spec.dt).map_err(|e| self.error(e))
    }

    /// Without this only the sound in the movie is missing, and the file beside it has that.
    fn join_sound(&mut self, movie: &Path, wav: &Path) -> bool {
        let out = self.dir.join("sounding.mp4.part");
        let Ok(log) = fs::File::options().append(true).open(self.dir.join("encoder.log")) else { return false };
        let done = encoder().arg("-i").arg(movie).arg("-i").arg(wav)
            .args(["-map","0:v","-map","1:a","-c:v","copy","-c:a","aac","-b:a","192k","-movflags","+faststart","-f","mp4"]).arg(&out)
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(log).status();
        let is_done = done.is_ok_and(|s| s.success()) && fs::rename(&out, movie).is_ok();
        let _ = fs::remove_file(if is_done { wav } else { &out });
        is_done
    }

    fn rate(&self) -> f64 {
        // The simulation uses a fixed step. Preserve the duration of odd tick counts.
        self.spec.count as f64 * (1.0 / self.spec.dt as f64).round() / self.spec.ticks as f64
    }

    fn manifest(&self, status: &str) -> io::Result<()> {
        let [w,h] = self.spec.size;
        let camera = write_json(&JsonValue::String(self.spec.camera.clone()),false);
        let kind = if self.spec.mp4 { "mp4" } else { "png" };
        let name = if self.spec.mp4 { "movie.mp4" } else { "%05d.png" };
        let text = format!(concat!(
            "{{\"version\":1,\"status\":\"{}\",\"format\":\"{}\",\"file\":\"{}\",",
            "\"camera\":{},\"width\":{},\"height\":{},\"start_tick\":{},\"last_tick\":{},",
            "\"ticks\":{},\"frames\":{},\"written\":{},\"fps\":{:.9},\"bytes\":{},\"sound\":{}}}\n"),
            status, kind, name, camera, w, h, self.spec.first, self.tick, self.spec.ticks,
            self.spec.count, self.written, self.rate(), self.bytes, write_json(&JsonValue::String(self.sound.clone()), false));
        atomic(&self.dir.join("manifest.json"), text.as_bytes())
    }

    fn error(&self, e: impl std::fmt::Display) -> String {
        format!("{}: {e}. Incomplete take, {}/{} frames {}, last tick {}. Previous takes retained",
            self.dir.display(), self.written, self.spec.count, if self.spec.mp4 { "sent to encoder" } else { "saved" }, self.tick)
    }

    fn preflight(&mut self, sample: u64) -> Result<()> {
        let free = available(&self.dir).map_err(|e| self.error(e))?;
        let remaining = u64::from(self.spec.count - self.written);
        let pixels = u64::from(self.spec.size[0]) * u64::from(self.spec.size[1]);
        // PNG size is measured from a rendered sample. Encoded video is an estimate
        // only, so also check free space throughout the take.
        let estimate = if self.spec.mp4 { pixels / 12 + 1024 } else { sample + sample / 4 + 4096 };
        space(free, remaining.saturating_mul(estimate)).map_err(|e| self.error(e))?;
        self.last_check = Instant::now();
        Ok(())
    }

    pub fn check_cancel(&self) -> Result<()> {
        if owner_gone() || self.dir.join("cancel").exists() { Err(self.error("capture cancelled")) } else { Ok(()) }
    }

    pub fn frame(&mut self, size: [u32; 2], pixels: &[u8], tick: u64) -> Result<()> {
        let [w,h] = self.spec.size;
        if size != self.spec.size || pixels.len() != w as usize * h as usize * 4 || self.written >= self.spec.count {
            return Err(self.error("unexpected frame size or count"));
        }
        let more = self.last_check.elapsed() >= Duration::from_secs(1) || self.written % 30 == 0;
        if self.spec.mp4 {
            if more { self.preflight(0)?; }
            // The pipe applies back pressure. No queue of uncompressed pictures.
            let pipe = self.child.as_mut().and_then(|c| c.stdin.as_mut()).ok_or("encoder stdin closed")?;
            pipe.write_all(pixels).map_err(|e| self.error(format!("ffmpeg stopped ({e}), see encoder.log")))?;
        } else {
            let png = aero_codec::encode_png(w, h, aero_codec::PngColor::Rgba, pixels).map_err(|e| self.error(e))?;
            if more || self.written == 2 {
                let mean = (self.bytes + png.len() as u64) / u64::from(self.written + 1);
                self.preflight(mean)?;
            }
            let path = self.dir.join(format!("{:05}.png", self.written+1));
            atomic(&path,&png).map_err(|e| self.error(e))?;
            self.bytes += png.len() as u64;
        }
        self.written += 1;
        self.tick = tick;
        if !self.spec.mp4 || more { self.manifest("incomplete").map_err(|e| self.error(e))?; }
        Ok(())
    }

    pub fn finish(mut self) -> Result<String> {
        self.check_cancel()?;
        if self.written != self.spec.count || self.tick != self.spec.first + u64::from(self.spec.ticks) {
            return Err(self.error("unexpected frame count or final tick"));
        }
        let path = if let Some(child) = &mut self.child {
            drop(child.stdin.take());
            let status = child.wait().map_err(|e| self.error(e))?;
            if !status.success() { return Err(self.error(format!("ffmpeg exited with {status}, see encoder.log"))); }
            let part = self.dir.join("movie.mp4.part");
            if let Some(tape) = self.tape.take() {
                let wav = tape.path.clone();
                self.sound = tape.finish().map_err(|e| self.error(e))?;
                if !self.join_sound(&part, &wav) { self.sound += ", only in sound.wav, see encoder.log"; }
            }
            self.bytes = fs::metadata(&part).map_err(|e| self.error(e))?.len();
            if self.bytes < 32 { return Err(self.error("encoder produced no movie")); }
            let out = self.dir.join("movie.mp4");
            fs::rename(part, &out).map_err(|e| self.error(e))?;
            out.display().to_string()
        } else {
            if let Some(tape) = self.tape.take() {
                self.sound = tape.finish().map_err(|e| self.error(e))? + ", in sound.wav";
            }
            format!("{}/00001.png to {:05}.png", self.dir.display(),self.written)
        };
        self.manifest("complete").map_err(|e| self.error(e))?;
        self.complete = true;
        let sound = if self.sound.is_empty() { String::new() } else { format!("\n{}", self.sound) };
        Ok(format!("{path}, {}x{}, {:.3} each second{sound}\nmanifest {}", self.spec.size[0], self.spec.size[1],
            self.rate(), self.dir.join("manifest.json").display()))
    }
}

impl Drop for Take {
    fn drop(&mut self) {
        if !self.complete {
            if let Some(c) = &mut self.child {
                drop(c.stdin.take());
                let _ = c.kill();
                let _ = c.wait();
            }
            let _ = self.manifest("incomplete");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(count: u32) -> Spec {
        Spec { size: [8,8], count, ticks: count*2, first: 0, dt: 1.0/60.0, mp4: false, camera: "photo".into() }
    }

    #[test]
    fn preflight_keeps_the_reserve() {
        assert!(space(RESERVE+600,601).is_err());
        assert!(space(RESERVE+600,600).is_ok());
        assert!(space(0,u64::MAX).is_err());
    }

    #[test]
    fn interruption_and_retry_never_replace_a_good_take() {
        let parent = std::env::temp_dir().join(format!("aero-capture-{}-{}", std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        let target = parent.join("shot-1.film");
        let pixels = [73u8; 256];
        let mut a = Take::create(&target, spec(1)).unwrap();
        a.frame([8,8], &pixels, 2).unwrap();
        a.finish().unwrap();
        let good = fs::read(target.join("00001.png")).unwrap();
        let mut b = Take::create(&target, spec(135)).unwrap();
        let path = b.dir.clone();
        assert_ne!(target,path);
        for i in 1..=107 { b.frame([8,8], &pixels, 2*i).unwrap(); }
        // A blocked staging file simulates a write failure without filling the test drive.
        fs::create_dir(path.join("00108.png.part")).unwrap();
        let why = b.frame([8,8], &pixels, 216).unwrap_err();
        assert!(why.contains("107/135") && why.contains("tick 214"));
        drop(b);
        assert!(!path.join("00108.png").exists());
        let s = fs::read_to_string(path.join("manifest.json")).unwrap();
        assert_eq!(aero_codec::parse_json(&s,8).unwrap().get("written").unwrap().as_usize(),Some(107));
        assert!(s.contains("incomplete"));
        let mut retry = Take::create(&target,spec(135)).unwrap();
        let retry_dir = retry.dir.clone();
        for i in 1..=135 { retry.frame([8,8], &pixels, 2*i).unwrap(); }
        retry.finish().unwrap();
        assert_eq!(fs::read_dir(retry_dir).unwrap().count(),136);
        assert_eq!(fs::read(target.join("00001.png")).unwrap(),good);
        let cancelled = Take::create(&target,spec(2)).unwrap();
        fs::write(cancelled.dir.join("cancel"),[]).unwrap();
        assert!(cancelled.check_cancel().is_err());
        drop(cancelled);
        fs::remove_dir_all(&parent).unwrap();
    }
}
