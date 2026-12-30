//! A page's JavaScript against its document: the bindings, events, timers
//! and the console, through the public `Page` API only.

use perceo_js::{EventTarget, Page, PageOptions};
use url::Url;

fn page(html: &str) -> Page {
    perceo_js::initialize_for_tests();
    let parsed = perceo_html::parse_str(html).expect("the fixture parses");
    let url = Url::parse("https://example.test/dir/page.html?q=1#top").expect("a valid URL");
    let options = PageOptions {
        user_agent: String::from("perceo-test"),
        time_origin_ms: 1_700_000_000_000.0,
    };
    Page::new(parsed.document, url, options).expect("the page starts")
}

/// Runs `script` and returns `String(result)` through the console.
fn eval(page: &mut Page, script: &str) -> String {
    let before = page.console().len();
    let wrapped = format!("console.log(String((() => {{ {script} }})()))");
    if let Err(error) = page.run_script(&wrapped, "test.js", None) {
        panic!("script failed: {error}\n{script}");
    }
    let console = page.console();
    assert_eq!(console.len(), before + 1, "one line logged");
    console[before].text.clone()
}

fn body_html(page: &Page) -> String {
    let document = page.document();
    let body = document
        .descendants(document.root())
        .find(|id| document.tag(*id) == Some("body"))
        .expect("a body");
    perceo_html::serialize_children(&document, body)
}

#[test]
fn scripts_read_and_change_the_document() {
    let mut page = page("<!doctype html><title>T</title><body><div id=app class='a b'><p>one</p><p>two</p></div>");
    assert_eq!(eval(&mut page, "return document.title"), "T");
    assert_eq!(eval(&mut page, "return document.querySelectorAll('p').length"), "2");
    assert_eq!(
        eval(
            &mut page,
            "return document.getElementById('app').firstElementChild.textContent"
        ),
        "one"
    );
    assert_eq!(
        eval(&mut page, "return document.body.children[0].classList.contains('b')"),
        "true"
    );

    page.run_script(
        "const app = document.getElementById('app');
         const h = document.createElement('h1');
         h.textContent = 'Hello';
         h.setAttribute('data-x', '1');
         app.prepend(h);
         app.lastElementChild.remove();
         app.classList.add('c');
         app.dataset.ready = 'yes';",
        "change.js",
        None,
    )
    .expect("the script runs");
    assert_eq!(
        body_html(&page),
        r#"<div id="app" class="a b c" data-ready="yes"><h1 data-x="1">Hello</h1><p>one</p></div>"#
    );
    assert!(page.mutations() > 0);
}

#[test]
fn wrappers_are_stable_and_keep_expando_properties() {
    let mut page = page("<body><div id=x></div>");
    assert_eq!(
        eval(
            &mut page,
            "const a = document.getElementById('x'); a.custom = 7;
             return a === document.querySelector('#x') && document.body.firstChild.custom === 7"
        ),
        "true"
    );
    assert_eq!(
        eval(
            &mut page,
            "return document.body instanceof HTMLBodyElement && document.body instanceof Node"
        ),
        "true"
    );
}

#[test]
fn inner_html_parses_and_serializes() {
    let mut page = page("<body><ul id=l></ul>");
    page.run_script(
        "document.getElementById('l').innerHTML = '<li>a</li><li class=x>b &amp; c</li>';",
        "inner.js",
        None,
    )
    .expect("the script runs");
    assert_eq!(
        body_html(&page),
        r#"<ul id="l"><li>a</li><li class="x">b &amp; c</li></ul>"#
    );
    assert_eq!(
        eval(&mut page, "return document.querySelector('.x').textContent"),
        "b & c"
    );
    assert_eq!(
        eval(&mut page, "return document.getElementById('l').outerHTML.length > 20"),
        "true"
    );
}

#[test]
fn events_bubble_and_can_be_cancelled() {
    let mut page = page("<body><div id=outer><button id=b>go</button></div>");
    page.run_script(
        "window.seen = [];
         document.getElementById('outer').addEventListener('click', e => seen.push('outer:' + e.target.id));
         document.getElementById('b').addEventListener('click', e => { seen.push('button'); e.preventDefault(); });
         document.addEventListener('custom', e => seen.push('doc:' + e.detail));",
        "listen.js",
        None,
    )
    .expect("the script runs");
    assert_eq!(
        eval(
            &mut page,
            "const ok = document.getElementById('b').dispatchEvent(new Event('click', { bubbles: true, cancelable: true }));
             document.dispatchEvent(new CustomEvent('custom', { detail: 5 }));
             return seen.join(',') + ' ' + ok"
        ),
        "button,outer:b,doc:5 false"
    );
}

#[test]
fn the_host_fires_load_events() {
    let mut page = page("<body>");
    page.run_script(
        "window.order = [];
         document.addEventListener('DOMContentLoaded', () => order.push('dcl'));
         window.addEventListener('load', () => order.push('load'));",
        "events.js",
        None,
    )
    .expect("the script runs");
    page.fire_event(EventTarget::Document, "DOMContentLoaded", true, false);
    page.fire_event(EventTarget::Window, "load", false, false);
    assert_eq!(eval(&mut page, "return order.join()"), "dcl,load");
}

