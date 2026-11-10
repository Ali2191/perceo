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
    /// V8 refused to serialize the heap into a startup snapshot.
    #[error("V8 could not create a startup snapshot")]
    SnapshotFailed,
}
