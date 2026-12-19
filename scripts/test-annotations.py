#!/usr/bin/env python3
"""Turns failing `cargo test` output (stdin) into GitHub Actions error annotations.

One annotation per failing test (GitHub shows at most 10 per step), with the first lines of
its panic message, so a failure can be read on the run page without opening the logs.
"""
import re
import sys

text = sys.stdin.read()
blocks = re.findall(r"^---- (\S+) stdout ----\n(.*?)(?=^---- |\n\nfailures:|\Z)", text, re.S | re.M)
if not blocks:
    # A build error or a crash before any test summary: report the last lines instead.
    blocks = [("cargo test", "\n".join(text.strip().splitlines()[-15:]))]
for name, body in blocks[:10]:
    lines = [l for l in body.strip().splitlines() if l.strip()][:12]
    message = "\n".join(lines).replace("%", "%25").replace("\r", "").replace("\n", "%0A")
    # Property values must also escape ':' and ',' (test names contain "::").
    title = f"failed: {name}".replace("%", "%25").replace(":", "%3A").replace(",", "%2C")
    print(f"::error title={title}::{message}")
