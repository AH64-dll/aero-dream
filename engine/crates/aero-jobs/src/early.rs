//! What takes long to make is made early, on a thread of its own that gives way to all others.
use std::sync::mpsc::{channel, Sender};

type Job = Box<dyn FnOnce() + Send>;

/// The thread ends with this.
pub struct Early {
    to: Sender<Job>,
}

impl Default for Early {
    fn default() -> Early {
        Early::new()
    }
}

impl Early {
    pub fn new() -> Early {
        let (to, jobs) = channel::<Job>();
        let work = move || {
            give_way(10);
            jobs.into_iter().for_each(|job| job());
        };
        // Without a thread everything is made when it is needed.
        let _ = std::thread::Builder::new().name("early".into()).spawn(work);
        Early { to }
    }

    pub fn ask(&self, job: impl FnOnce() + Send + 'static) {
        let _ = self.to.send(Box::new(job));
    }
}

/// The thread that calls this, and all that it starts later, let others go first: pictures and ticks on computers with few
/// cores, or the person's own programs beside a game that nobody sees. 19 is the most, and there is no way back.
pub fn give_way(much: u32) {
    let much = much.min(19) as i32;
    #[cfg(target_os = "linux")]
    {
        unsafe extern "C" {
            fn nice(more: i32) -> i32;
        }
        // Sound: it takes a number, and on Linux it is about this thread only.
        unsafe { nice(much) };
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThread() -> *mut core::ffi::c_void;
            fn SetThreadPriority(thread: *mut core::ffi::c_void, priority: i32) -> i32;
        }
        let _ = much;
        // Sound: the handle always means the thread that asks. -1 is "below normal".
        unsafe { SetThreadPriority(GetCurrentThread(), -1) };
    }
}
