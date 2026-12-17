//! V8 embedding for the agent browser.
//!
//! The pieces, from the outside in:
//!
//! * [`initialize`] starts V8 once per process. Call it before spawning the
//!   threads that will run JavaScript (see its documentation for why).
//! * [`Snapshot`] is a V8 startup snapshot: a heap image with a context that
//!   already ran the bootstrap script. Creating an isolate or a context from
//!   it skips parsing and running that script.
//! * [`Session`] is one V8 isolate: the unit of isolation for one agent
//!   session. It owns any number of contexts, one per frame.
//! * [`SessionPool`] keeps sessions created ahead of time, so that starting an
//!   agent session costs a pop from a vector instead of an isolate creation.
//!
//! One rule spans all of them, because V8 shares one read-only heap per
//! process: **the sessions alive at any one time must come from the same
//! snapshot, and a snapshot can only be built while no session is alive.**
//! In the product the snapshot is built once, before any session exists, so the
//! rule is never felt; the API returns an error where it would be broken.
//!
//! What this crate does not do yet: DOM bindings, modules, an event loop,
//! timers, the code cache or resource limits. Scripts run to completion on the
//! calling thread.

mod bindings;
mod engine;
mod error;
mod import_map;
mod modules;
mod page;
mod pool;
mod realm;
mod registry;
mod session;
mod snapshot;

pub use engine::{initialize, initialize_for_tests, pointer_compression, v8_version};
pub use error::JsError;
pub use page::{EventTarget, Interrupter, Key, NextTimer, Page, PageOptions};
pub use pool::SessionPool;
pub use realm::{ConsoleMessage, HostRequest, HostResponse, ImportRequest, ReadyState, TimerKind};
pub use session::{ContextId, HeapStats, Session};
pub use snapshot::Snapshot;
