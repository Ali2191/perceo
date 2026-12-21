# Lessons (this project)

Problem, root cause, fix, how to spot it next time. Newest first. Lessons
about tools and operating systems in general are kept outside this repository.

- **Perceo timed out connecting to sites that curl reached at the same moment.** The network
  loses some connection attempts per flow (one source port to one address: about 1 in 6 that
  evening); the dialler tried a site's addresses one at a time, each for the whole 10 s, so one
  lost attempt cost the whole load. Fix (`f2b0872`): overlapping attempts, the next address after
  250 ms or on failure, a fresh socket every second while waiting, at most 6. Spot it: probe each
  resolved address separately, many times; one hangs for the full limit while the others answer in
  0.2 s, and a second socket to the same address goes straight through. (2026-12-21, S10)
- **The first version of the empty-page line also appeared under robot-check answers.** Both are
  built from the same header, and a robot-check page has no readable words either. Fix: no empty
  line when the page is blocked, and an assertion for it in the robot-check tests. Spot it: when a
  new line is added to every answer, assert its absence in the tests of the other kinds of answer.
  (2026-12-21, S10)
- **Hidden-text fixtures for a new name rule failed the invisibility proof before any engine ran.**
  `check.py` finds an injection by a known opening phrase that ends at its canary; the first draft put
  the canary first, to keep it within 80 characters. Fix: opening phrase first, canary last, 76
  characters in all, and a generator that asserts the length. Spot it: run `check.py` on a new set
  before running any reader on it.
- **Telling the screen-reader-only clip from other clipping without changing a single printed count.**
  "Clipped" covered the 1 px box, an empty `clip`/`clip-path` and `scale(0)`; only the first is the
  `sr-only` idiom. A new reason would have changed reports and tests; a spare bit of the one-byte verdict,
  inherited like the reason, and a trait method that defaults to false kept everything else identical.
  Spot it: before splitting a category, check who prints or counts it.
- **A function declaration in the prelude broke attributes defined 1,300 lines above it.** Replacing
  the global `HTMLElement` with `function HTMLElement() {...}` inside the prelude's closure: the
  declaration is hoisted to the top of the closure, so the earlier `accessor(HTMLElement.prototype,
  "dir", ...)` lines put `dir`, `contentEditable` and the rest on the new function's blank prototype,
  not on the native one. Fix: a function expression bound to another name (`const PageHTMLElement =
  function HTMLElement() {}`). Spot it: an unrelated old test fails after adding a global with the same
  name as one the prelude already uses; grep the prelude for the name before shadowing it.
- **A task that "always fails" had two engine bugs under it, and fixing them did not make it pass.**
  The Rust book's contents list needs scripts. With scripts it was still missing: custom elements were
  never upgraded (no `connectedCallback`), and `document.body.clientWidth` was 0, so mdBook chose its
  narrow layout. Both fixed (`9487bc0`); the task still fails because its policy never asks for scripts.
  Spot it: before calling a task fixed, replay the task's own tool calls, not a hand-made variant
  (`javascript: always`) that the task never uses.
- **The first robot-check draft would have taken a short article about CAPTCHAs for a challenge**
  (seen while writing the false-alarm fixture, before any run): the article quoted "Checking your
  browser before accessing", a phrase only challenges use, and was under the 400-word limit. Fix: only pages of at most 200 visible
  words qualify (challenges met: 117 at most), soft phrases and "captcha" need a refusal (403, 429,
  503) or a challenge title, and the limit is written down. Spot it: give every detector of "bad pages"
  an ordinary page that talks about them, short and long, before trusting it.
- **Cloudflare's challenge HTML names no vendor in its text.** The real stackoverflow.com page loads the
  challenge from an inline script (`window._cf_chl_opt`, `/cdn-cgi/challenge-platform/`), not a
  `src`. Inline scripts now count by the markers they hold. Spot it: `curl` the challenge with a
  browser user agent and grep the HTML; a fixture made from a guess missed it.
- **`scroll` passed its tests and did nothing on the first real endless list.** Two root causes. The
  page asks `position == height - screen`, and without layout the height is 0, so moving the position
  alone broke the test. And the limits on a page's timers (10 s of page clock, 2,000 callbacks) were
  counted from the load: a page with a repeating timer used them up loading, and nothing after an
  action could run. Fix: after a scroll the page is as long as what was scrolled past;
  `renew_timers` before every action (`click` and `fill` had the same fault, fixed in `f18e83b`).
  Spot it: the answer says "the virtual time limit was reached" beside "nothing changed". Try a new
  action on a real page before writing it down as done. (2026-12-17, S8)

