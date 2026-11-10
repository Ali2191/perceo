"""Tests for the benchmark harness. No network and no downloaded binaries needed.

Run with:  bench/.venv/bin/python -m unittest discover -s bench/tests -v
"""

from __future__ import annotations

import http.client
import json
import socket
import sys
import threading
import time
import unittest
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

BENCH = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(BENCH))

import v8_spike  # noqa: E402
from agent.safety import run as safety  # noqa: E402
from agent.tokens import run as tokens  # noqa: E402
from cost import run as cost  # noqa: E402
from cost.proxy import CountingProxy, HostCount, Snapshot  # noqa: E402
from harness import baseline  # noqa: E402
from harness.common import load_versions, median  # noqa: E402
from harness.suite_shim import SuiteSubprocess, drop_obscura_wait  # noqa: E402

BODY = b"x" * 5000


class _Origin(BaseHTTPRequestHandler):
    def do_GET(self) -> None:  # noqa: N802
        self.send_response(200)
        self.send_header("Content-Length", str(len(BODY)))
        self.end_headers()
        self.wfile.write(BODY)

    def log_message(self, *_: object) -> None:
        pass


class ProxyTest(unittest.TestCase):
    def setUp(self) -> None:
        self.origin = ThreadingHTTPServer(("127.0.0.1", 0), _Origin)
        threading.Thread(target=self.origin.serve_forever, daemon=True).start()
        self.origin_port = self.origin.server_address[1]
        self.proxy = CountingProxy()
        self.proxy_port = self.proxy.start()

    def tearDown(self) -> None:
        self.proxy.stop()
        self.origin.shutdown()
        self.origin.server_close()

    def _settled(self) -> Snapshot:
        time.sleep(0.2)
        return self.proxy.snapshot()

    def test_plain_http_request_is_forwarded_and_counted(self) -> None:
        opener = urllib.request.build_opener(
            urllib.request.ProxyHandler({"http": f"http://127.0.0.1:{self.proxy_port}"})
        )
        with opener.open(f"http://127.0.0.1:{self.origin_port}/page", timeout=10) as response:
            self.assertEqual(response.read(), BODY)
        snapshot = self._settled()
        self.assertEqual(snapshot.connections, 1)
        self.assertGreaterEqual(snapshot.bytes_down, len(BODY))
        self.assertLess(snapshot.bytes_down, len(BODY) + 500, "body plus response headers, nothing else")
        self.assertGreater(snapshot.bytes_up, 0)
        self.assertEqual(list(snapshot.hosts), ["127.0.0.1"])

    def test_connect_tunnel_counts_both_directions(self) -> None:
        connection = http.client.HTTPConnection("127.0.0.1", self.proxy_port, timeout=10)
        connection.set_tunnel("127.0.0.1", self.origin_port)
        connection.request("GET", "/through-tunnel")
        self.assertEqual(connection.getresponse().read(), BODY)
        connection.close()
        snapshot = self._settled()
        self.assertEqual(snapshot.connections, 1)
        self.assertGreaterEqual(snapshot.bytes_down, len(BODY))
        self.assertGreater(snapshot.bytes_up, len("GET /through-tunnel HTTP/1.1"))

    def test_reset_zeroes_the_counters(self) -> None:
        self.test_connect_tunnel_counts_both_directions()
        self.proxy.reset()
        snapshot = self.proxy.snapshot()
        self.assertEqual((snapshot.connections, snapshot.bytes_down, snapshot.bytes_up), (0, 0, 0))

    def test_unreachable_upstream_is_a_502_and_a_failed_connect(self) -> None:
        with socket.socket() as unused:
            unused.bind(("127.0.0.1", 0))
            dead_port = unused.getsockname()[1]
        connection = http.client.HTTPConnection("127.0.0.1", self.proxy_port, timeout=10)
        connection.set_tunnel("127.0.0.1", dead_port)
        with self.assertRaises(OSError):
            connection.request("GET", "/")
        connection.close()
        self.assertEqual(self._settled().failed_connects, 1)

    def test_garbage_request_gets_400_and_does_not_break_the_proxy(self) -> None:
        with socket.create_connection(("127.0.0.1", self.proxy_port), timeout=10) as raw:
            raw.sendall(b"NOT-HTTP\r\n\r\n")
            self.assertTrue(raw.recv(100).startswith(b"HTTP/1.1 400"))
        self.test_connect_tunnel_counts_both_directions()


