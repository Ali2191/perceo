//! One V8 isolate with its contexts: the unit of isolation for an agent session.

use crate::engine::initialize;
use crate::error::JsError;
use crate::registry::Registration;
use crate::snapshot::Snapshot;

/// Names one context (one frame's global scope) inside a [`Session`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ContextId(u32);

/// A point-in-time view of an isolate's memory, as V8 accounts for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeapStats {
    /// Bytes of live and not-yet-collected JavaScript objects.
    pub used_heap_bytes: usize,
    /// Bytes V8 has reserved from the OS for the JavaScript heap.
    pub total_heap_bytes: usize,
    /// Bytes of the heap that are backed by physical memory.
    pub total_physical_bytes: usize,
    /// Bytes V8 allocated with malloc for this isolate (zones, tables).
    pub malloced_bytes: usize,
    /// Bytes held outside the heap on behalf of JavaScript objects (array buffers, strings).
    pub external_bytes: usize,
    /// Number of contexts V8 currently keeps alive in this isolate.
    pub native_contexts: usize,
}

/// One V8 isolate.
///
/// A session is used by one thread at a time. Every operation takes the
/// isolate's lock and enters the isolate for its duration, so any number of
/// sessions can live on one thread and be used and dropped in any order.
pub struct Session {
    // Fields drop in this order: context handles, then the isolate, and only
    // then the registration that says a session is alive.
    contexts: Vec<Option<v8::Global<v8::Context>>>,
    pub(crate) isolate: v8::SharedIsolate,
    _registration: Registration,
}

impl Session {
    /// Creates an isolate, from `snapshot` if one is given (otherwise from V8's
    /// built-in snapshot).
    ///
    /// If another thread is building a snapshot, this waits for it to finish.
    ///
    /// # Errors
    ///
    /// Returns [`JsError::SnapshotMismatch`] if sessions created from a
    /// different snapshot are alive: V8 shares one read-only heap per process,
    /// so all live sessions must agree on the snapshot.
    ///
    /// # Panics
    ///
    /// Panics if called while another session of this thread is in the middle
    /// of an operation (sessions are not re-entrant).
    pub fn new(snapshot: Option<Snapshot>) -> Result<Self, JsError> {
        initialize();
        let registration = Registration::new(snapshot)?;
        let mut params = v8::Isolate::create_params();
        if let Some(snapshot) = snapshot {
            params = params.snapshot_blob(v8::StartupData::from(snapshot.as_bytes()));
        }
        let owned = v8::Isolate::new(params);
        // SAFETY: the isolate was created on this thread a moment ago and nothing
        // is attached to it: no slots, no embedder data, no callbacks, no opened
        // `Global`. Its create params reference only the snapshot bytes, which are
        // `&'static [u8]`. So everything that travels with the isolate is `Send`.
        let shared = unsafe { owned.try_into_shared() };
        let isolate = match shared {
            Ok(isolate) => isolate,
            // Unreachable by construction: a fresh, plain isolate is on top of the
            // entered stack and has no weak handles, finalizers or cppgc heap.
            Err(err) => panic!("a new isolate could not be shared: {err:?}"),
        };
        Ok(Self {
            contexts: Vec::new(),
            isolate,
            _registration: registration,
        })
    }

    /// Creates a context: a fresh global scope for one frame.
    ///
    /// In a session created from a [`Snapshot`], the context starts with
    /// everything the bootstrap script set up.
    pub fn create_context(&mut self) -> ContextId {
        let mut locker = self.isolate.lock();
        let global = {
            v8::scope!(let scope, &mut *locker);
            let context = v8::Context::new(scope, v8::ContextOptions::default());
            v8::Global::new(scope, context)
        };
        drop(locker);
        let free_slot = self.contexts.iter().position(Option::is_none);
        let index = match free_slot {
            Some(index) => {
                self.contexts[index] = Some(global);
                index
            }
            None => {
                self.contexts.push(Some(global));
                self.contexts.len() - 1
            }
        };
        ContextId(u32::try_from(index).expect("fewer than 2^32 contexts per session"))
    }

