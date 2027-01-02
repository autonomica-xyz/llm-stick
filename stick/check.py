#!/usr/bin/env python3
"""Checks a running llm-stick (or any llama-server) over the network and measures its speed.

    stick/check.py http://192.168.1.50:8080 [--key KEY] [--tokens 256]

Exit status 0 when every check passes.
"""
import argparse
import json
import sys
import time
import urllib.error
import urllib.request

PROMPT = "Explain how a CPU cache works, in about 200 words."


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("url", help="base URL, e.g. http://192.168.1.50:8080")
    ap.add_argument("--key", help="API key, when the server has one")
    ap.add_argument("--tokens", type=int, default=256, help="tokens to generate in the speed test")
    args = ap.parse_args()
    base = args.url.rstrip("/")
    if not base.startswith(("http://", "https://")):
        ap.error(f"URL must start with http:// or https:// (got {args.url!r})")
    headers = {"Content-Type": "application/json"}
    if args.key:
        headers["Authorization"] = "Bearer " + args.key

    def call(path, body=None, timeout=900):
        req = urllib.request.Request(base + path, headers=headers,
                                     data=None if body is None else json.dumps(body).encode())
        return urllib.request.urlopen(req, timeout=timeout)

    failed = []

    def check(name, fn):
        try:
            print(f"ok    {name}: {fn()}")
        except Exception as e:  # report every failing check, then exit non-zero
            failed.append(name)
            print(f"FAIL  {name}: {e}")

    def health():
        status = json.load(call("/health", timeout=10))["status"]
        if status != "ok":
            raise ValueError(f"unexpected health status {status!r}")
        return status

    def models():
        return ", ".join(m["id"] for m in json.load(call("/v1/models", timeout=10))["data"])

    def short_answer():
        r = json.load(call("/v1/chat/completions", {
            "messages": [{"role": "user", "content": "What is the capital of France? Answer with one word."}],
            "max_tokens": 16, "temperature": 0, "reasoning_effort": "off"}))
        text = r["choices"][0]["message"]["content"].strip()
        if "paris" not in text.lower():
            raise ValueError(f"unexpected answer {text!r}")
        return repr(text)

    def stream():
        t0 = time.monotonic()
        first = None
        n = 0
        with call("/v1/chat/completions", {
                "messages": [{"role": "user", "content": "Count from 1 to 20, digits only, separated by spaces."}],
                "max_tokens": 64, "temperature": 0, "reasoning_effort": "off", "stream": True}) as r:
            for line in r:
                if not line.startswith(b"data: ") or line.strip() == b"data: [DONE]":
                    continue
                if json.loads(line[6:])["choices"][0]["delta"].get("content"):
                    n += 1
                    if first is None:
                        first = time.monotonic() - t0
        if n < 5:
            raise ValueError(f"only {n} content chunks")
        return f"{n} chunks, first after {first:.2f} s"

    def speed():
        t0 = time.monotonic()
        r = json.load(call("/v1/chat/completions", {
            "messages": [{"role": "user", "content": PROMPT}],
            "max_tokens": args.tokens, "temperature": 0, "reasoning_effort": "off"}))
        elapsed = max(time.monotonic() - t0, 1e-6)
        t = r.get("timings")
        if t and "prompt_per_second" in t and "predicted_per_second" in t:
            return (f"prompt {t['prompt_n']} tokens at {t['prompt_per_second']:.1f} tok/s, "
                    f"generation {t['predicted_n']} tokens at {t['predicted_per_second']:.1f} tok/s")
        usage = r.get("usage") or {}
        comp = usage.get("completion_tokens")
        if comp:
            return f"generation {comp} tokens in {elapsed:.2f} s ({comp / elapsed:.1f} tok/s wall-clock)"
        return f"completed in {elapsed:.2f} s (no timings or token usage in reply)"

    check("GET /health", health)
    check("GET /v1/models", models)
    check("POST /v1/chat/completions", short_answer)
    check("POST /v1/chat/completions, streaming", stream)
    check("speed", speed)
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