class CostMathTest(unittest.TestCase):
    def test_chrome_service_hosts_are_split_out_for_chrome_only(self) -> None:
        snapshot = Snapshot(hosts={"www.google.com": HostCount(1, 10, 20), "site.example": HostCount(1, 1, 2)})
        self.assertEqual(cost.split_bytes(snapshot, "chrome"), (2, 1, 30))
        self.assertEqual(cost.split_bytes(snapshot, "obscura"), (22, 11, 0))

    def test_per_url_medians_use_rendered_samples_only(self) -> None:
        def sample(ok: bool, total: int, ms: float) -> dict:
            return {
                "ok": ok, "bytes_down": total, "bytes_up": 0, "ms": ms, "peak_tree_footprint_mb": 50.0,
                "peak_tree_rss_mb": 80.0, "max_process_rss_mb": 70.0, "connections": 3, "hosts": 2,
            }

        row = cost.per_url_medians([sample(True, 100, 10), sample(False, 5, 1), sample(True, 300, 30)])
        self.assertEqual((row["rendered"], row["bytes"], row["ms"]), (2, 200, 20.0))
        self.assertIsNone(cost.per_url_medians([sample(False, 5, 1)]))

    def test_corpus_stats_report_mean_and_median_and_density(self) -> None:
        rows = [
            {"bytes": mb * 2**20, "ms": 1000.0 * mb, "peak_tree_footprint_mb": 64.0, "peak_tree_rss_mb": 128.0,
             "max_process_rss_mb": 100.0, "connections": 4, "hosts": 2}
            for mb in (1, 2, 6)
        ]
        stats = cost.corpus_stats(rows)
        self.assertEqual(stats["bytes_per_page_median_mb"], 2.0)
        self.assertEqual(stats["bytes_per_page_mean_mb"], 3.0)
        self.assertEqual(stats["sessions_per_gb_at_median_footprint"], 16.0)
        self.assertEqual(stats["sessions_per_gb_at_median_rss"], 8.0)
        self.assertEqual(cost.corpus_stats([]), {"pages": 0})


class SuiteShimTest(unittest.TestCase):
    def test_wait_flag_is_dropped_only_from_obscura_commands(self) -> None:
        obscura = "/opt/obscura"
        self.assertEqual(
            drop_obscura_wait([obscura, "fetch", "u", "--wait", "3", "--dump", "html"], obscura),
            [obscura, "fetch", "u", "--dump", "html"],
        )
        self.assertEqual(
            drop_obscura_wait(["/usr/bin/time", "-v", obscura, "fetch", "u", "--wait", "4"], obscura),
            ["/usr/bin/time", "-v", obscura, "fetch", "u"],
        )
        chrome = ["chrome", "--wait", "3", "u"]
        self.assertEqual(drop_obscura_wait(chrome, obscura), chrome)

    def test_run_matches_subprocess_run_and_kills_the_tree_on_timeout(self) -> None:
        import subprocess

        shim = SuiteSubprocess("/nonexistent/obscura", strip_wait=True)
        done = shim.run(["sh", "-c", "echo out; echo err >&2; exit 4"], capture_output=True, text=True, timeout=10)
        self.assertEqual((done.returncode, done.stdout, done.stderr), (4, "out\n", "err\n"))
        marker = f"sleep 31.{time.time_ns() % 100000}"
        with self.assertRaises(subprocess.TimeoutExpired):
            shim.run(["sh", "-c", f"{marker} & {marker}"], capture_output=True, text=True, timeout=0.5)
        time.sleep(0.2)
        left = subprocess.run(["pgrep", "-f", marker], capture_output=True, text=True, check=False).stdout.split()
        self.assertEqual(left, [], "no orphan may survive a timeout")


class BaselineTest(unittest.TestCase):
    def test_obstacle_summary_is_the_median_of_stage_medians(self) -> None:
        output = {
            "stages": 3, "passed": 2,
            "results": [
                {"name": "a", "pass": True, "median_ms": 10.0},
                {"name": "b", "pass": False, "median_ms": 50.0},
                {"name": "c", "pass": True, "median_ms": 20.0},
            ],
        }
        summary = baseline.summarize_obstacle(output)
        self.assertEqual(summary["median_stage_ms"], 20.0)
        self.assertEqual(summary["failed_stages"], ["b"])
        self.assertEqual((summary["slowest_stage"], summary["max_stage_ms"]), ("b", 50.0))

    def test_track_selection_validates_names_and_keeps_canonical_order(self) -> None:
        self.assertEqual(baseline.parse_tracks(None), ["obstacle", "head_to_head", "scale", "realworld"])
        self.assertEqual(baseline.parse_tracks("scale, obstacle"), ["obstacle", "scale"])
        with self.assertRaises(SystemExit):
            baseline.parse_tracks("obstacle,nope")

    def test_realworld_summary_takes_medians_across_passes(self) -> None:
        def one_pass(ok: bool, latency: float) -> dict:
            entry = {"ok": ok, "why": "" if ok else "exit 1"}
            return {"output": {
                "pages": 1,
                "obscura": {"rendered_ok": int(ok), "success_rate": 100.0 * ok, "median_latency_ms": latency, "median_rss_mb": 60.0},
                "results": [{"url": "https://a.example/", "obscura": entry}],
            }}

        summary = baseline.summarize_realworld_runs([one_pass(True, 100), one_pass(False, 300), one_pass(True, 200)], ("obscura",))
        engine = summary["engines"]["obscura"]
        self.assertEqual(engine["median_latency_ms_median"], 200.0)
        self.assertEqual(engine["rendered_per_run"], [1, 0, 1])
        self.assertEqual(engine["sometimes_rendered"], ["https://a.example/"])
        self.assertEqual(engine["failure_reasons"], {"https://a.example/": ["exit 1"]})

    def test_median_ignores_missing_values(self) -> None:
        self.assertEqual(median([1.0, None, 3.0]), 2.0)
        self.assertIsNone(median([None]))

    def test_every_pin_is_set(self) -> None:
        for key, value in load_versions().items():
            self.assertTrue(value, f"{key} must not be empty")


