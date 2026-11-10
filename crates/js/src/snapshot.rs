//! Startup snapshots: a V8 heap image that already contains our bootstrap state.

use crate::engine::initialize;
use crate::error::JsError;
use crate::registry::BuildPermit;
use crate::session::run_script;

/// A V8 startup snapshot whose default context has already run a bootstrap script.
///
/// The bytes live for the rest of the process: every isolate created from the
/// snapshot keeps pointing into them, so they are shared, never copied, and
/// never freed. A snapshot is therefore cheap to copy and to hand to any thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snapshot {
    bytes: &'static [u8],
}

impl Snapshot {
    /// Runs `bootstrap` in a fresh context and serializes the resulting heap.
    ///
    /// The returned snapshot's bytes are allocated once and deliberately never
    /// freed (see the type documentation). Build a snapshot once per process,
    /// not once per page.
    ///
    /// Builds are exclusive: this fails while any [`crate::Session`] is alive
    /// and makes session creation on other threads wait until it returns.
    ///
    /// # Errors
    ///
    /// Returns [`JsError::SessionsAlive`] if a session exists, the script's
    /// error if `bootstrap` does not compile or throws, and
    /// [`JsError::SnapshotFailed`] if V8 cannot serialize the heap.
    pub fn build(bootstrap: &str) -> Result<Self, JsError> {
        initialize();
        // Held until the blob exists: no session may be created during the build.
        let _permit = BuildPermit::acquire()?;
        let mut creator = v8::Isolate::snapshot_creator(None, None);
        let bootstrapped = {
            v8::scope!(let scope, &mut creator);
            let context = v8::Context::new(scope, v8::ContextOptions::default());
            let scope = &mut v8::ContextScope::new(scope, context);
            let outcome = run_script(scope, bootstrap).map(|_| ());
            // The default context must be set even when the bootstrap failed:
            // V8 requires it before a snapshot creator can be torn down.
            scope.set_default_context(context);
            outcome
        };
        // `Keep` stores the bytecode compiled for the bootstrap, so functions it
        // defined need no lazy compilation the first time a page calls them.
        let blob = creator.create_blob(v8::FunctionCodeHandling::Keep);
        bootstrapped?;
        let blob = blob.ok_or(JsError::SnapshotFailed)?;
        Ok(Self {
            bytes: Box::leak(blob.to_vec().into_boxed_slice()),
        })
    }

    /// Wraps snapshot bytes that are compiled into the binary or otherwise live forever.
    ///
    /// The bytes must have been produced by [`Snapshot::build`] with the same V8
    /// version and build flags; V8 verifies a version and flags checksum when an
    /// isolate is created from them and aborts the process on a mismatch.
    pub const fn from_static(bytes: &'static [u8]) -> Self {
        Self { bytes }
    }

    /// The serialized heap.
    pub const fn as_bytes(&self) -> &'static [u8] {
        self.bytes
    }

    /// Size of the serialized heap in bytes.
    pub const fn len(&self) -> usize {
        self.bytes.len()
    }

    /// True if the snapshot holds no bytes (never the case for a built snapshot).
    pub const fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
}
