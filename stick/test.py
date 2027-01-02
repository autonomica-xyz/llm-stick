#!/usr/bin/env python3
"""Fast, zero-dependency unit tests for llm-stick scripts and helpers.

    python3 stick/test.py

Runs without root, QEMU, or downloading GGUF models.
"""
import http.server
import json
import os
import pathlib
import stat
import subprocess
import sys
import tempfile
import threading
import unittest

TOP = pathlib.Path(__file__).resolve().parent.parent
STICK = TOP / "stick"
ROOTFS = STICK / "rootfs"


def run_sh(script, env=None):
    merged = os.environ.copy()
    if env:
        merged.update(env)
    return subprocess.run(
        ["sh", "-c", script],
        capture_output=True,
        text=True,
        env=merged,
    )


class TestShellSyntax(unittest.TestCase):
    def test_bash_scripts_syntax(self):
        for name in ("build.sh", "vm.sh", "write-usb.sh"):
            r = subprocess.run(["bash", "-n", str(STICK / name)], capture_output=True, text=True)
            self.assertEqual(r.returncode, 0, f"{name}: {r.stderr}")

    def test_posix_sh_scripts_syntax(self):
        scripts = [
            ROOTFS / "init",
            ROOTFS / "etc/rc",
            ROOTFS / "etc/udhcpc.script",
            ROOTFS / "lib/llm/common.sh",
            ROOTFS / "sbin/hotplug",
            ROOTFS / "sbin/llm-net",
            ROOTFS / "sbin/llm-serial",
            ROOTFS / "sbin/llm-serve",
            ROOTFS / "sbin/llm-status",
            ROOTFS / "sbin/llm-wifi",
            ROOTFS / "sbin/llm-wifi-sim",
        ]
        for p in scripts:
            r = subprocess.run(["sh", "-n", str(p)], capture_output=True, text=True)
            self.assertEqual(r.returncode, 0, f"{p.relative_to(TOP)}: {r.stderr}")


class TestCliFlags(unittest.TestCase):
    def test_help_exits_zero(self):
        for name in ("build.sh", "vm.sh", "write-usb.sh"):
            r = subprocess.run(["bash", str(STICK / name), "--help"], capture_output=True, text=True)
            self.assertEqual(r.returncode, 0, f"{name} --help failed: {r.stderr}")
            self.assertTrue(r.stdout.strip(), f"{name} --help printed nothing")

    def test_missing_option_argument(self):
        for script, flag in (
            ("build.sh", "--repo"),
            ("build.sh", "--out"),
            ("build.sh", "--set"),
            ("vm.sh", "--mem"),
            ("vm.sh", "--port"),
        ):
            r = subprocess.run(["bash", str(STICK / script), flag], capture_output=True, text=True)
            self.assertNotEqual(r.returncode, 0)
            self.assertIn("requires a value", r.stderr)

    def test_build_rejects_unknown_set_key(self):
        r = subprocess.run(["bash", str(STICK / "build.sh"), "--set", "BOGUS=1"], capture_output=True, text=True)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("unknown llm.conf key", r.stderr)

    def test_build_rejects_set_without_equals(self):
        r = subprocess.run(["bash", str(STICK / "build.sh"), "--set", "PORT"], capture_output=True, text=True)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("KEY=VALUE", r.stderr)

    def test_build_accepts_wifi_set_keys(self):
        r = subprocess.run(
            ["bash", str(STICK / "build.sh"), "--set", "WIFI_SSID=Studio", "--help"],
            capture_output=True,
            text=True,
        )
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertNotIn("unknown llm.conf key", r.stderr)

    def test_gui_build_flags_are_accepted(self):
        # The desktop GUI calls stick/build.sh with these flags and always supplies values.
        r = subprocess.run(
            [
                "bash",
                str(STICK / "build.sh"),
                "--out",
                "out/tiny.img",
                "--repo",
                "ggml-org/models",
                "--include",
                "tinyllamas/stories260K.gguf",
                "--remember-wifi",
                "--help",
            ],
            capture_output=True,
            text=True,
        )
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertNotIn("requires a value", r.stderr)
        self.assertNotIn("unknown option", r.stderr)

    def test_write_usb_rejects_missing_image_and_non_block_dev(self):
        with tempfile.TemporaryDirectory() as td:
            img = pathlib.Path(td) / "disk.img"
            r = subprocess.run(["bash", str(STICK / "write-usb.sh"), str(img), "/dev/null"], capture_output=True, text=True)
            self.assertNotEqual(r.returncode, 0)
            self.assertIn("not found", r.stderr)

            img.write_bytes(b"x")
            not_blk = pathlib.Path(td) / "notblk"
            not_blk.write_bytes(b"x")
            r = subprocess.run(["bash", str(STICK / "write-usb.sh"), str(img), str(not_blk)], capture_output=True, text=True)
            self.assertNotEqual(r.returncode, 0)
            self.assertIn("not a block device", r.stderr)


