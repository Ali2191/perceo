//! End-to-end tests of the V8 embedding: real isolates, real scripts.

use ab_js::{JsError, Session, SessionPool, Snapshot};

/// The test harness spawned this thread before V8 could be started, so every
/// test starts V8 through the entry point made for that case.
fn setup() {
    ab_js::initialize_for_tests();
}

const BOOTSTRAP: &str = r"
    globalThis.bootstrapped = true;
    globalThis.greet = function (name) { return 'hello ' + name; };
";

#[test]
fn runs_a_script_and_returns_its_value() {
    setup();
    let mut session = Session::new(None);
    let context = session.create_context();
    assert_eq!(session.eval(context, "6 * 7").unwrap(), "42");
    assert_eq!(
        session.eval(context, "[1, 2, 3].map(n => n * 2).join(',')").unwrap(),
        "2,4,6"
    );
}

#[test]
fn reports_compile_errors_and_exceptions() {
    setup();
    let mut session = Session::new(None);
    let context = session.create_context();
    match session.eval(context, "let = ;") {
        Err(JsError::Compile { message }) => assert!(message.contains("SyntaxError"), "{message}"),
        other => panic!("expected a compile error, got {other:?}"),
    }
    match session.eval(context, "throw new Error('boom')") {
        Err(JsError::Exception { message }) => assert!(message.contains("boom"), "{message}"),
        other => panic!("expected an exception, got {other:?}"),
    }
    match session.eval(context, "({ toString() { throw new TypeError('no string'); } })") {
        Err(JsError::Exception { message }) => assert!(message.contains("no string"), "{message}"),
        other => panic!("expected an exception from toString, got {other:?}"),
    }
    // The session is still usable after errors.
    assert_eq!(session.eval(context, "1 + 1").unwrap(), "2");
}

#[test]
fn contexts_in_one_session_do_not_share_globals() {
    setup();
    let mut session = Session::new(None);
    let first = session.create_context();
    let second = session.create_context();
    session.eval(first, "globalThis.secret = 'first-only'").unwrap();
    assert_eq!(session.eval(first, "typeof secret").unwrap(), "string");
    assert_eq!(session.eval(second, "typeof secret").unwrap(), "undefined");
}

#[test]
fn sessions_do_not_share_state_and_can_be_dropped_in_any_order() {
    setup();
    let mut a = Session::new(None);
    let mut b = Session::new(None);
    let mut c = Session::new(None);
    let ctx_a = a.create_context();
    let ctx_b = b.create_context();
    let ctx_c = c.create_context();
    a.eval(ctx_a, "globalThis.x = 1").unwrap();
    assert_eq!(b.eval(ctx_b, "typeof x").unwrap(), "undefined");
    // Not the reverse order of creation: a plain `v8::OwnedIsolate` would abort here.
    drop(a);
    assert_eq!(c.eval(ctx_c, "2 + 2").unwrap(), "4");
    drop(c);
    assert_eq!(b.eval(ctx_b, "3 + 3").unwrap(), "6");
}

#[test]
fn destroyed_contexts_are_rejected_and_their_slots_reused() {
    setup();
    let mut session = Session::new(None);
    let first = session.create_context();
    assert_eq!(session.context_count(), 1);
    session.destroy_context(first).unwrap();
    assert_eq!(session.context_count(), 0);
    assert_eq!(session.eval(first, "1"), Err(JsError::UnknownContext));
    assert_eq!(session.destroy_context(first), Err(JsError::UnknownContext));
    let second = session.create_context();
    assert_eq!(second, first, "the freed slot is reused");
    assert_eq!(session.eval(second, "1").unwrap(), "1");
}

#[test]
fn a_snapshot_carries_the_bootstrap_state_into_every_context() {
    setup();
    let snapshot = Snapshot::build(BOOTSTRAP).unwrap();
    assert!(!snapshot.is_empty());
    let mut session = Session::new(Some(snapshot));
    let first = session.create_context();
    let second = session.create_context();
    assert_eq!(session.eval(first, "greet('agent')").unwrap(), "hello agent");
    assert_eq!(session.eval(second, "String(bootstrapped)").unwrap(), "true");
    // Each context gets its own copy of the bootstrap globals.
    session.eval(first, "globalThis.greet = null").unwrap();
    assert_eq!(session.eval(second, "greet('b')").unwrap(), "hello b");
}

#[test]
fn a_failing_bootstrap_is_an_error_not_a_crash() {
    setup();
    assert!(matches!(
        Snapshot::build("throw new Error('bad bootstrap')"),
        Err(JsError::Exception { .. })
    ));
    assert!(matches!(Snapshot::build("let = ;"), Err(JsError::Compile { .. })));
    // The process can still build a good snapshot afterwards.
    assert!(Snapshot::build("globalThis.ok = 1").is_ok());
}

#[test]
fn the_pool_hands_out_working_isolated_sessions() {
    setup();
    let snapshot = Snapshot::build(BOOTSTRAP).unwrap();
    let mut pool = SessionPool::new(Some(snapshot), 3);
    assert_eq!(pool.ready(), 0);
    assert_eq!(pool.fill(), 3);
    assert_eq!(pool.fill(), 0, "a full pool creates nothing");

    let mut first = pool.take();
    let mut second = pool.take();
    assert_eq!(pool.ready(), 1);
    let ctx_first = first.create_context();
    let ctx_second = second.create_context();
    first.eval(ctx_first, "globalThis.leak = 'from first'").unwrap();
    assert_eq!(second.eval(ctx_second, "typeof leak").unwrap(), "undefined");
    assert_eq!(second.eval(ctx_second, "greet('pool')").unwrap(), "hello pool");

    // Taking more than the pool holds still works: sessions are created on demand.
    let _third = pool.take();
    let mut fourth = pool.take();
    assert_eq!(pool.ready(), 0);
    let ctx_fourth = fourth.create_context();
    assert_eq!(fourth.eval(ctx_fourth, "greet('late')").unwrap(), "hello late");
    assert_eq!(pool.fill(), 3);
}

#[test]
fn heap_stats_grow_with_allocations_and_shrink_after_collection() {
    setup();
    let mut session = Session::new(None);
    let context = session.create_context();
    let before = session.heap_stats();
    assert_eq!(before.native_contexts, 1);
    assert!(before.used_heap_bytes > 0);
    session
        .eval(
            context,
            "globalThis.big = new Array(200000).fill(0).map((_, i) => ({ i }))",
        )
        .unwrap();
    let grown = session.heap_stats();
    assert!(grown.used_heap_bytes > before.used_heap_bytes + 1_000_000);
    session.eval(context, "globalThis.big = null").unwrap();
    session.collect_garbage();
    let after = session.heap_stats();
    assert!(after.used_heap_bytes < grown.used_heap_bytes - 1_000_000);
}

#[test]
fn sessions_work_on_threads_spawned_after_initialization() {
    setup();
    let workers: Vec<_> = (0..4)
        .map(|n| {
            std::thread::spawn(move || {
                let mut session = Session::new(None);
                let context = session.create_context();
                session.eval(context, &format!("{n} * 10")).unwrap()
            })
        })
        .collect();
    let results: Vec<_> = workers.into_iter().map(|w| w.join().unwrap()).collect();
    assert_eq!(results, ["0", "10", "20", "30"]);
}
