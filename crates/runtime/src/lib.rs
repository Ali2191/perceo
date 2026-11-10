//! Shard runtime. **Status: not implemented; this crate is empty.**
//!
//! Planned scope: one single-threaded tokio runtime per core, each owning its
//! sessions, connection pools and warm isolate pool; the event loop that runs
//! page tasks; the ready detector; virtual time; hibernation and replay.