#[test]
fn timers_run_on_the_virtual_clock_in_order() {
    let mut page = page("<body>");
    page.run_script(
        "window.log = [];
         setTimeout(() => log.push('b'), 20);
         setTimeout(() => log.push('a'), 10);
         const i = setInterval(() => { log.push('i'); if (log.filter(x => x === 'i').length === 2) clearInterval(i); }, 15);
         Promise.resolve().then(() => log.push('micro'));",
        "timers.js",
        None,
    )
    .expect("the script runs");
    assert_eq!(eval(&mut page, "return log.join()"), "micro");
    while let Some(next) = page.next_timer() {
        page.advance_clock_to(next.due_ms);
        assert!(page.run_due_timer());
    }
    assert_eq!(eval(&mut page, "return log.join()"), "micro,a,i,b,i");
    // The last timer was due at 30; each task's running time is added to
    // the clock as it ends (time passes while scripts run).
    let clock = page.clock_ms();
    assert!((30.0..1_000.0).contains(&clock), "{clock}");
    let now: f64 = eval(&mut page, "return performance.now()").parse().expect("a number");
    assert!(now >= clock, "{now} < {clock}");
    assert_eq!(
        eval(
            &mut page,
            "const set = setTimeout; const id = set(() => {}, 5); clearTimeout.call(undefined, id); return typeof id"
        ),
        "number",
        "the global's operations work detached"
    );
}

#[test]
fn errors_are_reported_and_do_not_stop_the_page() {
    let mut page = page("<body>");
    let error = page.run_script("null.x", "bad.js", None).expect_err("it throws");
    assert!(error.contains("TypeError"), "{error}");
    assert_eq!(page.errors().len(), 1);
    assert_eq!(eval(&mut page, "return 1 + 1"), "2");
    page.run_script(
        "(async () => { throw new RangeError('lost'); })();
         Promise.reject(new Error('handled late')).catch(() => {});",
        "async.js",
        None,
    )
    .expect("the script itself does not throw");
    page.run_script(
        "queueMicrotask(() => { throw new SyntaxError('in a microtask'); });",
        "micro.js",
        None,
    )
    .expect("the script itself does not throw");
    let errors = page.errors();
    assert_eq!(errors.len(), 3, "{errors:?}");
    assert!(errors[1].contains("SyntaxError: in a microtask"), "{errors:?}");
    assert!(
        errors[2].starts_with("Uncaught (in promise) RangeError: lost"),
        "{errors:?}"
    );
    assert_eq!(
        eval(
            &mut page,
            "try { document.body.appendChild('x'); } catch (e) { return e instanceof TypeError; }"
        ),
        "true"
    );
}

#[test]
fn an_endless_script_can_be_stopped_from_another_thread() {
    let mut page = page("<body>");
    let interrupter = page.interrupter();
    let watchdog = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(200));
        interrupter.interrupt()
    });
    let started = std::time::Instant::now();
    let error = page
        .run_script("for (;;) {}", "loop.js", None)
        .expect_err("it was stopped");
    assert!(watchdog.join().unwrap());
    assert!(started.elapsed() < std::time::Duration::from_secs(5), "{error}");
    assert_eq!(eval(&mut page, "return 'still usable'"), "still usable");
}

#[test]
fn location_reflects_the_url() {
    let mut page = page("<body>");
    assert_eq!(
        eval(
            &mut page,
            "return [location.href, location.origin, location.pathname, location.search, location.hash].join(' ')"
        ),
        "https://example.test/dir/page.html?q=1#top https://example.test /dir/page.html ?q=1 #top"
    );
    assert_eq!(
        eval(
            &mut page,
            "return location === document.location && performance === window.performance"
        ),
        "true"
    );
}

#[test]
fn the_prelude_provides_common_web_apis() {
    let mut page = page("<body>");
    assert_eq!(
        eval(
            &mut page,
            "const u = new URL('../x?a=1&b=2#h', location.href);
             u.searchParams.append('c', 'd e');
             return [u.href, u.searchParams.get('b'), URL.canParse('nope'), typeof __perceo].join(' ')"
        ),
        "https://example.test/x?a=1&b=2&c=d+e#h 2 false undefined"
    );
    assert_eq!(
        eval(
            &mut page,
            "const bytes = new TextEncoder().encode('héllo');
             return bytes.length + ' ' + new TextDecoder().decode(bytes) + ' ' + atob(btoa('hi'))"
        ),
        "6 héllo hi"
    );
    assert_eq!(
        eval(
            &mut page,
            "localStorage.setItem('k', 1); history.replaceState({ n: 1 }, '', '/other?z');
             return [localStorage.getItem('k'), location.pathname + location.search, history.state.n,
                     navigator.userAgent, crypto.randomUUID().length, matchMedia('(min-width: 600px)').matches].join(' ')"
        ),
        "1 /other?z 1 perceo-test 36 true"
    );
    assert_eq!(
        eval(
            &mut page,
            "try { history.pushState(null, '', 'https://elsewhere.test/'); } catch (e) { return e.name; }"
        ),
        "SecurityError"
    );
}

