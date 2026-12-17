//! Runs `perceo mcp` as an agent's client would: JSON-RPC over the
//! process's standard input and output.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

const PAGE: &str = "<!doctype html><title>Order status</title><main><h1>Order 1042</h1>\
<p>Shipped on Tuesday by courier.</p><a href=/track>Track the parcel</a></main>";
const TRACK: &str = "<!doctype html><title>Tracking</title><main><p>The parcel is in Lahore.</p></main>";

fn serve() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            thread::spawn(move || {
                let mut head = Vec::new();
                let mut byte = [0_u8; 1];
                while !head.ends_with(b"\r\n\r\n") {
                    if stream.read_exact(&mut byte).is_err() {
                        return;
                    }
                    head.push(byte[0]);
                }
                let body = if head.starts_with(b"GET /track ") { TRACK } else { PAGE };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
            });
        }
    });
    port
}

/// A running server and the lines it writes, read on a thread so that a
/// hung server fails the test instead of blocking it.
struct Server {
    child: Child,
    input: ChildStdin,
    lines: mpsc::Receiver<String>,
    next_id: u64,
}

impl Server {
    fn start(arguments: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_perceo"))
            .arg("mcp")
            .args(arguments)
            .env_remove("PERCEO_PROXY")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("the binary runs");
        let input = child.stdin.take().unwrap();
        let output: ChildStdout = child.stdout.take().unwrap();
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let Ok(line) = line else { return };
                if sender.send(line).is_err() {
                    return;
                }
            }
        });
        Self {
            child,
            input,
            lines,
            next_id: 1,
        }
    }

    fn send(&mut self, message: &Value) {
        writeln!(self.input, "{message}").unwrap();
        self.input.flush().unwrap();
    }

    /// Sends a request and returns its response; every line on stdout must be JSON-RPC.
    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        loop {
            let line = self
                .lines
                .recv_timeout(Duration::from_secs(60))
                .unwrap_or_else(|_| panic!("no answer to {method} within 60 s"));
            let message: Value = serde_json::from_str(&line)
                .unwrap_or_else(|err| panic!("stdout carried a line that is not JSON ({err}): {line}"));
            assert_eq!(message["jsonrpc"], "2.0", "{line}");
            if message["id"] == json!(id) {
                return message;
            }
        }
    }

    /// Calls a tool; returns its text and whether it is an error.
    fn call(&mut self, tool: &str, arguments: Value) -> (String, bool) {
        let response = self.request("tools/call", json!({ "name": tool, "arguments": arguments }));
        let result = &response["result"];
        assert!(result.is_object(), "{tool}: {response}");
        let text = result["content"][0]["text"].as_str().unwrap_or_default().to_owned();
        // Every answer, failures included, ends with what it costs to read.
        let footer = text.lines().last().unwrap_or_default();
        let count = footer
            .strip_prefix("tokens ")
            .and_then(|rest| rest.strip_suffix(" (cl100k)"))
            .and_then(|count| count.parse::<usize>().ok());
        assert!(count.is_some_and(|count| count > 0), "{tool}: no token count in {text}");
        (text, result["isError"] == json!(true))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn an_agent_can_list_the_tools_open_a_page_find_and_click() {
    let port = serve();
    let mut server = Server::start(&["--allow-private-network"]);
    let initialized = server.request(
        "initialize",
        json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "test-client", "version": "0" }
        }),
    );
    let result = &initialized["result"];
    assert_eq!(result["serverInfo"]["name"], "perceo", "{initialized}");
    assert!(result["capabilities"]["tools"].is_object(), "{initialized}");
    assert!(result["instructions"].as_str().unwrap().contains("find(query)"));
    server.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));

    let listed = server.request("tools/list", json!({}));
    let tools = listed["result"]["tools"].as_array().unwrap();
    let mut names: Vec<&str> = tools.iter().map(|tool| tool["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "click",
            "close",
            "extract",
            "fill",
            "find",
            "open",
            "press_key",
            "scroll",
            "snapshot",
            "wait_for_text"
        ]
    );
    let click = tools.iter().find(|tool| tool["name"] == "click").unwrap();
    assert_eq!(click["inputSchema"]["required"], json!(["ref"]), "{click}");

    let (opened, error) = server.call(
        "open",
        json!({ "url": format!("http://127.0.0.1:{port}/"), "level": 1 }),
    );
    assert!(!error, "{opened}");
    assert!(opened.starts_with("page p1 · read statically\n"), "{opened}");
    let link = opened
        .lines()
        .find(|line| line.contains("Track the parcel"))
        .and_then(|line| line.split_whitespace().next())
        .unwrap()
        .to_owned();

    let (found, error) = server.call("find", json!({ "query": "when was it shipped" }));
    assert!(!error && found.contains("Shipped on Tuesday"), "{found}");

    // `call` checks the token count under every answer; these three tools are called for that.
    let (text, error) = server.call("snapshot", json!({ "level": 2 }));
    assert!(!error && text.contains("by courier"), "{text}");
    let schema = json!({ "properties": { "order": { "type": "string", "selector": "h1" } } });
    let (extracted, error) = server.call("extract", json!({ "schema": schema }));
    assert!(!error && extracted.contains("Order 1042"), "{extracted}");
    let (refused, error) = server.call("fill", json!({ "ref": link, "value": "x" }));
    assert!(error, "a link cannot be filled: {refused}");

    let (waited, error) = server.call("wait_for_text", json!({ "text": "shipped on tuesday", "timeout": 1 }));
    assert!(!error && waited.contains("(waited 0.0 s)"), "{waited}");
    let (refused, error) = server.call("wait_for_text", json!({ "text": "Delivered" }));
    assert!(error && refused.contains("is not on the page"), "{refused}");
    let (refused, error) = server.call("scroll", json!({}));
    assert!(error && refused.contains("without scrolling"), "{refused}");
    let (refused, error) = server.call("press_key", json!({ "key": "Escape" }));
    assert!(error && refused.contains("does nothing without scripts"), "{refused}");

    let (clicked, error) = server.call("press_key", json!({ "key": "Enter", "ref": link }));
    assert!(!error, "{clicked}");
    assert!(clicked.contains("title Tracking"), "{clicked}");

    let (refused, error) = server.call("click", json!({ "ref": "zz99" }));
    assert!(error, "a bad reference is an error result: {refused}");
    assert!(refused.contains("no element has the reference"), "{refused}");

    let (closed, error) = server.call("close", json!({ "page": "p1" }));
    assert!(!error && closed.starts_with("closed p1; open pages: none"), "{closed}");
}

#[test]
fn bad_options_stop_the_server_with_a_reason() {
    let output = Command::new(env!("CARGO_BIN_EXE_perceo"))
        .args(["mcp", "--proxy", "not a proxy"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.starts_with("perceo mcp: "), "{stderr}");
    assert!(output.stdout.is_empty());
}