    /// Destroys a context. Its objects become garbage for the next collection.
    ///
    /// # Errors
    ///
    /// Returns [`JsError::UnknownContext`] if `id` is not a live context.
    pub fn destroy_context(&mut self, id: ContextId) -> Result<(), JsError> {
        let slot = self.contexts.get_mut(id.0 as usize).ok_or(JsError::UnknownContext)?;
        let global = slot.take().ok_or(JsError::UnknownContext)?;
        // Drop the handle under the lock so V8 releases it now, not at the next lock.
        let locker = self.isolate.lock();
        drop(global);
        drop(locker);
        Ok(())
    }

    /// Number of live contexts in this session.
    pub fn context_count(&self) -> usize {
        self.contexts.iter().flatten().count()
    }

    /// Compiles and runs `source` as a classic script in the given context and
    /// returns the completion value converted to a string.
    ///
    /// The script runs to completion on the calling thread. There is no time or
    /// memory limit yet, so only run trusted scripts through this for now.
    ///
    /// # Errors
    ///
    /// Returns an error if the context does not exist, the script does not
    /// compile, or it throws.
    pub fn eval(&mut self, id: ContextId, source: &str) -> Result<String, JsError> {
        let global = self
            .contexts
            .get(id.0 as usize)
            .and_then(Option::as_ref)
            .ok_or(JsError::UnknownContext)?;
        let mut locker = self.isolate.lock();
        v8::scope!(let scope, &mut *locker);
        let context = v8::Local::new(scope, global);
        let scope = &mut v8::ContextScope::new(scope, context);
        run_script(scope, source)
    }

    /// V8's own accounting of this isolate's memory.
    pub fn heap_stats(&mut self) -> HeapStats {
        let mut locker = self.isolate.lock();
        let stats = locker.get_heap_statistics();
        HeapStats {
            used_heap_bytes: stats.used_heap_size(),
            total_heap_bytes: stats.total_heap_size(),
            total_physical_bytes: stats.total_physical_size(),
            malloced_bytes: stats.malloced_memory(),
            external_bytes: stats.external_memory(),
            native_contexts: stats.number_of_native_contexts(),
        }
    }

    /// Asks V8 for a full garbage collection and to return free memory to the OS.
    /// Meant for sessions that are about to sit idle.
    pub fn collect_garbage(&mut self) {
        let mut locker = self.isolate.lock();
        locker.low_memory_notification();
    }

    /// Takes and releases the isolate's lock without doing anything else.
    /// This is the fixed cost every other operation pays; it exists to be measured.
    pub fn touch(&mut self) {
        drop(self.isolate.lock());
    }
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("contexts", &self.context_count())
            .finish_non_exhaustive()
    }
}

/// Compiles and runs `source` in the scope's current context; returns the
/// completion value as a string.
pub(crate) fn run_script(scope: &mut v8::PinScope<'_, '_>, source: &str) -> Result<String, JsError> {
    v8::tc_scope!(let tc, scope);
    let Some(code) = v8::String::new(tc, source) else {
        return Err(JsError::SourceTooLarge { bytes: source.len() });
    };
    let Some(script) = v8::Script::compile(tc, code, None) else {
        return Err(JsError::Compile {
            message: caught_message(tc),
        });
    };
    let Some(value) = script.run(tc) else {
        return Err(JsError::Exception {
            message: caught_message(tc),
        });
    };
    match value.to_string(tc) {
        Some(text) => Ok(text.to_rust_string_lossy(tc)),
        // Converting the result can itself throw (a throwing `toString`).
        None => Err(JsError::Exception {
            message: caught_message(tc),
        }),
    }
}

/// The message of the exception a `TryCatch` holds, or a fixed text if V8 has none.
fn caught_message(tc: &mut v8::PinnedRef<'_, v8::TryCatch<'_, '_, v8::HandleScope<'_>>>) -> String {
    match tc.message() {
        Some(message) => message.get(tc).to_rust_string_lossy(tc),
        None => String::from("script was terminated"),
    }
}
