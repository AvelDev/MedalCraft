#!/usr/bin/env bash
# Makes the package for Linux: one AppImage and its checksum.
#   scripts/package-linux.sh <folder> [--exe <ready program>] [--ffmpeg <folder from fetch-ffmpeg.sh>]
# The program needs the glibc of the system it was built on, or a newer one: build on the oldest supported.
set -euo pipefail

tool=https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage
tool_sha256=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
runtime=https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
runtime_sha256=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
# Without `cloud`: the community and Google Drive have no public server yet.
features=medalcraft-desktop/gui
id=io.github.aveldev.MedalCraft

out= exe= ffmpeg=
while [ $# -gt 0 ]; do
    case $1 in
    --exe) exe=$2 && shift ;;
    --ffmpeg) ffmpeg=$2 && shift ;;
    *) out=$1 ;;
    esac
    shift
done
[ -n "$out" ] || { echo "usage: $0 <folder> [--exe <file>] [--ffmpeg <folder>]" >&2; exit 2; }
mkdir -p "$out"
out=$(realpath "$out")
[ -z "$exe" ] || exe=$(realpath "$exe")
[ -z "$ffmpeg" ] || ffmpeg=$(realpath "$ffmpeg")
cd "$(dirname "$0")/.."

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fetch() { # url, sha256, file
    curl -fsSL "$1" -o "$3"
    echo "$2  $3" | sha256sum --check --quiet
    chmod +x "$3"
}

cargo metadata --format-version 1 --locked --filter-platform x86_64-unknown-linux-gnu \
    --features "$features" >"$work/metadata.json"
read -r version target < <(python3 -c '
import json, sys
m = json.load(open(sys.argv[1]))
print(next(p["version"] for p in m["packages"] if p["name"] == "medalcraft-desktop"), m["target_directory"])
' "$work/metadata.json")
if [ -z "$exe" ]; then
    # Texts of errors keep the places in the sources; they must not name folders of this computer.
    cargo=${CARGO_HOME:-$HOME/.cargo}
    cargo build --release -p medalcraft-desktop --features gui --locked \
        --config "target.x86_64-unknown-linux-gnu.rustflags=['--remap-path-prefix=$cargo=cargo','--remap-path-prefix=$PWD=medalcraft','--remap-path-prefix=$target=target']"
    exe=$target/release/medalcraft-desktop
fi

if grep -aqF -e "${CARGO_HOME:-$HOME/.cargo}" -e "$PWD/" -e "$target/" "$exe"; then
    echo "the program names a folder of this computer" >&2
    exit 1
fi

app=$work/AppDir
licences=$app/usr/share/licenses/medalcraft
mkdir -p "$app/usr/bin" "$licences"
install -m 755 "$exe" "$app/usr/bin/medalcraft-desktop"
if [ -z "$ffmpeg" ]; then
    ffmpeg=$work/ffmpeg
    scripts/fetch-ffmpeg.sh "$ffmpeg"
fi
install -m 755 "$ffmpeg/ffmpeg" "$app/usr/bin/ffmpeg"
install -m 644 "$ffmpeg"/licenses/* "$licences"
install -m 644 LICENSE "$licences/LICENSE.txt"
install -Dm 644 docs/alfa.md "$app/usr/share/doc/medalcraft/Instrukcja.txt"
install -m 644 assets/licenses/nnnoiseless.txt assets/licenses/vosk.txt assets/fonts/*-LICENSE.txt "$licences"
install -m 644 design/prototype/assets/LUCIDE-LICENSE "$licences/Lucide-LICENSE.txt"
python3 scripts/crate-licenses.py "$licences/rust-crates.txt" <"$work/metadata.json"

install -Dm 644 packaging/linux/$id.desktop -t "$app/usr/share/applications"
install -Dm 644 packaging/linux/$id.metainfo.xml -t "$app/usr/share/metainfo"
install -Dm 644 apps/desktop/ui/logo.svg "$app/usr/share/icons/hicolor/scalable/apps/$id.svg"
ln -s usr/bin/medalcraft-desktop "$app/AppRun"
ln -s "usr/share/applications/$id.desktop" "$app/$id.desktop"
ln -s "usr/share/icons/hicolor/scalable/apps/$id.svg" "$app/$id.svg"
ln -s "$id.svg" "$app/.DirIcon"

fetch "$tool" "$tool_sha256" "$work/appimagetool"
fetch "$runtime" "$runtime_sha256" "$work/runtime"
name=MedalCraft-$version-x86_64.AppImage
rm -f "$out/$name"
# Without FUSE, so it works in a container too.
APPIMAGE_EXTRACT_AND_RUN=1 ARCH=x86_64 VERSION=$version \
    "$work/appimagetool" --no-appstream --runtime-file "$work/runtime" "$app" "$out/$name"
(cd "$out" && sha256sum "$name" >"$name.sha256" && cat "$name.sha256")
