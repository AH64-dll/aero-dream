//! Work that takes too long for a picture and is done once, on a thread of its own.
use std::sync::mpsc::{channel, Receiver, TryRecvError};

/// Nothing at first, then busy, then done for good, also if it failed.
pub(crate) struct Beside<T> {
    from: Option<Receiver<T>>,
    pub is_busy: bool,
}

impl<T> Default for Beside<T> {
    fn default() -> Self {
        Self { from: None, is_busy: false }
    }
}

impl<T: Send + 'static> Beside<T> {
    /// Starts it the first time, and gives what came out once. With `waits` that is now.
    pub fn get<W: FnOnce() -> T + Send + 'static>(&mut self, waits: bool, work: impl FnOnce() -> W) -> Option<T> {
        if self.from.is_none() {
            let (to, from) = channel();
            let work = work();
            std::thread::spawn(move || {
                let _ = to.send(work());
            });
            (self.from, self.is_busy) = (Some(from), true);
        }
        if !self.is_busy {
            return None;
        }
        let from = self.from.as_ref()?;
        let out = if waits { from.recv().map_err(|_| TryRecvError::Disconnected) } else { from.try_recv() };
        self.is_busy = matches!(out, Err(TryRecvError::Empty));
        out.ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn works_once_and_never_waits_unless_asked() {
        let (go, gate) = channel::<()>();
        let mut one = Beside::default();
        assert_eq!(one.get(false, || move || gate.recv().map(|_| 7)), None);
        assert!(one.is_busy);
        go.send(()).unwrap();
        assert_eq!(one.get(true, || || Ok(8)), Some(Ok(7)));
        assert!(!one.is_busy);
        assert_eq!(one.get(true, || || Ok(9)), None);
    }
}
