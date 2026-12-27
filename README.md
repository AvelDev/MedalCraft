<div align="center">

<img src="apps/desktop/ui/logo.svg" width="96" alt="">

# MedalCraft

**Save the last moments of your game with one key. Free, open source and on your own disk.**

[![Release](https://img.shields.io/github/v/release/AvelDev/MedalCraft?include_prereleases&label=release)](https://github.com/AvelDev/MedalCraft/releases)
[![License](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)
![Systems](https://img.shields.io/badge/Windows%20%7C%20Linux-x86__64-informational)

[Download](https://github.com/AvelDev/MedalCraft/releases) · [Guide](docs/guide.md) · [Changelog](CHANGELOG.md) · [Report a problem](https://github.com/AvelDev/MedalCraft/issues)

<img src="docs/images/library.png" width="860" alt="The library of MedalCraft with clips from several games">

</div>

MedalCraft keeps the last minutes of your game in memory. Press **F8** and the moment that just happened becomes a clip.
No ads, no payments, no telemetry and no account.

> [!NOTE]
> This is an early alpha. Windows is the main system; the Linux version has been tested mostly in containers.

## Download

Get the latest files from [Releases](https://github.com/AvelDev/MedalCraft/releases). FFmpeg is included.

| System | File |
| --- | --- |
| Windows 11, or Windows 10 version 2004 and newer | `MedalCraft-…-setup.exe`, or `…-portable.zip` without installing |
| Linux x86_64 with glibc 2.39 or newer and PipeWire | `MedalCraft-…-x86_64.AppImage` |

The Windows installer has no paid digital signature, so SmartScreen shows a warning.
See [installing on Windows](docs/install-windows.md) and [installing on Linux](docs/install-linux.md).

## Features

**Recording**
- Instant clips, whole matches (Shift+F8) and full-resolution screenshots (Ctrl+F8)
- Several shortcuts per action, each clip shortcut with its own length, by a tap or a long press
- Optional voice clipping: say your own phrase in English or Polish. Speech is recognized on your computer
- A second screen or program recorded next to the game
- Game detection from your stores (Steam, Epic, GOG, Xbox and others) and from how a program behaves
- Hardware encoding with NVENC, AMF, Quick Sync or VAAPI

**Sound**
- The game, Discord, music, browsers and the microphone on separate tracks
- Optional noise reduction for the microphone

**Library and editor**
- Games, albums, favorites, search, trash and import of your own videos
- Trim, crop to 9:16, 1:1 or 4:5, add text and filters, and set the volume of each track. The original stays as it is
- "Copy file" puts a clip on the clipboard, shrunk to 10, 20, 25, 50 MB or your own size if you like

**Privacy**
- Clips stay on your disk
- Problem reports are made only when you ask, shown to you in full and never sent by the program

The interface is available in 22 languages.

<p align="center">
  <img src="docs/images/editor.png" width="49%" alt="The editor with the timeline and sound tracks">
  <img src="docs/images/hotkeys.png" width="49%" alt="The settings of keyboard shortcuts">
</p>

## What works where

| | Windows | Linux |
| --- | --- | --- |
| Picture | monitor or game window | X11: monitor or game window; Wayland: a window or monitor picked in the system dialog |
| Separate sound tracks | yes | yes, with PipeWire |
| Game detection | yes | yes, also Wine and Proton |
| Global shortcuts | yes | X11: yes; Wayland: assigned by KDE or GNOME, elsewhere a command for your own shortcut |

Details and what has not been tested yet: [Linux compatibility](docs/linux-compatibility.md).

Google Drive uploads and community accounts are in development. They are not in the released packages.

## Build from source

You need [Rust](https://rustup.rs) and FFmpeg 8.1 or newer in `PATH`. Linux also needs [a few packages](docs/development.md).

```sh
git clone https://github.com/AvelDev/MedalCraft
cd MedalCraft
cargo run --release -p medalcraft-desktop --features gui --locked   # the application
cargo run --release -p medalcraft-cli --locked -- help              # the command line version
```

`pwsh scripts/fetch-ffmpeg.ps1 -To <folder>` or `scripts/fetch-ffmpeg.sh <folder>` downloads the same FFmpeg that is in the packages.

## How it is built

A Rust workspace with a [Slint](https://slint.dev) interface, without a web view. FFmpeg runs as a separate process.

| Folder | Contents |
| --- | --- |
| `apps/desktop`, `apps/cli` | the application and the command line version |
| `crates/core` | shared types and interfaces |
| `crates/capture` | picture, encoding, the replay buffer, clips and edits |
| `crates/platform` | Windows and Linux: sound, shortcuts, windows, games |
| `crates/engine`, `crates/runtime` | recording logic, and putting the parts together |
| `crates/voice` | speech recognition with VOSK |
| `crates/cloud`, `server` | Google Drive and the community server, in development |
| `design` | the clickable prototype of the interface |

More: [architecture](docs/architecture.md), [development](docs/development.md), [translations](docs/translations.md).

## Contributing

Bug reports, ideas and pull requests are welcome. Start with [CONTRIBUTING](CONTRIBUTING.md).
Report security problems privately, as described in [SECURITY](SECURITY.md).

## License

[GPL-3.0-or-later](LICENSE). The packages contain unmodified [FFmpeg](assets/licenses/ffmpeg.txt) (GPL v3) and
use [RNNoise through nnnoiseless](assets/licenses/nnnoiseless.txt) (BSD-3-Clause). [VOSK](assets/licenses/vosk.txt) and its models (Apache-2.0)
are downloaded only when you turn on voice clipping.

MedalCraft is an independent project, not connected with Medal.tv.
