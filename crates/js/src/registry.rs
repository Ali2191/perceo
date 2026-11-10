//! The process-wide rule about which isolates may exist at the same time.
//!
//! V8 keeps one read-only heap per process and every isolate points into it.
//! That heap is laid out by the snapshot the first live isolate came from, so:
//!
//! * all isolates alive at one time must come from the same snapshot, and
//! * a snapshot must not be built while any isolate is alive.
//!
//! Breaking the rule is not an error V8 reports. A release build crashes
//! inside `Isolate::New` (an out-of-bounds read of the read-only page table),
//! or corrupts memory quietly. This module turns it into an ordinary error.

use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::error::JsError;
use crate::snapshot::Snapshot;

/// Identity of the snapshot a session was created from: the address and length
/// of its bytes, or `None` for V8's built-in snapshot.
type SnapshotKey = Option<(usize, usize)>;

fn key_of(snapshot: Option<Snapshot>) -> SnapshotKey {
    snapshot.map(|snapshot| {
        let bytes = snapshot.as_bytes();
        (bytes.as_ptr() as usize, bytes.len())
    })
}

struct Registry {
    live_sessions: usize,
    /// The snapshot of the live sessions; meaningful only while `live_sessions > 0`.
    key: SnapshotKey,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    live_sessions: 0,
    key: None,
});

fn lock() -> MutexGuard<'static, Registry> {
    // The registry is two plain fields that are updated in single statements,
    // so it is consistent even if a thread panicked while holding the lock.
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Proof that a session is counted in the registry. Dropping it removes the count.
#[derive(Debug)]
pub(crate) struct Registration(());

impl Registration {
    /// Counts a new session created from `snapshot`.
    ///
    /// Blocks while a snapshot is being built. Fails if sessions from a
    /// different snapshot are alive.
    pub(crate) fn new(snapshot: Option<Snapshot>) -> Result<Self, JsError> {
        let key = key_of(snapshot);
        let mut registry = lock();
        if registry.live_sessions > 0 && registry.key != key {
            return Err(JsError::SnapshotMismatch {
                live_sessions: registry.live_sessions,
            });
        }
        registry.key = key;
        registry.live_sessions += 1;
        Ok(Self(()))
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        lock().live_sessions -= 1;
    }
}

/// Exclusive access for building a snapshot: held for the whole build, so no
/// session can be created meanwhile.
pub(crate) struct BuildPermit {
    _registry: MutexGuard<'static, Registry>,
}

impl BuildPermit {
    /// Fails if any session is alive; otherwise blocks session creation until dropped.
    pub(crate) fn acquire() -> Result<Self, JsError> {
        let registry = lock();
        if registry.live_sessions > 0 {
            return Err(JsError::SessionsAlive {
                live_sessions: registry.live_sessions,
            });
        }
        Ok(Self { _registry: registry })
    }
}
