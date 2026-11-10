# Lessons (this project)

Problem, root cause, fix, how to spot it next time. Newest first. General
tool and OS lessons live in `~/.claude/LESSONS.md`.

- **`cargo test -p ab-js` crashed in about one run in three (exit 138, SIGBUS, or a libc++ "vector[] index
  out of bounds" abort); it passed every time when run alone or with `--test-threads=1`.**
  Root cause: V8 keeps one read-only heap per process, laid out by the snapshot the live isolates came
  from. Tests on parallel threads built different snapshots and created isolates from them at the same
  time; an isolate created from one snapshot then indexed a read-only page table set up for another
  (backtrace: `Isolate::New` > `SharedHeapDeserializer::DeserializeStringTable` > `ReadReadOnlyHeapRef`).
  A release build of V8 does not check this. Fix: `crates/js/src/registry.rs` counts live sessions and
  their snapshot; `Snapshot::build` fails while sessions exist and blocks session creation while it runs;
  `Session::new` fails if live sessions use another snapshot. Tests that build snapshots take an
  exclusive lock. Result: 0 failures in 150 parallel runs (before: 23 of 80; 80 of 80 with only the three
  snapshot-building tests). Spot it: a V8 crash that depends on test order or thread count; get the
  backtrace with `lldb -b -o run -k "bt 45" -k quit -- <test binary>`. Found only because the work was
  re-run from a fresh clone before calling it done. (2026-11-10, S1)

- **Obscura's own benchmark suite reported a 3.0 s median on its obstacle course (published: about 44 ms).**
  Root cause: the suite (pinned commit `2d7bc30`, 2026-10-04) passes `--wait 3` to every `obscura fetch`. In
  the version it was written for that was an upper bound; since Obscura v0.2.6 an explicit `--wait` is a
  fixed delay. Fix: `bench/harness/suite_shim.py` drops the flag for the headline numbers ("adaptive"
  mode, Obscura's default settle) and records one pass with the flag kept. Spot it: every stage takes
  3.02 to 3.08 s regardless of content. (2026-11-10, S1)

- **The v8 crate's build failed with `Decompression error Err(Buf)`.**
  Root cause: its build script downloads a 40 MB prebuilt library from GitHub releases without resume;
  on a slow link the transfer was cut and the truncated file was unpacked. Fix: download the archive with
  `curl --continue-at -` until its sha256 matches the release's published digest, and place it in
  `~/.cargo/.rusty_v8/` under the name the build script looks for (it prints the name:
  `v152_2_0_librusty_v8_release_aarch64_apple_darwin_a_gz`). Spot it: the error appears right after
  "Downloading ... Done." in the build output. (2026-11-10, S1)

- **`cargo test` would crash on some Linux machines the first time a test ran JavaScript.**
  Root cause: V8 protects parts of its memory with a CPU feature (memory protection keys) that a thread
  only inherits if it was created after `V8::initialize`. A test harness creates its threads first.
  Fix: tests call `ab_js::initialize_for_tests()`, which starts V8 without that protection; production
  code must call `ab_js::initialize()` on the main thread before spawning shard threads. Not reproduced
  here (Apple Silicon has no such keys); the rule comes from the v8 crate's documentation. Spot it:
  `SIGSEGV` with `si_code == SEGV_PKUERR` on x86-64 Linux only. (2026-11-10, S1)