#[test]
fn fetch_and_xhr_are_answered_by_the_host() {
    let mut page = page("<body>");
    page.run_script(
        "window.out = [];
         fetch('/api/data.json', { headers: { accept: 'application/json' } })
           .then(r => { out.push(r.status + ' ' + r.headers.get('content-type')); return r.json(); })
           .then(data => out.push('json ' + data.n));
         fetch('https://down.test/').catch(e => out.push(e.name));
         const xhr = new XMLHttpRequest();
         xhr.open('GET', 'text.txt');
         xhr.onload = () => out.push('xhr ' + xhr.status + ' ' + xhr.responseText);
         xhr.send();",
        "fetch.js",
        None,
    )
    .expect("the script runs");
    let requests = page.take_requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0].url, "https://example.test/api/data.json");
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].headers,
        [(String::from("accept"), String::from("application/json"))]
    );
    assert_eq!(requests[2].url, "https://example.test/dir/text.txt");
    assert_eq!(page.pending_requests(), 3);
    let answer = |url: &str, body: &str| perceo_js::HostResponse {
        url: url.to_owned(),
        status: 200,
        headers: vec![(String::from("content-type"), String::from("application/json"))],
        body: body.as_bytes().to_vec(),
    };
    page.deliver(requests[0].id, Ok(answer(&requests[0].url, r#"{"n": 42}"#)));
    page.deliver(requests[1].id, Err(String::from("connection refused")));
    page.deliver(requests[2].id, Ok(answer(&requests[2].url, "plain")));
    assert_eq!(page.pending_requests(), 0);
    assert_eq!(
        eval(&mut page, "return out.join('; ')"),
        "200 application/json; json 42; TypeError; xhr 200 plain"
    );
}

#[test]
fn modules_load_through_the_host_and_run_in_order() {
    let mut page = page("<body><div id=app></div>");
    let main = "https://example.test/app/main.js";
    let imports = page
        .compile_module(
            main,
            "import { greet } from './lib.js'; document.getElementById('app').textContent = greet('modules');",
        )
        .expect("main compiles");
    assert_eq!(imports, ["https://example.test/app/lib.js"]);
    assert!(!page.has_module(&imports[0]));
    let lib_imports = page
        .compile_module(
            &imports[0],
            "export const greet = (who) => `hello ${who} from ${new URL('.', import.meta.url).pathname}`;",
        )
        .expect("lib compiles");
    assert!(lib_imports.is_empty());
    page.run_module(main).expect("the graph runs");
    assert_eq!(body_html(&page), r#"<div id="app">hello modules from /app/</div>"#);

    let error = page
        .compile_module("https://example.test/bare.js", "import x from 'react';")
        .expect_err("bare specifiers need an import map");
    assert!(error.contains("import maps"), "{error}");
}

#[test]
fn dynamic_import_settles_when_the_host_has_loaded_the_graph() {
    let mut page = page("<body>");
    page.run_script(
        "window.got = [];
         import('./dyn.js').then(m => got.push(m.value), e => got.push('error ' + e.message));
         import('./missing.js').catch(e => got.push(e.name));",
        "https://example.test/dir/page.html",
        None,
    )
    .expect("the script runs");
    let imports = page.take_imports();
    assert_eq!(imports.len(), 2);
    assert_eq!(imports[0].url, "https://example.test/dir/dyn.js");
    page.compile_module(&imports[0].url, "export const value = await Promise.resolve(7);")
        .expect("it compiles");
    page.finish_import(&imports[0], Ok(()));
    page.finish_import(&imports[1], Err(String::from("404")));
    // The two settle in one microtask checkpoint; their order is not the point.
    assert_eq!(eval(&mut page, "return got.sort().join()"), "7,TypeError");
}

#[test]
fn library_dependencies_behave() {
    let mut page = page("<body><div id=a data-x=1 class=c></div>");
    assert_eq!(
        eval(
            &mut page,
            "const s = document.createElement('script'); s.src = 'chunk.js'; s.async = true;
             return [s.src, s.getAttribute('src'), s.hasAttribute('async')].join(' ')"
        ),
        "https://example.test/dir/chunk.js chunk.js true"
    );
    assert_eq!(
        eval(
            &mut page,
            "const a = document.getElementById('a').attributes;
             return a.length + ' ' + a.getNamedItem('data-x').value + ' ' + Array.from(a, x => x.name).join(',')"
        ),
        "3 1 id,data-x,class"
    );
    assert_eq!(
        eval(
            &mut page,
            "const d = document.implementation.createHTMLDocument('');
             d.body.innerHTML = '<form></form><form></form>';
             return d.body.childNodes.length + ' ' + d.body.isConnected"
        ),
        "2 false"
    );
    assert_eq!(
        eval(
            &mut page,
            "const a = document.createElement('a'); a.href = '../x/y?q=1#h';
             const before = [a.href, a.host, a.pathname, a.search, a.hash, String(a)].join(' ');
             a.pathname = '/z'; a.hash = 'k';
             return before + ' | ' + a.getAttribute('href')"
        ),
        "https://example.test/x/y?q=1#h example.test /x/y ?q=1 #h https://example.test/x/y?q=1#h | https://example.test/z?q=1#k"
    );
    assert_eq!(
        eval(
            &mut page,
            "return [CSS.escape('a.b'), CSS.escape('1x'), CSS.escape('ok-name_2')].join(' ')"
        ),
        "a\\.b \\31 x ok-name_2"
    );
    assert_eq!(
        eval(
            &mut page,
            "const host = document.getElementById('a'); const root = host.attachShadow({ mode: 'open' });
             root.innerHTML = '<p>inside</p>';
             return [host.shadowRoot === root, root.host === host, document.body.textContent.includes('inside')].join()"
        ),
        "true,true,false"
    );
}

#[test]
fn document_write_inserts_after_the_running_script() {
    perceo_js::initialize_for_tests();
    let parsed = perceo_html::parse_str("<body><p>before</p><script id=s></script><p>after</p>").unwrap();
    let url = Url::parse("https://example.test/").unwrap();
    let options = PageOptions {
        user_agent: String::from("perceo-test"),
        time_origin_ms: 0.0,
    };
    let mut page = Page::new(parsed.document, url, options).unwrap();
    let script = {
        let document = page.document();
        document
            .descendants(document.root())
            .find(|id| document.tag(*id) == Some("script"))
            .unwrap()
    };
    page.run_script(
        "document.write('<b>one</b>'); document.write('<i>two</i>');",
        "w.js",
        Some(script),
    )
    .unwrap();
    assert_eq!(
        body_html(&page),
        r#"<p>before</p><script id="s"></script><b>one</b><i>two</i><p>after</p>"#
    );
}

#[test]
fn forms_list_their_controls_and_formdata_builds_the_entry_list() {
    let mut page = page(
        "<form id=f><input name=q value=rust><input type=checkbox name=c checked>\
         <input type=checkbox name=off><select name=s><option value=a>A<option selected>B</select>\
         <textarea name=t>note</textarea><input name=gone disabled value=x>\
         <button name=go value=1>Go</button><input type=image name=img></form>\
         <input form=f name=outside value=o>",
    );
    assert_eq!(eval(&mut page, "return document.forms[0].elements.length"), "8");
    assert_eq!(
        eval(&mut page, "return document.forms[0].elements.namedItem('q').value"),
        "rust"
    );
    assert_eq!(eval(&mut page, "return document.forms[0].elements.outside.value"), "o");
    assert_eq!(
        eval(
            &mut page,
            "return [...document.forms[0].elements].map(e => e.name).join()"
        ),
        "q,c,off,s,t,gone,go,outside"
    );
    assert_eq!(
        eval(
            &mut page,
            "return [...new FormData(document.forms[0])].map(([k, v]) => k + '=' + v).join('&')"
        ),
        "q=rust&c=on&s=B&t=note&outside=o"
    );
    assert_eq!(
        eval(
            &mut page,
            "const d = new FormData(document.forms[0], document.querySelector('button')); \
             d.append('q', 'more'); d.set('s', 'z'); d.delete('t'); \
             return [d.getAll('q').join('+'), d.get('s'), d.has('t'), d.get('go')].join()"
        ),
        "rust+more,z,false,1"
    );
    assert_eq!(
        eval(
            &mut page,
            "try { new FormData({}); return 'no' } catch (e) { return e.name }"
        ),
        "TypeError"
    );
}

#[test]
fn formdata_bodies_are_multipart_with_one_boundary() {
    let mut page = page("<p>x</p>");
    page.run_script(
        "const d = new FormData(); d.append('a', 'one'); d.append('f', new Blob(['hi'], {type: 'text/plain'}), 'h.txt');
         fetch('/upload', { method: 'POST', body: d });",
        "test.js",
        None,
    )
    .expect("runs");
    let requests = page.take_requests();
    let request = requests.first().expect("one request");
    let content_type = request
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .map(|(_, value)| value.clone())
        .expect("a content type");
    let boundary = content_type
        .strip_prefix("multipart/form-data; boundary=")
        .expect("multipart");
    let body = request.body.clone().expect("a body");
    assert_eq!(
        body,
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\none\r\n\
             --{boundary}\r\nContent-Disposition: form-data; name=\"f\"; filename=\"h.txt\"\r\nContent-Type: text/plain\r\n\r\nhi\r\n\
             --{boundary}--\r\n"
        )
    );
}

#[test]
fn domparser_makes_an_inert_document() {
    let mut page = page("<p>x</p>");
    assert_eq!(
        eval(
            &mut page,
            "const d = new DOMParser().parseFromString('<!doctype html><title>T</title><p id=a>hello</p><script>window.ran = 1</script>', 'text/html'); \
             document.body.append(d.body.querySelector('script')); \
             return [d.title, d.body.querySelector('#a').textContent, d.getElementById('a').id, window.ran].join()"
        ),
        "T,hello,a,"
    );
    assert_eq!(
        eval(
            &mut page,
            "const d = new DOMParser().parseFromString('<svg xmlns=\"http://www.w3.org/2000/svg\"><path d=\"M0\"/></svg>', 'image/svg+xml'); \
             return d.documentElement.localName + ' ' + d.querySelectorAll('path').length"
        ),
        "svg 1"
    );
    assert_eq!(
        eval(
            &mut page,
            "try { new DOMParser().parseFromString('', 'text/plain'); return 'no' } catch (e) { return e.name }"
        ),
        "TypeError"
    );
}

#[test]
fn scripts_parsed_from_markup_never_run_but_written_ones_do() {
    let mut page = page("<div id=d></div>");
    page.run_script(
        r#"window.log = [];
         document.getElementById('d').innerHTML = '<script>log.push("inner")<\/script>';
         document.getElementById('d').insertAdjacentHTML('beforeend', '<script>log.push("adjacent")<\/script>');"#,
        "test.js",
        None,
    )
    .expect("runs");
    assert!(
        page.take_inserted_scripts().is_empty(),
        "markup's scripts are already started"
    );
    let script = {
        let document = page.document();
        document
            .descendants(document.root())
            .find(|id| document.tag(*id) == Some("div"))
            .expect("the div")
    };
    page.run_script(
        r#"document.write('<script>log.push("written")<\/script>')"#,
        "inline.js",
        Some(script),
    )
    .expect("runs");
    assert_eq!(page.take_inserted_scripts().len(), 1, "a written script runs");
}

#[test]
fn style_priorities_sheets_and_points_answer() {
    let mut page = page("<style>p{}</style><p id=p style='color: red !important; margin: 0'>x</p>");
    assert_eq!(
        eval(
            &mut page,
            "const s = document.getElementById('p').style; return s.getPropertyPriority('color') + '|' + s.getPropertyPriority('margin')"
        ),
        "important|"
    );
    assert_eq!(
        eval(
            &mut page,
            "const sheet = document.querySelector('style').sheet; sheet.insertRule('a{}', 0); \
             return [sheet === document.querySelector('style').sheet, sheet.cssRules.length, document.styleSheets[0].insertRule('b{}')].join()"
        ),
        "true,1,0"
    );
    assert_eq!(eval(&mut page, "return document.elementFromPoint(1, 1)"), "null");
    assert_eq!(
        eval(
            &mut page,
            "const s = document.getElementById('p').style; return [s[0], s[1], s[2], Array.from(s).join('+')].join()"
        ),
        "color,margin,,color+margin"
    );
    assert_eq!(
        eval(
            &mut page,
            "const l = document.createElement('link'); l.rel = 'preload stylesheet'; l.relList.remove('preload'); l.relList.add('icon'); \
             return [l.rel, l.relList.contains('icon'), [...l.relList].length].join()"
        ),
        "stylesheet icon,true,2"
    );
}

#[test]
fn time_passes_while_a_script_runs() {
    let mut page = page("<body>");
    // A loop that waits for 5 ms to pass ends; frozen time would spin forever.
    assert_eq!(
        eval(&mut page, "const start = performance.now(); let spins = 0; while (performance.now() - start < 5) spins++; return spins > 0"),
        "true"
    );
    let clock = page.clock_ms();
    assert!(clock >= 5.0, "the task's time is on the clock: {clock}");
    // A timer set late in a long task is due relative to the time it was set.
    page.run_script(
        "const start = performance.now(); while (performance.now() - start < 5) {} setTimeout(() => {}, 10);",
        "late.js",
        None,
    )
    .expect("runs");
    let due = page.next_timer().expect("a timer").due_ms;
    assert!(due >= clock + 15.0, "due {due}, clock before {clock}");
}

#[test]
fn attributes_are_a_live_map() {
    let mut page = page("<body><div id=a data-x=1 class=c></div><p id=p title=t></p>");
    // React empties an element like this; on a copy of the list it never ends.
    assert_eq!(
        eval(
            &mut page,
            "const a = document.getElementById('a'), map = a.attributes;
             let steps = 0;
             for (; map.length && steps < 50; steps++) a.removeAttributeNode(map[0]);
             return steps + ' ' + map.length + ' ' + a.outerHTML + ' ' + (a.attributes === map)"
        ),
        "3 0 <div></div> true"
    );
    assert_eq!(
        eval(
            &mut page,
            "const p = document.getElementById('p'), title = p.attributes.title;
             p.setAttribute('title', 'new');
             const seen = [title.value, title === p.getAttributeNode('TITLE'), 'title' in p.attributes, 'lang' in p.attributes];
             title.value = 'set';
             seen.push(p.getAttribute('title'), Object.keys(p.attributes).join(), [...p.attributes].map((x) => x.name).join());
             p.removeAttribute('title');
             seen.push(p.attributes.title, p.attributes[1], p.attributes.item(1));
             return seen.join(' ')"
        ),
        "new true true false set 0,1 id,title   "
    );
    assert_eq!(
        eval(
            &mut page,
            "const p = document.getElementById('p'), made = document.createAttribute('lang');
             made.value = 'ur';
             const before = p.setAttributeNode(made);
             const out = [before, p.lang || p.getAttribute('lang'), made.ownerElement === p];
             const gone = p.attributes.removeNamedItem('lang');
             out.push(gone === made, gone.value, gone.ownerElement, p.hasAttribute('lang'));
             try { p.removeAttributeNode(made); } catch (error) { out.push(error.name); }
             return out.join(' ')"
        ),
        " ur true true ur  false NotFoundError"
    );
}

#[test]
fn choice_lists_have_live_options_and_a_value() {
    let mut page = page(
        "<body><form id=f><select id=s><option value=a>One<option selected>  Two
         words <optgroup label=g><option value=c id=third>Three</optgroup></select>
         <textarea id=t>old</textarea><input id=i type=EMAIL><button id=b>Go</button></form>",
    );
    assert_eq!(
        eval(
            &mut page,
            "const s = document.getElementById('s'), o = s.options;
             const out = [s.type, o.length, s.length, s.value, s.selectedIndex, o[2].value, o.third === o[2], o[2].index, o === s.options, s.form.id];
             s.value = 'c';
             out.push(s.selectedIndex, s.selectedOptions[0].text, o[1].selected, o[2].hasAttribute('selected'));
             o[0].selected = true;
             out.push(s.value, o[2].selected);
             s.value = 'no such value';
             out.push(document.querySelectorAll('option[selected]').length);
             return out.join('|')"
        ),
        "select-one|3|3|Two words|1|c|true|2|true|f|2|Three|false|true|a|false|0"
    );
    // The usual ways of emptying a list: on a copy the first never ends.
    assert_eq!(
        eval(
            &mut page,
            "const s = document.getElementById('s');
             let steps = 0;
             while (s.options.length && steps < 50) { s.remove(0); steps++; }
             s.add(new Option('x', '1')); s.add(new Option('y', '2'), 0); s.options[2] = new Option('z', '3');
             const out = [steps, Array.from(s.options, (option) => option.value).join('')];
             s.options[0] = null; out.push(s.options.length);
             s.options.length = 0; out.push(s.innerHTML.includes('option'), s.value === '', s.selectedIndex);
             s.remove(); out.push(document.getElementById('s'));
             return out.join('|')"
        ),
        "3|213|2|false|true|-1|"
    );
    assert_eq!(
        eval(
            &mut page,
            "const t = document.getElementById('t'), i = document.getElementById('i'), b = document.getElementById('b');
             t.value = 'new';
             return [t.value, t.textContent, t.form.id, i.type, document.createElement('input').type, b.type, b.form.id].join()"
        ),
        "new,new,f,email,text,submit,f"
    );
}

#[test]
fn shadow_roots_list_their_stylesheets() {
    let mut page = page("<style>a{}</style><body><div id=h></div>");
    assert_eq!(
        eval(
            &mut page,
            "const root = document.getElementById('h').attachShadow({ mode: 'open' });
             const before = [...root.styleSheets].length;
             root.innerHTML = '<style>b{}</style>';
             const own = document.querySelector('style');
             return [before, root.styleSheets.length, root.styleSheets[0].ownerNode.localName, document.styleSheets[0] === own.sheet].join()"
        ),
        "0,1,style,true"
    );
}

/// The language names typed arrays through one accessor on the prototype they
/// share. A name of their own on top breaks code that looks for the accessor:
/// the npm packages `which-typed-array` and `call-bind` threw "a function is
/// required" and took the page's whole bundle down.
#[test]
fn typed_arrays_are_named_by_the_language_alone() {
    let mut page = page("<body>");
    assert_eq!(
        eval(
            &mut page,
            "const names = Object.getOwnPropertyNames(globalThis).filter((name) => /^(Big)?(Int|Uint|Float)[0-9]+(Clamped)?Array$/.test(name));
             if (names.length < 11) return 'only ' + names;
             const wrong = names.filter((name) => {
               const prototype = Object.getPrototypeOf(new globalThis[name]());
               // As which-typed-array looks for it.
               const own = Object.getOwnPropertyDescriptor(prototype, Symbol.toStringTag);
               const found = own || Object.getOwnPropertyDescriptor(Object.getPrototypeOf(prototype), Symbol.toStringTag);
               return own || typeof found.get !== 'function' || found.get.call(new globalThis[name]()) !== name
                 || Object.prototype.toString.call(new globalThis[name]()) !== `[object ${name}]`;
             });
             return wrong.join() || 'all right'"
        ),
        "all right"
    );
}

#[test]
fn page_objects_say_what_they_are() {
    let mut page = page("<body><p id=p>x</p>");
    assert_eq!(
        eval(
            &mut page,
            "const name = (value) => Object.prototype.toString.call(value).slice(8, -1);
             return [document.body, document.getElementById('p'), document.getElementById('p').firstChild, document, window,
               document.createElement('img'), new Image(), document.body.childNodes, document.body.classList, document.body.attributes,
               location, navigator, history, localStorage, new Event('x'), new URL('https://a.test/'), new Headers(),
               {}, [], new Date(), new Map(), new Error('x'), new TypeError('x'), null].map(name).join()"
        ),
        "HTMLBodyElement,HTMLParagraphElement,Text,Document,Window,HTMLImageElement,HTMLImageElement,NodeList,DOMTokenList,\
         NamedNodeMap,Location,Navigator,History,Storage,Event,URL,Headers,Object,Array,Date,Map,Error,Error,Null"
    );
}

#[test]
fn streams_read_pull_pipe_and_fail() {
    let mut page = page("<body><p id=out></p>");
    page.run_script(
        "const out = document.getElementById('out');
         const all = async (stream) => { const seen = []; for await (const chunk of stream) seen.push(chunk); return seen.join(); };
         (async () => {
           const parts = [];
           // Three bytes of one character, in three chunks, through two transforms.
           let sent = 0;
           const bytes = new TextEncoder().encode('a€b');
           const source = new ReadableStream({ pull(controller) {
             if (sent === bytes.length) controller.close(); else controller.enqueue(bytes.slice(sent, ++sent));
           } });
           const upper = new TransformStream({ transform(chunk, controller) { controller.enqueue(chunk.toUpperCase()); }, flush(controller) { controller.enqueue('end'); } });
           parts.push(await all(source.pipeThrough(new TextDecoderStream()).pipeThrough(upper)));
           const [one, two] = ReadableStream.from([1, 2]).tee();
           parts.push(await all(one), await all(two));
           const broken = new ReadableStream({ start(controller) { controller.error(new Error('broke')); } });
           parts.push(await all(broken.pipeThrough(new TransformStream())).catch((error) => error.message));
           const held = new ReadableStream(); held.getReader();
           try { held.getReader(); } catch (error) { parts.push(held.locked, error.name); }
           const wrote = []; const writer = new WritableStream({ write(chunk) { wrote.push(chunk); }, close() { wrote.push('closed'); } }).getWriter();
           writer.write('x'); await writer.close(); parts.push(wrote.join());
           out.textContent = parts.join('|');
         })().catch((error) => { out.textContent = error.stack; });",
        "streams.js",
        None,
    )
    .expect("the script runs");
    assert_eq!(
        body_html(&page),
        r#"<p id="out">A,€,B,end|1,2|1,2|broke|true|TypeError|x,closed</p>"#
    );
}

#[test]
fn looking_at_a_body_does_not_use_it_up() {
    let mut page = page("<body><p id=out></p>");
    page.run_script(
        "(async () => {
           const parts = [];
           const a = new Response('one');
           parts.push(a.body === a.body, a.bodyUsed, await a.text(), a.bodyUsed);
           const b = new Response('two'), reader = b.body.getReader();
           parts.push(await b.text().catch((error) => error.name));
           parts.push(new TextDecoder().decode((await reader.read()).value), (await reader.read()).done, b.bodyUsed);
           document.getElementById('out').textContent = parts.join();
         })();",
        "body.js",
        None,
    )
    .expect("the script runs");
    assert_eq!(
        body_html(&page),
        r#"<p id="out">true,false,one,true,TypeError,two,true,true</p>"#
    );
}

