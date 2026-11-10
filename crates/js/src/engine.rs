//! Process-wide V8 start-up.

use std::sync::Once;

static INITIALIZE: Once = Once::new();

/// Starts V8 for this process. Safe to call any number of times, from any thread.
///
/// Call it on the main thread **before spawning the threads that will run
/// JavaScript**. On hardware with memory protection keys V8 guards its pointer
/// tables with a key that a thread inherits only when it is created; a thread
/// that already existed when V8 was initialized faults the first time it runs
/// a script (see `v8::V8::initialize`).
///
/// V8 is never shut down: it cannot be started again in the same process, and
/// the operating system reclaims everything at exit.
pub fn initialize() {
    start(Platform::Protected);
}

/// Starts V8 with thread-isolated allocations turned off. **For test binaries only.**
///
/// A test harness creates its threads before any test can call [`initialize`],
/// which is exactly the situation the protected platform cannot support (see
/// [`initialize`]). This variant gives up that hardening so tests can run on
/// such threads. It has no effect if V8 is already running.
pub fn initialize_for_tests() {
    start(Platform::Unprotected);
}

enum Platform {
    Protected,
    Unprotected,
}

fn start(platform: Platform) {
    INITIALIZE.call_once(|| {
        // 0 worker threads means "one per core": V8 uses them for concurrent
        // garbage collection and background compilation.
        let platform = match platform {
            Platform::Protected => v8::new_default_platform(0, false),
            Platform::Unprotected => v8::new_unprotected_default_platform(0, false),
        };
        v8::V8::initialize_platform(platform.make_shared());
        v8::V8::initialize();
    });
}

/// Version of the V8 engine this crate is linked against, for example `15.2.33`.
pub fn v8_version() -> &'static str {
    v8::V8::get_version()
}

/// True if this build of V8 uses pointer compression (the `pointer-compression` feature).
pub const fn pointer_compression() -> bool {
    cfg!(feature = "pointer-compression")
}