class TestLlmServeFunctions(unittest.TestCase):
    def _eval_conf(self, conf_bytes, model_name, warn=False):
        with tempfile.TemporaryDirectory() as td:
            state = pathlib.Path(td)
            (state / "llm.conf").write_bytes(conf_bytes)
            warn_arg = "warn" if warn else ""
            script = f"""
            STATE={state}
            LOGS={state}
            ev() {{ echo "EV:$*" >> "$LOGS/events"; }}
            LLM_SERVE_LIB_ONLY=1 . {ROOTFS / "sbin/llm-serve"}
            conf "{model_name}" {warn_arg}
            printf 'CTX=%s\nTHREADS=%s\nPORT=%s\nPARALLEL=%s\nMTP=%s\nAPI_KEY=%s\nMODEL=%s\nEXTRA_ARGS=%s\n'                 "$CTX" "$THREADS" "$PORT" "$PARALLEL" "$MTP" "$API_KEY" "$MODEL" "$EXTRA_ARGS"
            """
            r = run_sh(script)
            self.assertEqual(r.returncode, 0, r.stderr)
            out = dict(line.split("=", 1) for line in r.stdout.splitlines() if "=" in line)
            events = (state / "events").read_text().splitlines() if (state / "events").exists() else []
            return out, events

    def test_conf_no_trailing_newline_and_whitespace(self):
        # Last line intentionally has NO trailing newline
        raw = b"PORT = 9090\nAPI_KEY=abc==123"
        out, events = self._eval_conf(raw, "any-model", warn=True)
        self.assertEqual(out["PORT"], "9090")
        self.assertEqual(out["API_KEY"], "abc==123")
        self.assertEqual(events, [])

    def test_conf_sections_and_reset(self):
        raw = (
            b"PORT=8081\n"
            b"[Qwen4-35B-A3B-UD-IQ2_XXS]\n"
            b"EXTRA_ARGS=--min-p 0.01 --presence-penalty 1.5\n"
            b"MTP=0\n"
            b"[*]\n"
            b"PARALLEL=2\n"
        )
        out_iq2, _ = self._eval_conf(raw, "Qwen4-35B-A3B-UD-IQ2_XXS")
        self.assertEqual(out_iq2["PORT"], "8081")
        self.assertEqual(out_iq2["MTP"], "0")
        self.assertEqual(out_iq2["EXTRA_ARGS"], "--min-p 0.01 --presence-penalty 1.5")
        self.assertEqual(out_iq2["PARALLEL"], "2")

        out_q4, _ = self._eval_conf(raw, "Qwen4-35B-A3B-UD-Q4_K_XL")
        self.assertEqual(out_q4["MTP"], "")
        self.assertEqual(out_q4["EXTRA_ARGS"], "")
        self.assertEqual(out_q4["PARALLEL"], "2")

    def test_conf_ignores_wifi_keys_written_by_the_gui(self):
        raw = (
            b"PORT=8080\n"
            b"[*]\n"
            b"WIFI_SSID=Studio\n"
            b"WIFI_PSK=s3cretpass\n"
            b"WIFI_COUNTRY=DE\n"
        )
        out, events = self._eval_conf(raw, "any-model", warn=True)
        self.assertEqual(out["PORT"], "8080")
        self.assertEqual(events, [])

    def test_conf_numeric_validation(self):
        raw = b"PORT=70000\nPARALLEL=0\nCTX=abc\nTHREADS=0\nMTP=0\n"
        out, events = self._eval_conf(raw, "m", warn=True)
        self.assertEqual(out["PORT"], "8080")
        self.assertEqual(out["PARALLEL"], "1")
        self.assertEqual(out["CTX"], "")
        self.assertEqual(out["THREADS"], "")
        self.assertEqual(out["MTP"], "0")
        self.assertEqual(len(events), 4)

    def test_weigh_single_and_split_with_lazy_part(self):
        with tempfile.TemporaryDirectory() as td:
            d = pathlib.Path(td)
            single = d / "single.gguf"
            single.write_bytes(b"a" * 4096)

            p1 = d / "qwen-00001-of-00002.gguf"
            p2 = d / "qwen-00002-of-00002.gguf"
            p1.write_bytes(b"b" * 8192)
            p2.write_bytes(b"header per_layer_token_embd " + b"c" * 2000)

            script = f"""
            LLM_SERVE_LIB_ONLY=1 . {ROOTFS / "sbin/llm-serve"}
            weigh "{single}"
            echo "single $size $lazy"
            weigh "{p1}"
            echo "split $size $lazy"
            """
            r = run_sh(script)
            self.assertEqual(r.returncode, 0, r.stderr)
            lines = dict(line.split(" ", 1) for line in r.stdout.splitlines())
            self.assertEqual(lines["single"], "4096 0")
            self.assertEqual(lines["split"], f"8192 {p2.stat().st_size}")

    def test_fits_logic(self):
        script = f"""
        LLM_SERVE_LIB_ONLY=1 . {ROOTFS / "sbin/llm-serve"}
        CTX='' train=131072 room=65536
        fits && echo "ok1" || echo "no1"
        CTX='' train=131072 room=16384
        fits && echo "ok2" || echo "no2"
        CTX='' train=16384 room=16384
        fits && echo "ok3" || echo "no3"
        CTX=8192 train=131072 room=8192
        fits && echo "ok4" || echo "no4"
        """
        r = run_sh(script)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(r.stdout.splitlines(), ["ok1", "no2", "ok3", "ok4"])


