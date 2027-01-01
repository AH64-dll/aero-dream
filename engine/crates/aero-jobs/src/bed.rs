//! Where one thread sleeps until somebody wakes it. Waking a thread that is awake costs nothing but one exchange, and the
//! next sleep then ends at once, so that no call is ever lost.
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Condvar, Mutex};

const AWAKE: u32 = 0;
const ASLEEP: u32 = 1;
const CALLED: u32 = 2;

/// Far enough from the next one that two threads don't fight over the same line of the cache.
#[repr(align(64))]
pub(crate) struct Bed {
    state: AtomicU32,
    lock: Mutex<()>,
    bell: Condvar,
}

impl Bed {
    pub fn new() -> Self {
        Self { state: AtomicU32::new(AWAKE), lock: Mutex::new(()), bell: Condvar::new() }
    }

    /// Only for the thread whose bed it is. It may also wake for no reason, so look again at what it waits for.
    pub fn sleep(&self) {
        let mut held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.state.compare_exchange(AWAKE, ASLEEP, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            while self.state.load(Ordering::Acquire) == ASLEEP {
                held = self.bell.wait(held).unwrap_or_else(|e| e.into_inner());
            }
        }
        self.state.store(AWAKE, Ordering::Release);
    }

    pub fn wake(&self) {
        if self.state.swap(CALLED, Ordering::AcqRel) == ASLEEP {
            // Not between its last look and its sleep.
            drop(self.lock.lock().unwrap_or_else(|e| e.into_inner()));
            self.bell.notify_one();
        }
    }
}