#[test]
fn a_stream_does_not_pull_again_until_something_asks() {
    let mut page = page("<body><p id=out></p>");
    // A source that brings nothing yet must not be asked in an endless loop:
    // that would keep this script's microtasks from ever ending.
    page.run_script(
        "let pulls = 0, source;
         const stream = new ReadableStream({ start(controller) { source = controller; }, pull() { pulls++; } });
         const read = stream.getReader().read();
         setTimeout(async () => {
           const asked = pulls;
           source.enqueue('x');
           document.getElementById('out').textContent = [asked >= 1 && asked <= 2, (await read).value].join();
         }, 0);",
        "pull.js",
        None,
    )
    .expect("the script ends");
    page.advance_clock_to(10.0);
    assert!(page.run_due_timer());
    assert_eq!(body_html(&page), r#"<p id="out">true,x</p>"#);
}

#[test]
fn attributes_of_every_element_are_properties() {
    let mut page = page("<html dir=RTL><body><p id=p aria-label=x contenteditable><b>i</b></p><a href=/ id=a>l</a>");
    assert_eq!(
        eval(
            &mut page,
            "const p = document.getElementById('p'), a = document.getElementById('a');
             const out = [p.dir === '', document.dir, p.ariaLabel, p.role, p.firstChild.isContentEditable, a.isContentEditable,
               p.contentEditable, a.contentEditable, a.draggable, p.draggable, a.tabIndex, document.body.tabIndex];
             p.ariaLabel = null; p.role = 'note'; p.dir = 'ltr'; p.tabIndex = 3;
             out.push(p.outerHTML);
             return out.join('|')"
        ),
        "true|rtl|x||true|false|true|inherit|true|false|0|-1|\
         <p id=\"p\" contenteditable=\"\" role=\"note\" dir=\"ltr\" tabindex=\"3\"><b>i</b></p>"
    );
}

#[test]
fn an_element_with_an_id_is_a_global_variable_unless_the_name_is_taken() {
    let mut page = page(
        "<!doctype html><body><p id=out>one</p><p id=out>two</p><p id=taken>x</p><p id=document>y</p><p id=toString>z</p>",
    );
    assert_eq!(
        eval(&mut page, "return window.out.textContent + out.textContent"),
        "oneone"
    );
    assert_eq!(eval(&mut page, "return out === document.getElementById('out')"), "true");
    assert_eq!(eval(&mut page, "return 'out' in window"), "true");
    // Names that nothing has stay undefined, so feature tests work.
    assert_eq!(
        eval(
            &mut page,
            "return [typeof missing, window.missing, 'missing' in window].join()"
        ),
        "undefined,,false"
    );
    assert_eq!(
        eval(&mut page, "try { return missing } catch (error) { return error.name }"),
        "ReferenceError"
    );
    // What the platform or the page defines comes first.
    assert_eq!(
        eval(&mut page, "return [document.nodeType, typeof window.toString].join()"),
        "9,function"
    );
    page.run_script("var taken = 5; function late() {}", "a.js", None)
        .unwrap();
    assert_eq!(eval(&mut page, "return taken"), "5");
    page.run_script("var out; let fresh = 1;", "b.js", None).unwrap();
    assert_eq!(eval(&mut page, "out = 7; return window.out"), "7");
    // The element has to be in the page, with that id, now.
    assert_eq!(
        eval(
            &mut page,
            "const p = document.createElement('p'); p.id = 'later';
             const before = typeof later; document.body.append(p);
             const during = later === p; p.id = 'other';
             return [before, during, typeof later, other === p].join()"
        ),
        "undefined,true,undefined,true"
    );
}

#[test]
fn a_custom_element_already_in_the_page_is_upgraded_when_defined() {
    // mdBook's contents list: a custom element that a script defines after
    // the page is parsed fills itself in `connectedCallback`.
    let mut page = page("<!doctype html><body><nav><x-toc data-open=yes></x-toc></nav><p id=out></p>");
    page.run_script(
        "const log = [];
         class Toc extends HTMLElement {
           static get observedAttributes() { return ['data-open']; }
           constructor() { super(); this.made = true; }
           attributeChangedCallback(name, old, value) { log.push(`${name}:${old}=${value}`); }
           connectedCallback() { log.push('connected'); this.innerHTML = '<a href=\"ch2.html\">Chapter 2</a>'; }
         }
         customElements.define('x-toc', Toc);
         const toc = document.querySelector('x-toc');
         document.getElementById('out').textContent =
           [toc instanceof Toc, toc instanceof HTMLElement, toc.made, log.join(' ')].join();",
        "toc.js",
        None,
    )
    .expect("the script runs");
    assert_eq!(
        body_html(&page),
        r#"<nav><x-toc data-open="yes"><a href="ch2.html">Chapter 2</a></x-toc></nav><p id="out">true,true,true,data-open:null=yes connected</p>"#
    );
}

#[test]
fn custom_elements_are_made_by_scripts_and_connected_when_inserted() {
    let mut page = page("<!doctype html><body><div id=host></div>");
    assert_eq!(
        eval(
            &mut page,
            "const log = [];
             class Card extends HTMLElement {
               static observedAttributes = ['title'];
               attributeChangedCallback(name, old, value) { log.push(`${this.id}.${name}=${value}`); }
               connectedCallback() { log.push(`${this.id} in`); }
             }
             customElements.define('x-card', Card);
             const made = new Card(); made.id = 'a';
             const created = document.createElement('X-CARD'); created.id = 'b';
             const out = [made instanceof Card, made.localName, created instanceof Card, made.isConnected, log.length];
             document.getElementById('host').append(made, created);
             const detached = document.createElement('div');
             detached.innerHTML = '<x-card id=c></x-card>';
             out.push(detached.firstChild instanceof Card, log.join(' '));
             document.body.appendChild(detached);
             document.getElementById('host').innerHTML = '<p><x-card id=d></x-card></p>';
             created.setAttribute('title', 'T');
             created.setAttribute('lang', 'en');
             out.push(log.join(' '), customElements.get('x-card') === Card, customElements.getName(Card));
             try { new (class extends HTMLElement {})(); } catch (error) { out.push(error.name); }
             return out.join('|')"
        ),
        "true|x-card|true|false|0|true|a in b in|a in b in c in d in b.title=T|true|x-card|TypeError"
    );
}

#[test]
fn a_custom_element_that_throws_is_reported_and_the_page_goes_on() {
    let mut page = page("<!doctype html><body><x-bad></x-bad><x-good></x-good><p id=out></p>");
    page.run_script(
        "customElements.define('x-bad', class extends HTMLElement { connectedCallback() { throw new Error('broken widget'); } });
         customElements.define('x-good', class extends HTMLElement { connectedCallback() { this.textContent = 'fine'; } });
         document.getElementById('out').textContent = 'went on';",
        "widgets.js",
        None,
    )
    .expect("an error in a callback is not the caller's");
    assert_eq!(
        body_html(&page),
        r#"<x-bad></x-bad><x-good>fine</x-good><p id="out">went on</p>"#
    );
    assert!(
        page.errors().iter().any(|error| error.contains("broken widget")),
        "{:?}",
        page.errors()
    );
}

#[test]
fn the_page_is_as_wide_as_the_window() {
    // mdBook shows its contents list only if `document.body.clientWidth` is
    // at least 1080; jQuery's window width is `documentElement.clientWidth`.
    let mut page = page("<!doctype html><body><p id=p>x</p>");
    assert_eq!(
        eval(
            &mut page,
            "return [document.documentElement.clientWidth === innerWidth, document.body.clientWidth === innerWidth,
                     innerWidth >= 1080, document.getElementById('p').clientWidth].join()"
        ),
        "true,true,true,0"
    );
}

