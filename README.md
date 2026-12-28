<div align="center">

<img src="apps/desktop/ui/logo.svg" width="96" alt="">

# MedalCraft

**Save the last moments of your game with one key. Free, open source and on your own disk.**

[![Release](https://img.shields.io/github/v/release/AvelDev/MedalCraft?include_prereleases&label=release)](https://github.com/AvelDev/MedalCraft/releases)
[![License](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)
![Systems](https://img.shields.io/badge/Windows%20%7C%20Linux-x86__64-informational)

[Download](https://github.com/AvelDev/MedalCraft/releases) · [Guide](docs/guide.md) · [Comparison](#how-it-compares) · [Changelog](CHANGELOG.md) · [Report a problem](https://github.com/AvelDev/MedalCraft/issues)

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
- Instant clips of up to 60 minutes, whole matches (Shift+F8) and full-resolution screenshots (Ctrl+F8)
- Up to 540 frames per second if your encoder keeps up, optional smooth motion, and correct colors on HDR screens
- Several shortcuts per action, each clip shortcut with its own length, by a tap or a long press
- Optional voice clipping: say your own phrase in English or Polish. Speech is recognized on your computer
- Game detection from your stores (Steam, Epic, GOG, Xbox and others) and from how a program behaves
- Hardware encoding with NVENC, AMF, Quick Sync or VAAPI

**You and your friends in the clip**
- A second screen or program as its own film, in sync with the game. "Record friends" picks Discord with one click
- One film of both: in the corner, side by side, one above the other or 9:16
- Your camera, a picture and a text over new clips. All of them can be moved or turned off after recording

**Games that tell what happened**
- Clip names and markers from Counter-Strike 2, Dota 2, League of Legends, Rocket League and osu!, and clips saved by themselves after the events you choose. It is off by default

**Live streaming**
- Twitch, YouTube, Kick or your own server (RTMP, RTMPS, SRT), several at once, while clips keep working

**Sound**
- The game, Discord, music, browsers and the microphone on separate tracks
- Optional noise reduction, mono and a limiter for the microphone

**Library and editor**
- Games, albums, favorites, search, trash and import of your own videos
- Trim, cut parts out of the middle, crop to any shape, add text and filters, and set the volume of each track. The original stays as it is
- Drag clips into a chat, a browser or a folder, or copy the file, shrunk to 10, 20, 25, 50 MB or your own size if you like
- Clips with their edits, markers and albums in one file for another computer
- The sound alone as an MP3, and the share window of Windows

**Privacy**
- Clips stay on your disk
- Problem reports are made only when you ask, shown to you in full and never sent by the program

The interface is available in 22 languages.

<p align="center">
  <img src="docs/images/editor.png" width="49%" alt="The editor with the timeline and sound tracks">
  <img src="docs/images/hotkeys.png" width="49%" alt="The settings of keyboard shortcuts">
</p>

## How it compares

| | MedalCraft | Medal | NVIDIA App | Steam Game Recording | OBS Studio |
| --- | :-: | :-: | :-: | :-: | :-: |
| **Getting started** | | | | | |
| Price | free | free, Premium is paid | free | free | free |
| Ads | none | yes, not with Premium | ? | ? | none |
| Works without an account | ✅ | — | ✅ | — | ✅ |
| Systems | Windows, Linux | Windows | Windows | Windows, macOS, Linux | Windows, macOS, Linux |
| Graphics cards | any | any | NVIDIA | any | any |
| Open source | ✅ | — | — | — | ✅ |
| **Your friends and you** | | | | | |
| Second screen or Discord as a separate film in sync | ✅ | ? | ? | ? | with extra setup |
| Camera that can be moved after recording | ✅ | ? | ? | ? | — |
| Live streaming | ✅ several at once | ? | ? | ? | ✅ |
| Link for friends | not yet | ✅ with an account | — | ✅ for a short time | — |
| **Catching the moment** | | | | | |
| How far back a clip reaches | 60 min | 10 min | about 20 min | 2 h or more | set by you |
| By voice | English, Polish | ✅ | with G-Assist | — | — |
| Clips named after what happened | 5 games | ✅ | ? | — | — |
| Clips saved by themselves | 5 games | 30 games | some games | — | — |
| **Picture and sound** | | | | | |
| Most frames per second | 540 | 144 | 240 | 60 | set by you |
| Smooth motion (mixed frames) | ✅ | — | — | — | — |
| HEVC or AV1 | ✅ | ✅ | ✅ | HEVC | ✅ |
| HDR video | NVIDIA cards, Windows | — | ✅ | — | ✅ |
| Separate sound tracks | for each program | ✅ | microphone | — | up to 6 |
| **Afterwards** | | | | | |
| Trim, and cut out the middle | ✅ | trim | ? | trim | — |
| Fit under a size, like 10 MB | ✅ | — | — | ✅ | — |
| Drag a clip into Discord | ✅ | from its folder | ? | after an export | — |

✅ yes, — no, ? we could not confirm it. Put together between October and December 2026 from the pages, help and forums of the makers,
and from public guides where those say nothing. The names belong to their owners, and MedalCraft is not connected with any of them.

- **MedalCraft:** 540 frames need a fast encoder; the program measures yours first. Reading events is new and was tested with recorded data more than in real matches.
- **NVIDIA App:** the length and the trimming come from what users write; NVIDIA does not state them.
- **OBS Studio** can do much of this with scenes, plugins and time. Its frame rate and the length of its replay depend on your settings and memory.

Something is out of date? [Tell us](https://github.com/AvelDev/MedalCraft/issues).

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
cargo run --profile fast -p medalcraft-desktop --features gui --locked   # the application
cargo run --profile fast -p medalcraft-cli --locked -- help              # the command line version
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
| `crates/events` | what happens in supported games |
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