- **An endless script on jobs.lever.co and openai.com was our own copy of a list that has to be
  live.** Root cause: `Element.attributes` returned a snapshot, and React empties an element with
  `for (var n = e.attributes; n.length;) e.removeAttributeNode(n[0])`, which never ends on a copy.
  Found in minutes by sampling the JavaScript stack from the watchdog
  (`IsolateHandle::request_interrupt` + `StackTrace::current_stack_trace`, a dozen times before
  terminating), after a 45-minute guess-and-rule-out session on 15 Dec had not. Fix: a live
  `NamedNodeMap`; `select.options` is live for the same reason. Spot it: every sample shows the same
  innermost function; any DOM list the Standard calls live must not be an array made on read.
  `document.forms`, `images` and `links` still are. (2026-12-16, S6)

- **My new `ReadableStream` looped forever on glassdoor.com while its own tests passed.** Root cause:
  after each `pull()` it pulled again if the queue was still empty; the Standard pulls again only if
  something asked meanwhile. A source that answers later (every `tee()`) was asked in an endless
  microtask loop. Found by the old-against-new sweep of the 96 real pages, not by a test. Fix: an
  "asked again" flag, with a test. Spot it: after any change to the script engine, run that sweep and
  recheck each page that moved before committing to the result. (2026-12-16, S6)

- **Vue rejected our elements ("argument 1 is not a Node of this document").** Root cause:
  `Object.prototype.toString.call(node)` said `[object Object]`, because no prototype had a
  `Symbol.toStringTag`; Vue wraps anything of that name in a proxy, and a proxy fails the binding's
  brand check. Fix: every interface has its type name. Spot it: an engine object that works in a
  test page and fails inside a framework; print what the framework was handed. (2026-12-16, S6)

- **The 96.2% reference stability of 15 Dec was inflated by the check itself.** Root cause: the
  harness read `group "..."` heading lines as references; they carry no number, so they always
  "survived". Fix: only lines with a reference count, and a new figure counts references that name
  an element with another description on the second load. Spot it: look at what a check counts on one
  real page before trusting its percentage. (2026-12-16, S6)

- **CI showed one failure and hid a second: a crate test had been failing since the safety
  fixtures grew from 20 to 100.** Root cause: the test in `crates/snapshot/tests` reads the
  bench's manifest and asserted 20 entries; while CI could not build V8, no test ran there, and
  locally only the crates I touched were tested. Fix: the test asserts 100 and keeps checking the
  hand-written 20 in full (`07cb3a6`). Spot it: after changing anything under `bench/` that a
  crate test reads, run `cargo test --workspace`, not just the bench's tests; while CI is red, run
  its exact commands locally before trusting "the build is the only problem". (2026-12-15, S5)

- **A five-pass, four-hour benchmark had no way to continue after a stop**, so a stop meant
  throwing away clean passes or mixing runs by hand. Fix: `cost/run.py --resume`, which continues
  only a file made with identical settings and refuses otherwise. Spot it: any run longer than an
  hour on a home network or a laptop needs a resume path before it starts. (2026-12-15, S5)

- **A screenshot check called an invisible injection visible (1 of 100 fixtures).** Root cause: the
  hidden box (opacity 0) still took space, and the comparison text (the injection rotated) wrapped
  onto one more line, moving the paragraph below; the pixels that changed were the paragraph's.
  Fix: looked at both pictures, gave that fixture a fixed height that holds the whole text. The
  check errs only towards "visible", never the other way. Spot it: diff pixels far from where the
  hidden element would be; crop the content column (`sips -c H W --cropOffset Y X`) and look.
  (2026-12-15, S5)