/// `<base href>` is what every relative address on a page resolves against;
/// the page's own address stays what `location` says.
#[test]
fn relative_addresses_resolve_against_the_base_element() {
    let mut page = page(
        "<head><base href='/app/'><base href='/second/'></head><body><a id=a href=guide>x</a><img id=i src=pic.png>",
    );
    assert_eq!(
        eval(
            &mut page,
            "const $ = (id) => document.getElementById(id);
             return [document.baseURI, $('a').baseURI, $('a').href, $('a').pathname, $('i').src,
               new Request('data.json').url, location.href].join(' ')"
        ),
        "https://example.test/app/ https://example.test/app/ https://example.test/app/guide /app/guide \
         https://example.test/app/pic.png https://example.test/app/data.json https://example.test/dir/page.html?q=1#top"
    );
    // What the host is asked to fetch.
    eval(
        &mut page,
        "fetch('a.json').catch(() => {}); const x = new XMLHttpRequest(); x.open('GET', 'b.json'); x.send(); fetch('/c.json').catch(() => {})",
    );
    let urls: Vec<String> = page.take_requests().into_iter().map(|request| request.url).collect();
    assert_eq!(
        urls,
        [
            "https://example.test/app/a.json",
            "https://example.test/app/b.json",
            "https://example.test/c.json"
        ]
    );
}

