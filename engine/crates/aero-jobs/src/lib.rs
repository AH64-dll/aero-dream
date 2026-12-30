//! One permanent pool of worker threads that splits loops over all cores.
//!
//! The order in which pieces run changes from run to run, so a piece must write only its own part of the output.
//! Then the result is the same with any number of threads.
mod cut;
mod early;
pub use cut::{Cut, Times};
pub use early::Early;

use std::cell::UnsafeCell;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

type Work<'a> = &'a (dyn Fn(Range<usize>) + Sync);

#[derive(Clone, Copy)]
struct Loop {
    work: Work<'static>,
    count: usize,
    grain: usize,
}

struct Shared {
    /// Goes up by one when a loop starts. Workers sleep on it.
    turn: Mutex<usize>,
    wake: Condvar,
    /// The same number, to spin on before sleeping.
    started: AtomicUsize,
    /// Written only between loops, while no worker reads it.
    current: UnsafeCell<Option<Loop>>,
    next: AtomicUsize,
    /// How many workers haven't finished this turn.
    busy: AtomicUsize,
    stop: AtomicBool,
    /// A worker's piece panicked, so that worker is gone.
    failed: AtomicBool,
}

// Sound because `current` is written only while `busy` is 0, and published by `started`.
unsafe impl Sync for Shared {}
unsafe impl Send for Shared {}

pub struct Pool {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
    /// Held by the thread whose loop is running.
    running: AtomicBool,
}

const SPINS: usize = 2_000;

impl Pool {
    /// `threads` counts the caller, so 1 runs everything in place.
    pub fn new(threads: usize) -> Self {
        let shared = Arc::new(Shared {
            turn: Mutex::new(0),
            wake: Condvar::new(),
            started: AtomicUsize::new(0),
            current: UnsafeCell::new(None),
            next: AtomicUsize::new(0),
            busy: AtomicUsize::new(0),
            stop: AtomicBool::new(false),
            failed: AtomicBool::new(false),
        });
        let mut workers = Vec::new();
        for _ in 1..threads {
            let shared = shared.clone();
            workers.push(std::thread::spawn(move || worker(&shared)));
        }
        Self { shared, workers, running: AtomicBool::new(false) }
    }

    /// One thread for each core.
    pub fn for_this_machine() -> Self {
        Self::new(std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4))
    }

    pub fn threads(&self) -> usize {
        self.workers.len() + 1
    }

    /// Runs `work` on pieces of `0..count`, each at most `grain` long, and returns when all are done.
    /// Choose a grain that takes about 20 microseconds or more.
    ///
    /// A loop inside another loop, or on a second thread while one runs, is done in place.
    /// If a piece panics, so does this, but only after all others have finished with `work`.
    pub fn run(&self, count: usize, grain: usize, work: &(dyn Fn(Range<usize>) + Sync)) {
        let grain = grain.max(1);
        if count == 0 {
            return;
        }
        if count <= grain || self.workers.is_empty() || self.shared.failed.load(Ordering::Acquire) || self.running.swap(true, Ordering::AcqRel) {
            let mut start = 0;
            while start < count {
                let end = count.min(start + grain);
                work(start..end);
                start = end;
            }
            return;
        }
        let shared = &*self.shared;
        // Sound because this function doesn't end before every worker has finished with it, by a panic neither: that is
        // what `Turn` is for. Nothing between here and there can panic.
        let work: Work<'static> = unsafe { std::mem::transmute(work) };
        let all = Loop { work, count, grain };
        unsafe { *shared.current.get() = Some(all) };
        shared.next.store(0, Ordering::Relaxed);
        shared.busy.store(self.workers.len(), Ordering::Release);
        {
            let mut turn = locked(&shared.turn);
            *turn = turn.wrapping_add(1);
            shared.started.store(*turn, Ordering::Release);
        }
        shared.wake.notify_all();
        let turn = Turn(self);
        pieces(shared, all);
        drop(turn);
        assert!(!shared.failed.load(Ordering::Acquire), "a piece of this loop panicked on another thread");
    }

    /// Splits a slice into pieces of `grain` elements and works on them at the same time.
    /// The first argument of `work` is the index of the piece's first element.
    pub fn slices<T: Send>(&self, all: &mut [T], grain: usize, work: impl Fn(usize, &mut [T]) + Sync) {
        let (start, count) = (Pointer(all.as_mut_ptr()), all.len());
        self.run(count, grain, &|range| {
            // Sound because the pool gives each index to one piece only, all inside the slice.
            let piece = unsafe { std::slice::from_raw_parts_mut(start.get().add(range.start), range.len()) };
            work(range.start, piece);
        });
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        {
            let mut turn = locked(&self.shared.turn);
            *turn = turn.wrapping_add(1);
            self.shared.started.store(*turn, Ordering::Release);
        }
        self.shared.wake.notify_all();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

/// A loop that is running. It ends when every worker is done with it.
struct Turn<'a>(&'a Pool);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut spins = 0;
        while self.0.shared.busy.load(Ordering::Acquire) != 0 {
            spins += 1;
            if spins < SPINS { std::hint::spin_loop() } else { std::thread::yield_now() }
        }
        self.0.running.store(false, Ordering::Release);
    }
}

