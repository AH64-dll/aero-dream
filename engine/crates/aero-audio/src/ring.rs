//! Lock-free single-producer single-consumer bounded ring buffer (`Acquire`/`Release` ordering).
use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct RingInner<T> {
    mask: usize,
    head: AtomicUsize, // written by consumer
    tail: AtomicUsize, // written by producer
    slots: Box<[UnsafeCell<MaybeUninit<T>>]>,
}

// Safety: `SpscProducer` owns exclusive write access to slot indices at `tail` while
// `SpscConsumer` owns exclusive read/drop access to slot indices at `head`, synchronized
// via Acquire/Release on `head` and `tail`. `T: Send` permits moving across threads.
unsafe impl<T: Send> Sync for RingInner<T> {}
unsafe impl<T: Send> Send for RingInner<T> {}

impl<T> Drop for RingInner<T> {
    fn drop(&mut self) {
        let mut h = *self.head.get_mut();
        let t = *self.tail.get_mut();
        while h != t {
            let idx = h & self.mask;
            // Safety: slots in [h, t) were initialized by producer and not yet popped.
            unsafe { (*self.slots[idx].get()).assume_init_drop() };
            h = h.wrapping_add(1);
        }
    }
}

/// Producer endpoint of a bounded SPSC ring buffer.
pub struct SpscProducer<T: Send> {
    inner: Arc<RingInner<T>>,
    cached_head: usize,
}

/// Consumer endpoint of a bounded SPSC ring buffer.
pub struct SpscConsumer<T: Send> {
    inner: Arc<RingInner<T>>,
    cached_tail: usize,
}

/// Creates a bounded lock-free SPSC ring holding at least `min_capacity` items.
/// Capacity rounds up to the next power of two (minimum 2).
pub fn spsc_ring<T: Send>(min_capacity: usize) -> (SpscProducer<T>, SpscConsumer<T>) {
    let cap = min_capacity.max(2).next_power_of_two();
    let mut vec = Vec::with_capacity(cap);
    for _ in 0..cap {
        vec.push(UnsafeCell::new(MaybeUninit::uninit()));
    }
    let inner = Arc::new(RingInner {
        mask: cap - 1,
        head: AtomicUsize::new(0),
        tail: AtomicUsize::new(0),
        slots: vec.into_boxed_slice(),
    });
    let tx = SpscProducer { inner: Arc::clone(&inner), cached_head: 0 };
    let rx = SpscConsumer { inner, cached_tail: 0 };
    (tx, rx)
}

impl<T: Send> SpscProducer<T> {
    /// Returns the total slot capacity.
    pub fn capacity(&self) -> usize {
        self.inner.mask + 1
    }

    /// Pushes `value` without blocking. Returns `Err(value)` when the ring is full.
    pub fn push(&mut self, value: T) -> Result<(), T> {
        let cap = self.inner.mask + 1;
        let tail = self.inner.tail.load(Ordering::Relaxed);
        if tail.wrapping_sub(self.cached_head) == cap {
            self.cached_head = self.inner.head.load(Ordering::Acquire);
            if tail.wrapping_sub(self.cached_head) == cap {
                return Err(value);
            }
        }
        let idx = tail & self.inner.mask;
        // Safety: slot `idx` is free because `tail - head < cap`.
        unsafe { (*self.inner.slots[idx].get()).write(value) };
        self.inner.tail.store(tail.wrapping_add(1), Ordering::Release);
        Ok(())
    }
}

impl<T: Send> SpscConsumer<T> {
    /// Pops the oldest item without blocking, or returns `None` if empty.
    pub fn pop(&mut self) -> Option<T> {
        let head = self.inner.head.load(Ordering::Relaxed);
        if head == self.cached_tail {
            self.cached_tail = self.inner.tail.load(Ordering::Acquire);
            if head == self.cached_tail {
                return None;
            }
        }
        let idx = head & self.inner.mask;
        // Safety: slot `idx` was written and released by the producer before `tail` advanced.
        let val = unsafe { (*self.inner.slots[idx].get()).assume_init_read() };
        self.inner.head.store(head.wrapping_add(1), Ordering::Release);
        Some(val)
    }
}
