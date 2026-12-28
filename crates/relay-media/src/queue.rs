use crate::{MediaError, Result};
use std::{
    collections::VecDeque,
    sync::{Condvar, Mutex},
    time::Duration,
};

/// A bounded queue that evicts the oldest item on overflow. Use only before encoding.
pub struct LatestQueue<T> {
    capacity: usize,
    state: Mutex<State<T>>,
    ready: Condvar,
}

struct State<T> {
    items: VecDeque<T>,
    closed: bool,
}

impl<T> LatestQueue<T> {
    pub fn new(capacity: usize) -> Result<Self> {
        if capacity == 0 {
            return Err(MediaError::InvalidConfig(
                "queue capacity must be positive".into(),
            ));
        }
        Ok(Self {
            capacity,
            state: Mutex::new(State {
                items: VecDeque::new(),
                closed: false,
            }),
            ready: Condvar::new(),
        })
    }

    /// Returns true if an older item was evicted.
    pub fn push(&self, item: T) -> Result<bool> {
        let mut state = self.state.lock().expect("queue mutex poisoned");
        if state.closed {
            return Err(MediaError::Closed);
        }
        let dropped = state.items.len() == self.capacity;
        if dropped {
            state.items.pop_front();
        }
        state.items.push_back(item);
        self.ready.notify_one();
        Ok(dropped)
    }

    /// Reject new items on overflow. Use for dependent compressed frames.
    pub fn try_push(&self, item: T) -> Result<()> {
        let mut state = self.state.lock().expect("queue mutex poisoned");
        if state.closed {
            return Err(MediaError::Closed);
        }
        if state.items.len() == self.capacity {
            return Err(MediaError::Backpressure);
        }
        state.items.push_back(item);
        self.ready.notify_one();
        Ok(())
    }

    /// Waits until an item arrives or the closed queue has been drained.
    pub fn pop(&self) -> Option<T> {
        let mut state = self.state.lock().expect("queue mutex poisoned");
        loop {
            if let Some(item) = state.items.pop_front() {
                return Some(item);
            }
            if state.closed {
                return None;
            }
            state = self.ready.wait(state).expect("queue mutex poisoned");
        }
    }

    /// Wait for an item until the timeout or closure. Queued items are drained
    /// after closure, just as with pop.
    pub fn pop_timeout(&self, timeout: Duration) -> Option<T> {
        let state = self.state.lock().expect("queue mutex poisoned");
        let (mut state, _) = self
            .ready
            .wait_timeout_while(state, timeout, |state| {
                state.items.is_empty() && !state.closed
            })
            .expect("queue mutex poisoned");
        state.items.pop_front()
    }

    /// Stop accepting input and drain items already queued.
    pub fn close(&self) {
        let mut state = self.state.lock().expect("queue mutex poisoned");
        state.closed = true;
        self.ready.notify_all();
    }

    /// Stop immediately and discard queued items.
    pub fn abort(&self) {
        let mut state = self.state.lock().expect("queue mutex poisoned");
        state.closed = true;
        state.items.clear();
        self.ready.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drops_oldest_and_closes() {
        assert!(LatestQueue::<u8>::new(0).is_err());
        let queue = LatestQueue::new(2).unwrap();
        assert!(!queue.push(1).unwrap());
        queue.push(2).unwrap();
        assert!(queue.push(3).unwrap());
        queue.close();
        assert!(queue.push(4).is_err());
        assert_eq!(queue.pop(), Some(2));
        assert_eq!(queue.pop(), Some(3));
        assert_eq!(queue.pop(), None);
    }

    #[test]
    fn abort_wakes_and_discards() {
        let queue = LatestQueue::new(1).unwrap();
        queue.push(1).unwrap();
        queue.abort();
        assert_eq!(queue.pop(), None);
    }

    #[test]
    fn timed_pop_drains_latest_and_observes_close() {
        let queue = LatestQueue::new(1).unwrap();
        assert_eq!(queue.pop_timeout(Duration::ZERO), None);
        queue.push(1).unwrap();
        assert!(queue.push(2).unwrap());
        queue.close();
        assert_eq!(queue.pop_timeout(Duration::ZERO), Some(2));
        assert_eq!(queue.pop_timeout(Duration::from_secs(60)), None);
    }

    #[test]
    fn compressed_input_is_never_evicted() {
        let queue = LatestQueue::new(1).unwrap();
        queue.try_push(1).unwrap();
        assert!(matches!(queue.try_push(2), Err(MediaError::Backpressure)));
        assert_eq!(queue.pop(), Some(1));
    }
}