/// A worker's part in a loop. It ends even if the work panics, or the loop would wait forever.
struct Part<'a>(&'a Shared);

impl Drop for Part<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.failed.store(true, Ordering::Release);
        }
        self.0.busy.fetch_sub(1, Ordering::Release);
    }
}

/// The number is right even if somebody panicked while holding it.
fn locked(turn: &Mutex<usize>) -> std::sync::MutexGuard<'_, usize> {
    turn.lock().unwrap_or_else(|e| e.into_inner())
}

struct Pointer<T>(*mut T);
unsafe impl<T: Send> Sync for Pointer<T> {}
unsafe impl<T: Send> Send for Pointer<T> {}

impl<T> Pointer<T> {
    fn get(&self) -> *mut T {
        self.0
    }
}

fn pieces(shared: &Shared, all: Loop) {
    loop {
        let start = shared.next.fetch_add(all.grain, Ordering::Relaxed);
        if start >= all.count {
            return;
        }
        (all.work)(start..all.count.min(start + all.grain));
    }
}

fn worker(shared: &Shared) {
    let mut seen = 0;
    loop {
        let mut spins = 0;
        while shared.started.load(Ordering::Acquire) == seen && spins < SPINS {
            spins += 1;
            std::hint::spin_loop();
        }
        if shared.started.load(Ordering::Acquire) == seen {
            let mut turn = locked(&shared.turn);
            while *turn == seen {
                turn = shared.wake.wait(turn).unwrap();
            }
        }
        seen = shared.started.load(Ordering::Acquire);
        if shared.stop.load(Ordering::Acquire) {
            return;
        }
        let part = Part(shared);
        // Sound because the caller wrote this before `started`, and waits for `busy` before it writes again.
        if let Some(all) = unsafe { *shared.current.get() } {
            pieces(shared, all);
        }
        drop(part);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_index_once() {
        let pool = Pool::new(6);
        for round in 0..3_000 {
            let count = round % 300;
            let mut hits = vec![0u32; count];
            pool.slices(&mut hits, 1 + round % 7, |start, piece| {
                for (i, hit) in piece.iter_mut().enumerate() {
                    *hit += (start + i) as u32 + 1;
                }
            });
            assert!(hits.iter().enumerate().all(|(i, h)| *h == i as u32 + 1));
        }
    }

    #[test]
    fn a_loop_in_a_loop() {
        let pool = Pool::new(4);
        let total = AtomicUsize::new(0);
        pool.run(20, 1, &|outer| {
            pool.run(10, 3, &|inner| {
                total.fetch_add(outer.len() * inner.len(), Ordering::Relaxed);
            });
        });
        assert_eq!(total.load(Ordering::Relaxed), 200);
    }

    #[test]
    fn after_a_sleep_and_from_two_threads() {
        let pool = Pool::new(3);
        std::thread::sleep(std::time::Duration::from_millis(20));
        let total = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..2 {
                s.spawn(|| {
                    for _ in 0..500 {
                        pool.run(50, 5, &|r| {
                            total.fetch_add(r.len(), Ordering::Relaxed);
                        });
                    }
                });
            }
        });
        assert_eq!(total.load(Ordering::Relaxed), 50_000);
        Pool::new(1).run(3, 2, &|r| assert!(r.len() <= 2));
    }

    /// Only where a panic can be caught.
    #[cfg(all(not(feature = "rattle"), panic = "unwind"))]
    #[test]
    fn a_panic_waits_for_the_others() {
        for bad in [0, 7, 63] {
            let pool = Pool::new(4);
            let done = AtomicUsize::new(0);
            let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let own = vec![1usize; 64];
                pool.slices(&mut vec![0u8; 64], 1, |i, _| {
                    assert!(i != bad, "on purpose");
                    std::thread::sleep(std::time::Duration::from_micros(200));
                    done.fetch_add(own[i], Ordering::Relaxed);
                });
            }));
            assert!(caught.is_err());
            // Nobody is still at it, and the pool still works.
            let before = done.load(Ordering::Relaxed);
            std::thread::sleep(std::time::Duration::from_millis(3));
            assert_eq!(done.load(Ordering::Relaxed), before);
            let mut hits = vec![0u8; 100];
            pool.slices(&mut hits, 3, |_, some| some.iter_mut().for_each(|h| *h += 1));
            assert!(hits.iter().all(|h| *h == 1));
        }
    }
}
