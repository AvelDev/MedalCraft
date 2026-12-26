"""Lists the crates of Cargo.lock as sources of Flatpak, which builds without the network.
Used by package-flatpak.sh.
Usage: cargo-sources.py <Cargo.lock> <cargo-sources.json>"""
import json
import sys
import tomllib
from pathlib import Path

REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"
CONFIG = """[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "cargo/vendor"
"""

sources = []
for p in tomllib.loads(Path(sys.argv[1]).read_text("utf-8"))["package"]:
    if "source" not in p:
        continue  # ours
    if p["source"] != REGISTRY:
        sys.exit(f"{p['name']}: only crates from crates.io can be packed, not {p['source']}")
    name, version, checksum = p["name"], p["version"], p["checksum"]
    folder = f"cargo/vendor/{name}-{version}"
    sources += [
        {
            "type": "archive",
            "archive-type": "tar-gzip",
            "url": f"https://static.crates.io/crates/{name}/{name}-{version}.crate",
            "sha256": checksum,
            "dest": folder,
        },
        {
            "type": "inline",
            "contents": json.dumps({"package": checksum, "files": {}}),
            "dest": folder,
            "dest-filename": ".cargo-checksum.json",
        },
    ]
sources.append(
    {"type": "inline", "contents": CONFIG, "dest": "cargo", "dest-filename": "config.toml"}
)
Path(sys.argv[2]).write_text(json.dumps(sources, indent=1) + "\n", "utf-8", newline="\n")
print(f"{len(sources) // 2} crates")
