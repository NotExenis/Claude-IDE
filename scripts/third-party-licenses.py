#!/usr/bin/env python3
"""Writes THIRD_PARTY_LICENSES.txt: the license text of every crate the app ships.

Run before a release and include the output with binaries (MIT and Apache-2.0 require the
notice to travel with copies). Needs `cargo` and a populated dependency cache
(`cargo fetch`). Usage:  python3 scripts/third-party-licenses.py > THIRD_PARTY_LICENSES.txt
"""
import json, os, subprocess, sys

# Windows defaults to cp1252: always read and write UTF-8.
sys.stdout.reconfigure(encoding="utf-8")

meta = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--format-version", "1", "--locked"], text=True, encoding="utf-8"))
byid = {p["id"]: p for p in meta["packages"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
workspace = set(meta["workspace_members"])

seen, stack = set(), list(workspace)
while stack:
    i = stack.pop()
    if i in seen:
        continue
    seen.add(i)
    for d in nodes[i]["deps"]:
        if all(k["kind"] == "dev" for k in d["dep_kinds"]):
            continue
        stack.append(d["pkg"])

NAMES = ("LICENSE", "COPYING", "NOTICE", "UNLICENSE")
out = []
missing = []
for i in sorted(seen - workspace, key=lambda i: (byid[i]["name"], byid[i]["version"])):
    p = byid[i]
    root = os.path.dirname(p["manifest_path"])
    texts = []
    for f in sorted(os.listdir(root)):
        if f.upper().startswith(NAMES) and os.path.isfile(os.path.join(root, f)):
            with open(os.path.join(root, f), encoding="utf-8", errors="replace") as fh:
                texts.append((f, fh.read().strip()))
    header = f"{p['name']} {p['version']}  ({p.get('license') or 'see license file'})"
    if not texts:
        missing.append(header)
    out.append("=" * 78 + "\n" + header + "\n" + "=" * 78)
    for f, t in texts:
        out.append(f"--- {f}\n{t}\n")
print("\n".join(out))
if missing:
    print(f"\n{len(missing)} crate(s) ship no license file; their SPDX license applies:", file=sys.stderr)
    for m in missing:
        print("  " + m, file=sys.stderr)
