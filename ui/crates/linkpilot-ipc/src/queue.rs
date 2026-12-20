//! A small client-side write queue for serialising mutations.
//!
//! The backend handles requests concurrently, but several UI mutations
//! (settings saves, routing saves, appearance saves) read-modify-write the
//! persisted document. Sending them one at a time, and coalescing queued
//! saves for the same key so the newest draft wins, keeps writes ordered
//! without blocking the UI thread.

use std::collections::VecDeque;

/// Serialises write operations identified by a string key.
#[derive(Debug, Default)]
pub struct WriteQueue {
    inflight: Option<String>,
    pending: VecDeque<String>,
}

impl WriteQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// Submits `key`. Returns `Some(key)` when the caller should start it now
    /// (the queue was idle); otherwise the key is queued and `None` is
    /// returned. A repeated key replaces its queued position (coalescing), so
    /// the latest draft is sent once the current write finishes.
    pub fn submit(&mut self, key: impl Into<String>) -> Option<String> {
        let key = key.into();
        if self.inflight.is_none() {
            self.inflight = Some(key.clone());
            return Some(key);
        }
        if let Some(index) = self.pending.iter().position(|entry| entry == &key) {
            self.pending.remove(index);
        }
        self.pending.push_back(key);
        None
    }

    /// Marks the current write finished and returns the next key to start.
    pub fn complete(&mut self) -> Option<String> {
        self.inflight = self.pending.pop_front();
        self.inflight.clone()
    }

    /// Drops the current write and all queued writes (backend restart/exit).
    pub fn clear(&mut self) {
        self.inflight = None;
        self.pending.clear();
    }

    pub fn inflight(&self) -> Option<&str> {
        self.inflight.as_deref()
    }

    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    pub fn is_busy(&self) -> bool {
        self.inflight.is_some()
    }

    pub fn contains_pending(&self, key: &str) -> bool {
        self.pending.iter().any(|entry| entry == key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialises_and_pops_in_order() {
        let mut queue = WriteQueue::new();
        assert_eq!(queue.submit("settings"), Some("settings".into()));
        assert!(queue.is_busy());
        assert_eq!(queue.submit("routing"), None);
        assert_eq!(queue.submit("appearance"), None);
        assert_eq!(queue.pending(), 2);
        assert_eq!(queue.complete(), Some("routing".into()));
        assert_eq!(queue.complete(), Some("appearance".into()));
        assert_eq!(queue.complete(), None);
        assert!(!queue.is_busy());
    }

    #[test]
    fn coalesces_duplicate_queued_keys() {
        let mut queue = WriteQueue::new();
        queue.submit("appearance");
        queue.submit("settings");
        queue.submit("settings");
        assert_eq!(queue.pending(), 1);
        assert_eq!(queue.complete(), Some("settings".into()));
        assert_eq!(queue.complete(), None);
        // A new draft for the key currently in flight is queued behind it and
        // runs after the in-flight write completes.
        queue.submit("appearance");
        assert_eq!(queue.submit("appearance"), None);
        assert_eq!(queue.complete(), Some("appearance".into()));
    }

    #[test]
    fn clear_resets_everything() {
        let mut queue = WriteQueue::new();
        queue.submit("settings");
        queue.submit("routing");
        queue.clear();
        assert!(!queue.is_busy());
        assert_eq!(queue.pending(), 0);
        assert_eq!(queue.submit("settings"), Some("settings".into()));
    }
}
