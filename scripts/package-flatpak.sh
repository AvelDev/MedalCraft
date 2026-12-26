#!/usr/bin/env bash
# Makes the Flatpak package from the last commit: one file and its checksum.
#   scripts/package-flatpak.sh <folder> [--jobs <n>] [--sources-only]
# Needs flatpak, flatpak-builder, git and python3 3.11, and the runtime from Flathub, see docs/development.md.
# With `--sources-only` it stops at the manifest with everything that the build reads.
set -euo pipefail

id=io.github.aveldev.MedalCraft
out= jobs= only=
while [ $# -gt 0 ]; do
    case $1 in
    --jobs) jobs=$2 && shift ;;
    --sources-only) only=1 ;;
    *) out=$1 ;;
    esac
    shift
done
[ -n "$out" ] || { echo "usage: $0 <folder> [--jobs <n>] [--sources-only]" >&2; exit 2; }
mkdir -p "$out"
out=$(realpath "$out")
cd "$(dirname "$0")/.."

[ -z "$(git status --porcelain)" ] || echo "warning: changes without a commit are left out" >&2
version=$(git show HEAD:Cargo.toml | sed -n 's/^version = "\(.*\)"$/\1/p' | head -n 1)
[ -n "$version" ] || { echo "no version in Cargo.toml" >&2; exit 1; }
git show "HEAD:packaging/linux/$id.metainfo.xml" | grep -qF "<release version=\"$version\"" ||
    echo "warning: the metadata do not list the version $version" >&2

# Next to the result: the build needs a few GB, more than /tmp often has.
work=$(mktemp -d "$out/flatpak.XXXXXX")
trap 'rm -rf "$work"' EXIT
git archive --format=tar --output "$work/medalcraft.tar" HEAD
git show "HEAD:packaging/flatpak/$id.yml" >"$work/$id.yml"
git show HEAD:Cargo.lock >"$work/Cargo.lock"
python3 scripts/cargo-sources.py "$work/Cargo.lock" "$work/cargo-sources.json"
if [ -n "$only" ]; then
    rm -rf "$out/flatpak"
    mv "$work" "$out/flatpak"
    trap - EXIT
    echo "$out/flatpak"
    exit
fi

name=MedalCraft-$version-x86_64.flatpak
(cd "$work" && flatpak-builder ${jobs:+--jobs="$jobs"} --disable-rofiles-fuse --force-clean \
    --state-dir=state --repo=repo build "$id.yml")
rm -f "$out/$name"
flatpak build-bundle --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo \
    "$work/repo" "$out/$name" "$id"
(cd "$out" && sha256sum "$name" >"$name.sha256" && cat "$name.sha256")
