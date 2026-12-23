"""Collects the licence texts of the Rust crates inside the program. Used by
package-linux.sh; crate-licenses.ps1 does the same for Windows.
Usage: cargo metadata ... | crate-licenses.py <file>"""
import json
import re
import sys
from pathlib import Path

metadata = json.load(sys.stdin)
nodes = {n["id"]: n for n in metadata["resolve"]["nodes"]}
packages = {p["id"]: p for p in metadata["packages"]}

# From the program along normal dependencies; the others do not get into it.
todo = [i for i, p in packages.items() if p["name"] == "medalcraft-desktop"]
seen = set()
while todo:
    crate = todo.pop()
    if crate in seen:
        continue
    seen.add(crate)
    for d in nodes[crate]["deps"]:
        if any(k["kind"] is None for k in d["dep_kinds"]):
            todo.append(d["pkg"])

used = [packages[i] for i in seen if packages[i]["source"]]
used.sort(key=lambda p: (p["name"], p["version"]))
text = ["Rust crates inside MedalCraft and their licences\n"]
for p in used:
    text.append(f"\n{'=' * 80}\n{p['name']} {p['version']}: {p['license']}\n{p['repository']}\n")
    for f in sorted(Path(p["manifest_path"]).parent.iterdir()):
        if f.is_file() and re.match(r"(LICEN[CS]E|COPYING|NOTICE|UNLICENSE)", f.name, re.I):
            text.append(f"\n--- {f.name}\n{f.read_text('utf-8', 'replace').strip()}\n")
Path(sys.argv[1]).write_text("".join(text), "utf-8", newline="\n")
print(f"licences of {len(used)} crates")