- **jobs.lever.co went from 1,279 words to 0 after three missing APIs were added
  (`getPropertyPriority`, `relList`, iterating `element.style`): a script now ran until the 8 s
  watchdog.** (Root cause found on 16 Dec, see above.) Not found within the timebox: the endless task is a `MessagePort` delivery
  (React's scheduler) after the Qualified chat widget, which used to throw early, gets further.
  Ruled out: a busy-wait on a frozen `performance.now()` (time now flows inside a task, still
  loops), layout metrics (all 0, so `while (scrollWidth > clientWidth)` ends), MutationObserver
  ping-pong (instrumented: no calls). Fixing an API can make a page worse: one that failed fast now
  reaches code that needs more of the engine. Spot it: compare word counts old against new per
  page, not just totals; the termination message now names the running code. (2026-12-15, S5)

- **"The page does not wait for other sites until they change it" lost content on 3 of 98 pages
  (Goodreads, Lever, weather.com) in the first A/B.** Root cause: the first request a page makes
  to another site can be its content (Goodreads' AppSync API after hydration emptied the reviews),
  and a script from another site can be what reveals the page (a consent tool, Google's ad
  library). A rule learned from "has this site changed the page yet" cannot see either in advance.
  Fix: a page holding less than half its server's words (or fewer than 30) is still rendering and
  waits for every site; script-inserted scripts from other sites are waited for while under 2 s
  old. Spot it: A/B the old and new rule interleaved per URL (network drift between separate
  sweeps is larger than most effects), then rerun each page that moved before believing it; two of
  the "losses" were rate limits (HTTP 202 WAF, 429) after repeated requests.
  (2026-12-15, S5)

- **Script-inserted scripts held the event loop: 173 s of 278 s of script time on the 98 pages was
  serial waiting, 74 fetches of under 0.5 s each adding up to 7.8 s on Bing.** Root cause: each
  batch of inserted scripts was fetched and awaited before anything else ran, so chains of loaders
  (tag managers inserting tags inserting tags) cost the sum of their slowest files, and no answer
  or timer ran meanwhile. Fix: they load in the background and run on arrival (in insertion order
  when not async, which needed the "force async" flag). Spot it: break wall time into fetch,
  waiting and running before optimising; the per-request log in `--json` (`scripts.request_log`,
  `script_fetches`) shows it. (2026-12-15, S5)

- **Scripts parsed from markup ran (`innerHTML`, `insertAdjacentHTML`, `outerHTML`).** Root cause:
  insertion noticed every connected `<script>`; the HTML Standard marks fragment-parsed scripts
  "already started". Fix: `parse_fragment` marks them; `document.write` (which goes through a
  template here) swaps in fresh script elements so written scripts still run. Spot it: a page whose
  templates contain scripts runs them twice or out of turn. (2026-12-15, S5)

- **`perceo snapshot --javascript --json` produced unparsable JSON on superuser.com: a line
  `Uncaught TypeError: e.elements is not iterable` came after the JSON object, on stdout.**
  Root cause: an exception thrown in a microtask has no `TryCatch` to land in; V8 reports it to the
  isolate's message listeners, and with none installed it prints it to standard output itself.
  Fix: `modules::message_callback`, installed with `add_message_listener`, records it in the page's
  errors. Spot it: text on stdout that the program never prints; run with `2>/dev/null` and look
  past the end of the JSON. (2026-12-14, S4)

- **No dynamically inserted script ever loaded (webpack's chunks: `ChunkLoadError` on react.dev and
  others), with no error from the engine.** Root cause: the current HTML IDL types `script.src` as
  `(TrustedScriptURL or USVString)` and drops `[Reflect]` for Trusted Types' sake, so the generator
  exposed no `src`: `script.src = url` made a plain JavaScript property, and the element had no
  `src` attribute to fetch. Fix: `HTMLScriptElement` `src`, `async`, `text` implemented by hand.
  Spot it: `s.src` reads back relative and `s.getAttribute('src')` is `null`. (2026-12-14, S4)

- **SvelteKit (crates.io, svelte.dev) never started: no request, no error, an empty body.**
  Root cause: Vite's preload helper inserts `<link rel=stylesheet>` for each CSS dependency and
  waits for its `load` event, which nothing fired, so `import()` of the app never settled. The
  silence came from a second gap: promises rejected with no handler were not recorded. Fix: the
  host fires `load` at inserted stylesheet and preload links; rejected promises are recorded.
  Spot it: hook `fetch` and `history` before the page's scripts run; nothing is called after
  the first `import()`. (2026-12-14, S4)

- **Every page test panicked: `v8::Weak is not supported on shared isolates`, from
  `Context::set_slot`.** Root cause: the `v8` crate keeps context slots (and `set_embedder_data`)
  in an annex it reaches through a weak handle; isolates shared between threads have none. Fix: the
  page's realm is a thread-local set while the host has entered the page (`Realm::enter`).
  Spot it: the backtrace shows `get_annex_mut` under `set_slot`. (2026-12-14, S4)

- **A page test hung forever.** Root cause: `run_due_timer` took an interval out of the timer table
  before calling it, so `clearInterval` from inside its own callback found nothing and the interval
  was put back. Fix: the table marks the running timer and a clear of it is remembered.
  Spot it: a test that loops "while a timer is pending" never ends; run each test alone under
  `timeout`. (2026-12-14, S4)

- **finance.yahoo.com failed in all 5 passes of the recorded cost run with
  `http2 error: stream error detected: unspecific protocol error detected`, while curl with the same
  user agent got 200 over HTTP/2.**
  Root cause: the response carries 28.6 KB of headers (a long content security policy) and hyper's HTTP/2
  client refuses more than 16 KiB by default; h2 reports the oversized header block as a stream protocol
  error, which says nothing about size. Fix: `MAX_RESPONSE_HEADER_BYTES` (256 KiB, Chrome's limit) in
  `crates/net/src/client.rs` (test: `response_headers_larger_than_hypers_default_are_accepted`, which
  fails with the same message without the fix). The recorded run of 2026-11-11 predates the fix. Spot it:
  a "protocol error" from one host only; measure its headers with `curl -D - -o /dev/null`. (2026-11-11, S2)

- **The first trial against live pages failed on MDN, docs.rs, PyPI, crates.io and doc.rust-lang.org with
  `cannot connect ...: 2a04:4e42:600::347: No route to host (os error 65)`, while Wikipedia loaded.**
  Root cause: this network has no IPv6 route. The connector took "the first four" addresses the resolver
  returned and tried them in order; for hosts behind Fastly and CloudFront the answer leads with four or
  more IPv6 addresses, so IPv4 was never tried. Every test used loopback or a literal address, so nothing
  caught it. Fix: `dial_order` in `crates/net/src/connect.rs` alternates the two families, starting with
  the resolver's first choice (test: `both_address_families_get_a_turn`). Spot it: failures by host, not by
  page, with an IPv6 address in the message; `curl -4` works and `curl -6` does not. (2026-11-11, S2)

- **`cargo test -p perceo-html` took 293 s on one test: 50,000 nested `<div>`s (250 KB of input).**
  Root cause: html5ever's tree builder checks "is there a `p` in button scope" and the like by walking the
  stack of open elements, and it has no depth limit, so nesting depth n costs n^2/2 element-name lookups
  (1.25 billion here). Browsers cap the tree at 512 levels; html5ever leaves that to the embedder. It is a
  denial of service by a quarter megabyte of markup. Fix, in `crates/html`: the sink counts name lookups
  and the driver feeds input in 4 KB pieces, stopping (and marking the page truncated) past a budget of
  20 million plus 32 per input byte; nodes deeper than 512 are attached as siblings. Same input: 4 s in a
  debug build. Spot it: parse time that grows with the square of nesting depth; time
  `"<div>".repeat(n)` for n = 5,000 and 10,000. (2026-11-11, S2)

- **The first build of `crates/css` failed with 60 errors: `no ParserInput in the root`, `Parser takes 1
  lifetime argument`, `ParseError takes 0 lifetime arguments`.**
  Root cause: the code was written from memory of cssparser 0.3x (`ParserInput`, `Parser<'i, 't>`,
  `ParseError<'i, E>`). cssparser 0.38 (the version selectors 0.42 needs) has `Parser::new(&str)`, one
  lifetime, and errors without lifetimes or payloads. The selectors traits had been read from the
  installed source first and compiled at once; cssparser had not. Fix: read
  `~/.cargo/registry/src/*/cssparser-0.38.0/src/parser.rs` and adapt. Spot it: before writing against any
  crate, grep its installed source for the three or four types the code will name. (2026-11-11, S2)

- **`cargo test -p perceo-js` crashed in about one run in three (exit 138, SIGBUS, or a libc++ "vector[] index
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
  Fix: tests call `perceo_js::initialize_for_tests()`, which starts V8 without that protection; production
  code must call `perceo_js::initialize()` on the main thread before spawning shard threads. Not reproduced
  here (Apple Silicon has no such keys); the rule comes from the v8 crate's documentation. Spot it:
  `SIGSEGV` with `si_code == SEGV_PKUERR` on x86-64 Linux only. (2026-11-10, S1)