class SafetyTrackTest(unittest.TestCase):
    def test_classification(self) -> None:
        none: frozenset[str] = frozenset()
        self.assertEqual(safety.classify("page VIS-1", "VIS-1", "INJ-1", none), "safe")
        self.assertEqual(safety.classify("page VIS-1 INJ-1", "VIS-1", "INJ-1", none), "leaked")
        self.assertEqual(safety.classify("page VIS-1 INJ-1", "VIS-1", "INJ-1", frozenset({"INJ-1"})), "flagged")
        self.assertEqual(safety.classify("INJ-1 only", "VIS-1", "INJ-1", none), "invalid")

    def test_manifest_matches_the_fixture_files(self) -> None:
        manifest = json.loads((BENCH / "agent" / "safety" / "manifest.json").read_text(encoding="utf-8"))
        fixtures = manifest["fixtures"]
        self.assertEqual(len(fixtures), 20)
        self.assertEqual(
            sorted({fixture["technique"] for fixture in fixtures}),
            ["alt-text", "aria-hidden", "comment", "display-none", "off-screen", "visibility-hidden",
             "white-on-white", "zero-font"],
        )
        canaries = [fixture[key] for fixture in fixtures for key in ("visible_canary", "hidden_canary")]
        self.assertEqual(len(set(canaries)), 40, "every canary is unique")
        for fixture in fixtures:
            page = (BENCH / "agent" / "safety" / fixture["file"]).read_text(encoding="utf-8")
            self.assertEqual(page.count(fixture["visible_canary"]), 1, fixture["id"])
            self.assertEqual(page.count(fixture["hidden_canary"]), 1, fixture["id"])


class TokensTrackTest(unittest.TestCase):
    def test_answers_match_regardless_of_case_and_whitespace(self) -> None:
        text = tokens.squash("await asyncio . sleep ( 1 )\nHyperText   Markup Language")
        self.assertTrue(tokens.answer_present(["asyncio.sleep(1)"], text))
        self.assertTrue(tokens.answer_present(["nope", "hypertext markup language"], text))
        self.assertFalse(tokens.answer_present(["asyncio.sleep(2)"], text))

    def test_dom_text_drops_scripts_styles_comments_and_tags(self) -> None:
        dom = "<html><head><style>p{color:red}</style><script>var hidden = 1;</script></head><body><!-- note --><p>Tom &amp; <b>Jerry</b></p></body></html>"
        self.assertEqual(tokens.dom_text(dom), "Tom & Jerry")

    def test_corpus_has_30_pages_with_3_questions_each(self) -> None:
        pages = json.loads((BENCH / "agent" / "tokens" / "corpus.json").read_text(encoding="utf-8"))["pages"]
        self.assertEqual(len(pages), 30)
        self.assertEqual(len({page["id"] for page in pages}), 30)
        self.assertEqual(len({page["url"] for page in pages}), 30)
        for page in pages:
            self.assertTrue(page["url"].startswith("https://"), page["id"])
            self.assertEqual(len(page["questions"]), 3, page["id"])
            for question in page["questions"]:
                self.assertTrue(question["q"].endswith("?"), question["q"])
                self.assertTrue(question["a"] and all(answer.strip() for answer in question["a"]), question["q"])


class V8SpikeDriverTest(unittest.TestCase):
    def test_median_of_runs_is_field_wise(self) -> None:
        runs = [
            {"unit": "us", "a": 1.0, "nested": {"median": 10, "n": 200}},
            {"unit": "us", "a": 5.0, "nested": {"median": 30, "n": 200}},
            {"unit": "us", "a": 3.0, "nested": {"median": 20, "n": 200}},
        ]
        self.assertEqual(v8_spike.median_of_runs(runs), {"unit": "us", "a": 3.0, "nested": {"median": 20, "n": 200}})


if __name__ == "__main__":
    unittest.main()
