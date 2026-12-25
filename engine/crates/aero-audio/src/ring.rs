//! Lock-free, allocation-free single-producer single-consumer ring buffer for audio thread messaging.
use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct Inner<T> {
    mask: usize,
    buf: Box<[UnsafeCell<MaybeUninit<T>>]>,
    head: AtomicUsize,
    tail: AtomicUsize,
}

// Sound because only the producer writes `buf[head]` and only the consumer reads `buf[tail]`,
// synchronized via Acquire/Release on `head` and `tail`.
unsafe impl<T: Send> Sync for Inner<T> {}
unsafe impl<T: Send> Send for Inner<T> {}

impl<T> Drop for Inner<T> {
    fn drop(&mut self) {
        let mut tail = *self.tail.get_mut();
        let head = *self.head.get_mut();
        while tail != head {
            let slot = tail & self.mask;
            // Sound because every index in [tail, head) holds an initialized `T`.
            unsafe { self.buf[slot].get_mut().assume_init_drop() };
            tail = tail.wrapping_add(1);
        }
    }
}

/// Producer endpoint; only one thread may own it.
pub struct SpscProducer<T> {
    inner: Arc<Inner<T>>,
}

/// Consumer endpoint; only one thread may own it.
pub struct SpscConsumer<T> {
    inner: Arc<Inner<T>>,
}

/// Creates a bounded SPSC ring buffer. Capacity rounds up to a power of two (minimum 2).
pub fn spsc_ring<T: Send>(min_capacity: usize) -> (SpscProducer<T>, SpscConsumer<T>) {
    let cap = min_capacity.max(2).next_power_of_two();
    let mut vec = Vec::with_capacity(cap);
    for _ in 0..cap {
        vec.push(UnsafeCell::new(MaybeUninit::uninit()));
    }
    let inner = Arc::new(Inner {
        mask: cap - 1,
        buf: vec.into_boxed_slice(),
        head: AtomicUsize::new(0),
        tail: AtomicUsize::new(0),
    });
    (SpscProducer { inner: inner.clone() }, SpscConsumer { inner })
}

impl<T: Send> SpscProducer<T> {
    pub fn capacity(&self) -> usize {
        self.inner.mask + 1
    }

    /// Pushes `value` without blocking or allocating; returns `Err(value)` when full.
    pub fn push(&mut self, value: T) -> Result<(), T> {
        let head = self.inner.head.load(Ordering::Relaxed);
        let tail = self.inner.tail.load(Ordering::Acquire);
        if head.wrapping_sub(tail) > self.inner.mask {
            return Err(value);
        }
        let slot = head & self.inner.mask;
        // Sound because `slot` is outside [tail, head) so the consumer cannot touch it.
        unsafe { (*self.inner.buf[slot].get()).write(value) };
        self.inner.head.store(head.wrapping_add(1), Ordering::Release);
        Ok(())
    }

    pub fn is_full(&self) -> bool {
        let head = self.inner.head.load(Ordering::Relaxed);
        let tail = self.inner.tail.load(Ordering::Acquire);
        head.wrapping_sub(tail) > self.inner.mask
    }
}

impl<T: Send> SpscConsumer<T> {
    pub fn capacity(&self) -> usize {
        self.inner.mask + 1
    }

    /// Pops the oldest item without blocking or allocating; returns `None` when empty.
    pub fn pop(&mut self) -> Option<T> {
        let tail = self.inner.tail.load(Ordering::Relaxed);
        let head = self.inner.head.load(Ordering::Acquire);
        if tail == head {
            return None;
        }
        let slot = tail & self.inner.mask;
        // Sound because `slot` is inside [tail, head) so the producer cannot overwrite it.
        let value = unsafe { (*self.inner.buf[slot].get()).assume_init_read() };
        self.inner.tail.store(tail.wrapping_add(1), Ordering::Release);
        Some(value)
    }

    pub fn is_empty(&self) -> bool {
        self.inner.tail.load(Ordering::Relaxed) == self.inner.head.load(Ordering::Acquire)
    }
}
