//! A child is a fork: a copy of this program that shares its memory until one of them writes.
use crate::{Ended, Result};
use std::ffi::c_int;

unsafe extern "C" {
    fn fork() -> c_int;
    fn waitpid(pid: c_int, status: *mut c_int, options: c_int) -> c_int;
    fn kill(pid: c_int, signal: c_int) -> c_int;
    fn alarm(seconds: u32) -> u32;
    fn prctl(option: c_int, value: usize) -> c_int;
    fn _exit(code: c_int) -> !;
}

const WNOHANG: c_int = 1;
const SIGKILL: c_int = 9;
const PR_SET_PDEATHSIG: c_int = 1;
const PR_SET_DUMPABLE: c_int = 4;

/// A copy of this program with only the calling thread.
pub struct Child {
    pid: c_int,
}

impl Child {
    /// Runs `work` in the copy, which then ends with the code that it gives. The copy is killed after
    /// `seconds`, unless that is 0, and when this program ends.
    pub fn start(seconds: u32, work: impl FnOnce() -> i32) -> Result<Child> {
        let pid = unsafe { fork() };
        if pid < 0 {
            return Err("can't fork".into());
        }
        if pid == 0 {
            unsafe {
                prctl(PR_SET_PDEATHSIG, SIGKILL as usize);
                // Else the system spends seconds on writing the memory of a crash to the disk, while the player waits.
                prctl(PR_SET_DUMPABLE, 0);
                alarm(seconds);
            }
            let code = work();
            // Not `exit`: that would close the window and the GPU, which belong to the parent.
            unsafe { _exit(code) }
        }
        Ok(Child { pid })
    }

    /// Doesn't wait.
    pub fn ended(&mut self) -> Ended {
        self.look(WNOHANG)
    }

    /// Waits for the end.
    pub fn wait(&mut self) -> Ended {
        loop {
            match self.look(0) {
                Ended::Not => {}
                end => return end,
            }
        }
    }

    fn look(&mut self, options: c_int) -> Ended {
        if self.pid == 0 {
            return Ended::Code(-1);
        }
        let mut status = 0;
        let got = unsafe { waitpid(self.pid, &mut status, options) };
        if got == 0 {
            return Ended::Not;
        }
        self.pid = 0;
        if got < 0 {
            return Ended::Code(-1);
        }
        let signal = status & 0x7f;
        if signal == 0 { Ended::Code((status >> 8) & 0xff) } else { Ended::Signal(signal) }
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        if self.pid > 0 {
            let mut status = 0;
            unsafe {
                kill(self.pid, SIGKILL);
                waitpid(self.pid, &mut status, 0);
            }
        }
    }
}
