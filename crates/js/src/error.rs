//! Errors reported by the JavaScript engine layer.

/// Why a script could not be compiled or run, or a snapshot could not be built.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JsError {
    /// The source text is longer than V8's maximum string length.
    #[error("script source is too large for V8 ({bytes} bytes)")]
    SourceTooLarge {
        /// Size of the rejected source in bytes.
        bytes: usize,
    },
    /// The script did not compile.
    #[error("compile error: {message}")]
    Compile {
        /// V8's message, for example `Uncaught SyntaxError: Unexpected token ')'`.
        message: String,
    },
    /// The script threw an exception that nothing caught.
    #[error("uncaught exception: {message}")]
    Exception {
        /// V8's message, for example `Uncaught Error: boom`.
        message: String,
    },
    /// The context id does not name a live context of this session.
    #[error("no such context in this session")]
    UnknownContext,
    /// A snapshot cannot be built while sessions exist: V8 shares one read-only
    /// heap per process, and building a snapshot replaces it.
    #[error("a snapshot cannot be built while {live_sessions} session(s) are alive")]
    SessionsAlive {
        /// Number of sessions alive when the build was attempted.
        live_sessions: usize,
    },
    /// All sessions alive at the same time must come from the same snapshot.
    #[error("{live_sessions} live session(s) were created from a different snapshot")]
    SnapshotMismatch {
        /// Number of sessions alive that use the other snapshot.
        live_sessions: usize,
    },
    /// V8 refused to serialize the heap into a startup snapshot.
    #[error("V8 could not create a startup snapshot")]
    SnapshotFailed,
}
