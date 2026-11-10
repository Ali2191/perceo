//! A pool of sessions created ahead of time.

use crate::session::Session;
use crate::snapshot::Snapshot;

/// Keeps up to `capacity` sessions ready, so that starting an agent session
/// does not wait for an isolate to be created.
///
/// A pool belongs to one core's shard: fill it while the shard is idle, take
/// from it when a session starts. Sessions are never returned to the pool: a
/// used isolate has seen page content, and handing it to another agent would
/// break isolation.
#[derive(Debug)]
pub struct SessionPool {
    snapshot: Option<Snapshot>,
    capacity: usize,
    ready: Vec<Session>,
}

impl SessionPool {
    /// Creates an empty pool. Call [`SessionPool::fill`] to warm it.
    pub fn new(snapshot: Option<Snapshot>, capacity: usize) -> Self {
        Self {
            snapshot,
            capacity,
            ready: Vec::with_capacity(capacity),
        }
    }

    /// Creates sessions until the pool holds `capacity` of them; returns how many it created.
    pub fn fill(&mut self) -> usize {
        let missing = self.capacity.saturating_sub(self.ready.len());
        for _ in 0..missing {
            self.ready.push(Session::new(self.snapshot));
        }
        missing
    }

    /// Hands out a ready session, or creates one on the spot if the pool is empty.
    pub fn take(&mut self) -> Session {
        self.ready.pop().unwrap_or_else(|| Session::new(self.snapshot))
    }

    /// Number of sessions ready to be taken.
    pub fn ready(&self) -> usize {
        self.ready.len()
    }

    /// The number of sessions [`SessionPool::fill`] tops the pool up to.
    pub fn capacity(&self) -> usize {
        self.capacity
    }
}
