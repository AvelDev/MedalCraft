#!/usr/bin/env bash
# Puts the pinned FFmpeg for Linux and its licence into a folder.
#   scripts/fetch-ffmpeg.sh <folder> [--with-probe] [--archive <downloaded tar.xz>]
#   scripts/fetch-ffmpeg.sh <folder> --source    its source code, for the release page
# Changing the version: update the values here and in assets/licenses/ffmpeg-linux.txt.
set -euo pipefail

build=n9.0.2-39-g7adfbe40dc
commit=7adfbe40dc
# The builds from the end of a month are kept for two years.
release=autobuild-2026-10-31-12-59
name=ffmpeg-$build-linux64-gpl-9.0
url=https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/$release/$name.tar.xz
sha256=73e29a56974ae5a651133a04584c7483b21afe941e17dc91d79814a758b608d3

to= probe= archive= source=
while [ $# -gt 0 ]; do
    case $1 in
    --with-probe) probe=1 ;; # needed only by the tests
    --archive) archive=$2 && shift ;;
    --source) source=1 ;;
    *) to=$1 ;;
    esac
    shift
done
[ -n "$to" ] || { echo "usage: $0 <folder> [--with-probe] [--archive <file>] [--source]" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$to"

if [ -n "$source" ]; then
    # GitHub makes this archive on request, so its checksum may change; the commit does not.
    file=$to/ffmpeg-$commit.tar.gz
    curl -fsSL "https://github.com/FFmpeg/FFmpeg/archive/$commit.tar.gz" -o "$file"
    tar -tzf "$file" >/dev/null
    echo "$file"
    exit
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
if [ -z "$archive" ]; then
    archive=$work/ffmpeg.tar.xz
    curl -fsSL "$url" -o "$archive"
fi
echo "$sha256  $archive" | sha256sum --check --quiet
tar -xJf "$archive" -C "$work" "$name/bin" "$name/LICENSE.txt"

install -m 755 "$work/$name/bin/ffmpeg" "$to/ffmpeg"
[ -z "$probe" ] || install -m 755 "$work/$name/bin/ffprobe" "$to/ffprobe"
mkdir -p "$to/licenses"
install -m 644 "$here/../assets/licenses/ffmpeg-linux.txt" "$to/licenses/ffmpeg.txt"
install -m 644 "$work/$name/LICENSE.txt" "$to/licenses/ffmpeg-LICENSE.txt"

# What the recorder needs; a build without it would fail only at the user's computer.
about=$("$to/ffmpeg" -hide_banner -version)
case $about in *--enable-nonfree*) echo "this FFmpeg may not be distributed" >&2; exit 1 ;; esac
echo "$about" >"$to/licenses/ffmpeg-build.txt"
has=$("$to/ffmpeg" -hide_banner -devices 2>&1; "$to/ffmpeg" -hide_banner -encoders 2>&1)
for part in x11grab pulse h264_nvenc h264_vaapi h264_qsv libx264 av1_nvenc av1_vaapi av1_qsv libsvtav1 aac libmp3lame; do
    grep -qw -- "$part" <<<"$has" || { echo "this FFmpeg has no $part" >&2; exit 1; }
done
echo "FFmpeg $build in $to"
