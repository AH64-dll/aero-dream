//! Windows can't fork. A child is this program started once more, with the same arguments and one variable that
//! says what it is for. The system ends it when this program ends, however that happens.
use crate::{Ended, Result};
use std::ffi::c_void;
use std::os::windows::io::AsRawHandle;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(security: *const c_void, name: *const u16) -> *mut c_void;
    fn SetInformationJobObject(job: *mut c_void, class: i32, data: *const c_void, size: u32) -> i32;
    fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
    fn SetErrorMode(mode: u32) -> u32;
}

/// What a supervised game is told: the inherited handle of the shared memory, and how the last one ended.
const SUPERVISED: &str = "AERO_SUPERVISED";
static TOLD: OnceLock<Option<String>> = OnceLock::new();

pub struct Child {
    process: std::process::Child,
    ends: Option<Instant>,
}

impl Child {
    /// `variable` tells the new program what it is. It is killed after `seconds`, unless that is 0.
    /// `input` is written to it by another thread, so that nobody waits for a large world to arrive.
    pub fn again(
        seconds: u32,
        variable: (&str, &str),
        input: Option<Box<dyn FnOnce() -> Vec<u8> + Send>>,
    ) -> Result<Child> {
        let failed = |e: std::io::Error| format!("can't start this program again: {e}");
        let mut command = Command::new(std::env::current_exe().map_err(failed)?);
        command.args(std::env::args_os().skip(1)).env(variable.0, variable.1);
        command.stdin(if input.is_some() { Stdio::piped() } else { Stdio::inherit() });
        let mut process = command.spawn().map_err(failed)?;
        if let Some(job) = job() {
            // If the system refuses, the child only outlives a crash of this program.
            unsafe { AssignProcessToJobObject(job as *mut c_void, process.as_raw_handle()) };
        }
        if let (Some(make), Some(mut pipe)) = (input, process.stdin.take()) {
            // A child that crashed doesn't read on, and its end tells why.
            std::thread::spawn(move || std::io::Write::write_all(&mut pipe, &make()));
        }
        let ends = (seconds > 0).then(|| Instant::now() + Duration::from_secs(seconds as u64));
        Ok(Child { process, ends })
    }

    /// A supervised copy of the game. `told` reaches it through `supervised`.
    pub fn game(told: &str) -> Result<Child> {
        Self::again(0, (SUPERVISED, told), None)
    }

    /// Doesn't wait.
    pub fn ended(&mut self) -> Ended {
        match self.process.try_wait() {
            Ok(Some(status)) => reason(status),
            Ok(None) if self.ends.is_some_and(|end| Instant::now() >= end) => {
                let _ = self.process.kill();
                let _ = self.process.wait();
                Ended::Signal(14)
            }
            Ok(None) => Ended::Not,
            Err(_) => Ended::Code(-1),
        }
    }

    /// Waits for the end.
    pub fn wait(&mut self) -> Ended {
        if self.ends.is_none() {
            return self.process.wait().map_or(Ended::Code(-1), reason);
        }
        loop {
            match self.ended() {
                Ended::Not => std::thread::sleep(Duration::from_millis(1)),
                end => return end,
            }
        }
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// An exception's number is the exit code. Every serious one starts with the bits 11.
fn reason(status: ExitStatus) -> Ended {
    let code = status.code().unwrap_or(-1);
    match code as u32 {
        0xc000_0005 => Ended::Signal(11),
        // An abort, which is how a panic ends, and an instruction that doesn't exist.
        0xc000_0409 => Ended::Signal(6),
        0xc000_001d => Ended::Signal(4),
        // Ctrl+C, or its window was closed.
        0xc000_013a => Ended::Signal(2),
        // The stack ran out, a division by zero, a wrong alignment.
        0xc000_00fd => Ended::Signal(11),
        0xc000_0094 => Ended::Signal(8),
        0x8000_0002 => Ended::Signal(7),
        0xc000_0000..=0xcfff_ffff => Ended::Signal(31),
        _ => Ended::Code(code),
    }
}

/// All children are in it. The system closes it with this program, and that ends them.
fn job() -> Option<usize> {
    static JOB: OnceLock<Option<usize>> = OnceLock::new();
    *JOB.get_or_init(|| {
        const EXTENDED_LIMITS: i32 = 9;
        const KILL_ON_CLOSE: u32 = 0x2000;
        // JOBOBJECT_EXTENDED_LIMIT_INFORMATION has 144 bytes. Its flags are at 16.
        let mut limits = [0u64; 18];
        limits[2] = KILL_ON_CLOSE as u64;
        let size = std::mem::size_of_val(&limits) as u32;
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            let is_set = !job.is_null() && SetInformationJobObject(job, EXTENDED_LIMITS, limits.as_ptr().cast(), size) != 0;
            is_set.then_some(job as usize)
        }
    })
}

/// Reads what this program was told. No child of its own inherits that, and a crash shows no dialog.
pub(crate) fn prepare() {
    TOLD.get_or_init(|| {
        const NO_DIALOGS: u32 = 0x1 | 0x2 | 0x8000;
        unsafe { SetErrorMode(NO_DIALOGS) };
        let told = std::env::var(SUPERVISED).ok();
        std::env::remove_var(SUPERVISED);
        told
    });
}

/// What `Child::game` was given, if this program is such a child.
pub fn supervised() -> Option<&'static str> {
    prepare();
    TOLD.get()?.as_deref()
}