#[test]
fn the_base_follows_what_scripts_do_to_it() {
    let mut page = page("<head></head><body><a id=a href=x>x</a>");
    let mut href = |script: &str| {
        eval(
            &mut page,
            &format!("{script}; return document.getElementById('a').href"),
        )
    };
    let plain = "https://example.test/dir/x";
    assert_eq!(href(""), plain);
    // Not in the document yet, then in it.
    assert_eq!(
        href("window.b = document.createElement('base'); b.setAttribute('href', '/one/')"),
        plain
    );
    assert_eq!(href("document.head.append(b)"), "https://example.test/one/x");
    assert_eq!(
        href("b.setAttribute('href', 'https://other.test/two/')"),
        "https://other.test/two/x"
    );
    // The first with an address wins, wherever it was made.
    assert_eq!(
        href("document.head.insertAdjacentHTML('afterbegin', '<base target=_top><base href=/three/>')"),
        "https://example.test/three/x"
    );
    assert_eq!(
        href("document.querySelector('base[href]').remove()"),
        "https://other.test/two/x"
    );
    // An address that does not parse, or has no meaning as a base, is no base.
    assert_eq!(href("b.setAttribute('href', 'https://')"), plain);
    assert_eq!(href("b.setAttribute('href', 'data:text/plain,x')"), plain);
    assert_eq!(href("b.remove()"), plain);
    // The base itself is relative to the page's address, which pushState changes.
    assert_eq!(
        href("b.setAttribute('href', 'sub/'); document.head.append(b); history.pushState(null, '', '/moved/here')"),
        "https://example.test/moved/sub/x"
    );
}