class _MockServer(http.server.BaseHTTPRequestHandler):
    health_status = "ok"
    require_key = None
    include_timings = True
    capital_answer = "Paris"

    def log_message(self, fmt, *args):
        pass

    def _auth_ok(self):
        if self.require_key and self.headers.get("Authorization") != f"Bearer {self.require_key}":
            self.send_response(401)
            self.end_headers()
            return False
        return True

    def do_GET(self):
        if self.path == "/health":
            self._send_json({"status": self.health_status})
            return
        if not self._auth_ok():
            return
        if self.path == "/v1/models":
            self._send_json({"data": [{"id": "test-model"}]})
            return
        self.send_response(404)
        self.end_headers()

    def do_POST(self):
        if not self._auth_ok():
            return
        length = int(self.headers.get("Content-Length", "0"))
        body = json.loads(self.rfile.read(length))
        if body.get("stream"):
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            for tok in ("1 ", "2 ", "3 ", "4 ", "5 ", "6"):
                chunk = {"choices": [{"delta": {"content": tok}}]}
                self.wfile.write(f"data: {json.dumps(chunk)}\n\n".encode())
            self.wfile.write(b"data: [DONE]\n\n")
            return

        prompt = body["messages"][0]["content"]
        if "capital of France" in prompt:
            self._send_json({"choices": [{"message": {"content": self.capital_answer}}]})
            return

        reply = {
            "choices": [{"message": {"content": "A CPU cache stores recently used data."}}],
            "usage": {"prompt_tokens": 12, "completion_tokens": 42},
        }
        if self.include_timings:
            reply["timings"] = {
                "prompt_n": 12,
                "prompt_per_second": 120.5,
                "predicted_n": 42,
                "predicted_per_second": 15.2,
            }
        self._send_json(reply)

    def _send_json(self, obj):
        raw = json.dumps(obj).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)


class TestCheckPy(unittest.TestCase):
    def _run_with_server(self, extra_args=(), **attrs):
        handler = type("H", (_MockServer,), attrs)
        srv = http.server.HTTPServer(("127.0.0.1", 0), handler)
        t = threading.Thread(target=srv.serve_forever, daemon=True)
        t.start()
        try:
            url = f"http://127.0.0.1:{srv.server_address[1]}"
            return subprocess.run(
                [sys.executable, str(STICK / "check.py"), url, *extra_args],
                capture_output=True,
                text=True,
            )
        finally:
            srv.shutdown()
            srv.server_close()

    def test_happy_path_and_api_key(self):
        r = self._run_with_server(extra_args=("--key", "secret123"), require_key="secret123")
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertIn("ok    GET /health: ok", r.stdout)
        self.assertIn("ok    speed: prompt 12 tokens", r.stdout)

    def test_wall_clock_fallback_without_timings(self):
        r = self._run_with_server(include_timings=False)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertIn("wall-clock", r.stdout)

    def test_non_ok_health_fails(self):
        r = self._run_with_server(health_status="loading model")
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("FAIL  GET /health", r.stdout)

    def test_missing_url_scheme_rejected(self):
        r = subprocess.run([sys.executable, str(STICK / "check.py"), "127.0.0.1:8080"], capture_output=True, text=True)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("http://", r.stderr)


if __name__ == "__main__":
    unittest.main()
