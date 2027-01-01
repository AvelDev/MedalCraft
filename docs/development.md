# Development environment

## Common

Rust through rustup; the version is in rust-toolchain.toml. Cargo.lock is versioned.
Toolchain 1.99.1 is a point of reproducibility, not an MSRV declaration.
Run the whole CI after updating dependencies. The repository contains no secrets and no GPU SDKs.

## Linux (Ubuntu 24.04 / Debian; package names may differ)

A basic build needs Rust, a C linker, the PipeWire headers and libclang (the Wayland bindings are generated from them):

```sh
sudo apt-get update
sudo apt-get install -y build-essential pkg-config libpipewire-0.3-dev clang libclang-dev
cargo build --workspace --locked
```

Integration dependencies and the optional GUI:

```sh
sudo apt-get install -y libdbus-1-dev libudev-dev libasound2-dev libfontconfig-dev \
  libwayland-dev libxkbcommon-dev libx11-dev libxcb1-dev libx11-xcb-dev \
  libxcb-shape0-dev libxcb-xfixes0-dev libegl1-mesa-dev
scripts/fetch-ffmpeg.sh ~/ffmpeg          # the distribution's FFmpeg may be older than the required 8.1
MEDALCRAFT_FFMPEG=~/ffmpeg/ffmpeg cargo run -p medalcraft-desktop --features gui --locked
```

`libasound2-dev` is needed for sound in the GUI player (cpal), `libfontconfig-dev` for fonts.
The experimental `ffmpeg` flag also needs the packages `libavcodec-dev libavformat-dev libavutil-dev libswresample-dev`.

In an X11 session a game window is recorded completely only with a compositing manager (GNOME, KDE and Cinnamon always have one).
Without it (for example plain Openbox) the covered part of the window is black. Resizing the window resumes the source. A picture of another size starts the buffer again; a long recording keeps its size until its end.

In a Wayland session you choose the source in a system window (the ScreenCast portal). The application asks for a window or a monitor, depending on
the "Picture source" setting, and keeps the consent token in Secret Service, separately for every settings file. Without Secret Service
the system asks after every start. KDE recognizes a new window of the same game; GNOME only when the game has a `.desktop` file,
otherwise it asks every time the game starts (a monitor does not have this limitation). The portal knows the name of the application only
when `io.github.aveldev.MedalCraft.desktop` is in the system. The picture goes through CPU memory: a separate FFmpeg process cannot accept DMA-BUF.

Global hotkeys: `XGrabKey` on X11, the GlobalShortcuts portal on Wayland (KDE, GNOME from 48). The portal requires the name of the application, so
it does not work without the `.desktop` file. In that case, and on desktops without the portal, the settings show commands for your own system shortcuts:
`medalcraft-desktop --save-clip`, `--toggle-recording`, `--screenshot`, `--add-mark`, `--overlay`. The running application executes them; exit code 1 means
that it is not running or not answering. Long press does not apply to them: a system shortcut acts at once. With your own settings file the same `--config` is needed too. These commands do not exist on Windows.

The keyring needs a working Secret Service and an unlocked collection.
The GPU driver must provide the selected encoder. VAAPI requires, among others, libva and the right
driver; NVENC the NVIDIA driver; QSV the right Intel runtime. FFmpeg from the distribution
may have a different set of encoders than expected. Do not run the application as root to get around the portal or device access.

## Windows

- Visual Studio 2022 Build Tools: Desktop development with C++, MSVC x64/x86.
- Windows 10/11 SDK (for example 10.0.22621 or newer), target x86_64-pc-windows-msvc.
- Rustup, Git; run the build in Developer PowerShell for VS.
- Runtime for process-specific loopback: Windows build >=19041 (Windows 10 2004) with updates;
  below 20348 the application checks with a trial whether it works.

```powershell
rustup target add x86_64-pc-windows-msvc
cargo build --workspace --locked
cargo check -p medalcraft-cli --features windows-native,cloud --locked
cargo run -p medalcraft-desktop --features gui --locked
pwsh scripts/check.ps1
```

The application uses the program `ffmpeg.exe`. The version from the package, with a pinned hash, is downloaded by
`pwsh scripts/fetch-ffmpeg.ps1 -To <folder>`; with `-WithProbe` it adds `ffprobe.exe` for the tests. Point `MEDALCRAFT_FFMPEG` to it.
The MSVC build links the C library statically (`.cargo/config.toml`), so that the program works without the Visual C++ package.

The experimental `ffmpeg` flag (libav in the process) is separate: provide a compatible shared SDK with headers, MSVC import
libraries and DLLs, and libclang for bindgen. Set FFMPEG_DIR to the SDK directory
with include and lib, and extend PATH with its bin and the location of libclang (or LIBCLANG_PATH).
Then run `cargo check -p medalcraft-cli --features windows-native,cloud,ffmpeg`.
CI compiles it only on Linux, and the package does not use it.

## Google Drive

Community accounts and their server: [server-local.md](server-local.md).

Create your own Google Cloud project, enable the Drive API and configure the consent screen
and an OAuth client of the Desktop type. Use drive.file and PKCE, and add test accounts according
to the mode of the project. Build the application with `--features cloud`, turn on the cloud in the settings
and enter the client ID (or set MEDALCRAFT_GOOGLE_CLIENT_ID). If Google requires the Desktop client secret when exchanging
the code, set MEDALCRAFT_GOOGLE_CLIENT_SECRET in the environment.
To sign in: GUI → Settings → Google Drive → Sign in in the browser, or the `login` command in the CLI console.
Tokens go to the system credential store. Do not commit refresh/access tokens. Use of the cloud
is subject to the limits and terms of the provider; the project does not offer its own hosting.

## Interface

Views are in `apps/desktop/ui/`, logic in `apps/desktop/src/gui/`. Colors, spacing and sizes
come from `theme.slint`, shared controls from `widgets.slint`. The rules and states of the views are described in
[ui-design.md](ui-design.md), and a clickable prototype is in `design/`.
Its videos are not in the repository; `design/media-src/render.py` makes them.
To experiment without touching your own settings, point `MEDALCRAFT_CONFIG` to a separate file
and set `clips.directory` and `capture.target = "test-pattern"` in it.
Such an application runs next to the normal one: it has its own instance lock, upload database and account. Set a different hotkey.

Run every trial with `MEDALCRAFT_TEST_AUDIO_OUTPUT=silent`: the preview and signals work as usual, but the sound does not go to any device.
`scripts/trial-game.ps1` checks the whole path on real capture: detecting the game, the overlay, a clip and a screenshot of only the window, ending with the game.
It shows a green window on the main screen for half a minute. `cargo build -p medalcraft-platform --example trial_game` pretends to be the game.
Unit tests are silent by default. Check the sound in a file with FFmpeg, not by ear.
Also set `MEDALCRAFT_TEST_CLIPBOARD` to a file: copied paths and texts then go to it, and not to the clipboard of the person at the computer.
The clipboard is shared even by a hidden desktop and a separate window station.
`MEDALCRAFT_TEST_ENCODERS=software` skips the trials of the graphics card's codecs, so the tests do not take it from a game that someone is playing.
`MEDALCRAFT_TEST_WINDOWS_BUILD=19045` pretends to be Windows 10 on a newer one: a monitor is then recorded by `ddagrab` instead of `gfxcapture`, and the sound of programs depends on the trial.
With this variable, `cargo test -p medalcraft-runtime --features windows-native --test duplication -- --ignored --nocapture` checks the real screens. The picture stays in memory.
AV1 on the graphics card is checked by `cargo test -p medalcraft-capture --test av1 -- --ignored --nocapture`: a few seconds of a test picture, without windows, sound or the screen. Run it when nobody is playing.

The camera is tested only with a pattern (`Camera::PATTERN`), never with a real one; settings with the test picture as the source use it too.

The second picture from real monitors is checked with two windows with a clock: `cargo build -p medalcraft-platform --example trial_clock`. The stripes in the window are milliseconds written as bits,
so the offset between the files can be calculated from the frames without looking at the screen.
`python scripts/trial-second-screen.py --yes` does this in about 7 minutes. It shows two small windows with stripes and records both monitors, so run it only with the consent of the person at the computer and never while they are playing.
Without `--yes` it checks only the settings and shows nothing. The steps are described at the beginning of the file. `--part sizes` checks the question about the size, the remembered limit and the shrinking of new clips on a desktop that nobody sees, but it also starts the program.

Recording only the screen is checked in the console `medalcraft-cli --config <separate file>`: `screen 0` records monitor 0, `screen 0 100,100,1280,720` its region, and `rec` ends the recording.
This records the real screen, so do it only with the consent of the person at the computer.

The appearance and keys of the window can be checked without starting the program: `gui/offscreen.rs` draws them in memory, without a window, graphics card or clipboard.
`MEDALCRAFT_TEST_LENGTH=<seconds>` makes the clip longer in `cargo test -p medalcraft-runtime --test length_e2e`; without it the clip has 12 s. This trial does not register hotkeys.

`every_view_can_be_drawn` draws all views at once: `MEDALCRAFT_GALLERY="pl,de library settings"` is the languages and the beginnings of picture names,
`MEDALCRAFT_GALLERY_LOOK=<file>` a settings file with a `[look]` section, and `MEDALCRAFT_GALLERY_SMALL=1` the smallest window. The cost of one frame of a theme: `MEDALCRAFT_TEST_PACE=1` and `cost_of_a_picture`.

With `MEDALCRAFT_TEST_PICTURES=<folder>` the tests save PNG pictures there for you to look at: `cargo test -p medalcraft-desktop --features gui gui::fit`.

Separating real programs is checked by `cargo build -p medalcraft-platform --features windows-native --example trial_programs`, and then
`target\debug\examples\trial_programs.exe --yes`, about 30 seconds. Three copies play very quiet tones (66 dB below full volume), and only they are recorded.
Run it with the consent of the person at the computer and never while they are playing: the game would be recorded too. Without `--yes` it only says what it will do.

Only when a trial must record the system sound, set `MEDALCRAFT_TEST_AUDIO_OUTPUT` to the identifier of a Windows output device, preferably a virtual one
(`{0.0.0.00000000}.{…}`, in Device Manager: "Audio inputs and outputs" → Device instance path, without `SWD\MMDEVAPI\`).
The player, save signals and microphone listening then play only on it, and "Whole system" records only its sound.
Voice chat then stays in the game track and the application reports it: a recording of the system without one program covers all devices, so the variable would have no effect.
Check separation with "Game only" and your own program added to `audio.voice_programs`, not with a real conversation.
When the variable is set, even if empty or wrong, and there is no such device, the log has an error and there is silence; the default device
is not used. The variable does not affect the microphone or recording with "Game only", and it does not change Windows settings.
The `cargo test` tests use it too: without it two of them briefly open the default device (they play silence and record 0.3 s to memory).
On Linux "Whole system" reports an error when the variable is set, and the player looks for an ALSA device with this identifier.

Arguments of the windowed application: `--config <file>`, `--background` (start in the tray, without a window),
`--default-look` (restores the default appearance; when the program is already running it only shows the window, so use `Ctrl+Shift+F12` or the menu of the icon then)
and `--remove-autostart` (removes the entry for starting with the system and exits). For the installer there are also
`--quit` (ends running copies of the same file; code 0: nothing was running, 10: ended, 1: still running)
and `--remove-data` (removes the settings, upload list, logs and sign-in, never clips).

### Quick builds

Use `--profile fast` for trying the program: it is optimized like a release, but a build after a small change takes about half a minute instead of over five.
`--release` is only for packages, because it optimizes the whole program at once. Without a profile the build is for tests and debugging.

### Texts and languages

The source text is in English, in the code: `@tr("Save")` in Slint, `tr!("Clip saved: {title}", title = t)` in Rust,
`trn!("{n} clip", "{n} clips", n)` for plurals. Both read the same files `apps/desktop/lang/<code>/LC_MESSAGES/medalcraft-desktop.po`,
built into the exe: `slint-build` does it for Slint, `build.rs` for Rust. A missing entry means the English text.

- **New text:** write it in English in the code and add it to the `.po` files of all languages. The `pl` file is complete and a test makes sure of it.
  Mark a text kept in a constant with `text_id!`. Plurals work only in Rust. A word with two meanings gets a context: `@tr("after" => "…")`.
- **Translating:** `python3 scripts/translate.py "New text" "Another one"` asks the `agy` command (Antigravity CLI, after `agy login`) for all languages at once,
  with the rules and the glossary from [translations.md](translations.md), and adds the answers to the `.po` files. `--drop "Old text"` removes a text that the code no longer uses.
  Read the result before a commit. Texts with a context and plurals are written by hand.
- **Text kept in Rust** (not in `@tr`) must be refreshed after the language changes: `Gui::relabel` does it.
- **New language:** a `.po` file with a `Plural-Forms` header, the code and name in `LANGUAGES` in `crates/core/src/config.rs`, the code in a comment in `config/default.toml`.
  Write plural conditions as `a ? 0 : b ? 1 : 2`, without outer parentheses.
- Glossary and sources: [translations.md](translations.md). Logs, the CLI, file names and the report are not translated.
- `cargo test -p medalcraft-desktop --features gui lang` checks this.

## Logs

The windowed application writes to the terminal (`RUST_LOG`, by default `warn,medalcraft=info`) and to a file (`MEDALCRAFT_LOG`, by default
`warn,medalcraft=debug,ffmpeg=debug`). Both places get filtered text. Where the files are and how the filter works: [architecture.md](architecture.md#logs-and-report).

A log goes to a stranger, so:

- Do not log names of files, paths, titles, albums, games, programs, devices, accounts, addresses or tokens. Write `label::clip(id)`, `label::game(name)`, `label::program(file)`.
- Put a name in the text of an error in quotation marks (`cannot open "…"`): the filter removes everything inside them.
- Allowed: numbers, times, sizes, states, error codes, encoders, formats and names of our own commands.
- No entry for every frame or packet. There is a summary every 30 s (recording) and every minute (process) instead.
- Add a new settings field in `engine/src/disclosure.rs`: to the list, or to the private fields in the test.

`cargo test -p medalcraft-runtime --test private_logs` goes through the whole path of a clip on files with a distinctive name and looks for it in the logs and the report.
`MEDALCRAFT_TEST_CRASH=panic|thread|native|abort` ends the application after 3 seconds; it works only with a separate settings file.

The stack in a log is offsets (`program+0x1a2b`), because the program contains no function names. You can read them with the PDB file that `package.ps1` leaves in `symbols/` next to the packages.
Keep it for every released version: `llvm-symbolizer --relative-address --obj=<pdb or exe file> 0x1a2b`.

## Windows packages

You need [Inno Setup](https://jrsoftware.org/isinfo.php) 7.1 or newer; it can be the portable version
(`innosetup-7.1.1-x64.exe /PORTABLE=1 /CURRENTUSER /DIR=<folder>`). The easiest way is `pwsh scripts/fetch-inno.ps1 -To <folder>`, because the script also adds
four translations (Greek, Indonesian, Romanian, Vietnamese) that Inno Setup does not have in its installer. They come from the folder
`Files/Languages/Unofficial` of the Inno Setup repository, from a pinned commit and with a SHA-256 hash. Without them the installer script does not compile.

```powershell
pwsh scripts/package.ps1 -Out dist/0.1.0-alpha.1 -Iscc <folder>/ISCC.exe
```

The script builds the program, downloads FFmpeg, collects licenses and makes the installer, the ZIP and `SHA256SUMS.txt`. Every release has its own folder
(for example `dist/0.1.0-alpha.1`), and when an AppImage of this version is in it, its hash goes to the file too.
Next to the packages is `Guide.txt` for the tester (`docs/guide.md`), because the SmartScreen warning comes before installation.
Packages are made without the `cloud` feature: the community, accounts and Google Drive do not have a public server yet. Without it the interface does not show them
at all, even when an old settings file turns them on (`App.online`, `ONLINE` in `gui/mod.rs`). The values in the file stay.
The script replaces source paths in the program with `cargo` and `medalcraft`, and ends with an error if a user folder would still remain in it. A plain `cargo build --release` does not do this, so do not hand out such a file.
`-Test` makes an installer with a separate identifier, name and folder, without a shortcut, so it does not touch the real installation.

The installer asks for the language and suggests the language of the system. The list of languages and its own texts are in `installer/languages.iss`; the test
`the_installer_speaks_the_languages_of_the_application` makes sure that they match the languages of the application. Filipino is missing, because Inno Setup has no
file for it: on such a system the installer is in English and the application in Filipino.
The choice goes to `language.ini` next to the program. The application reads it only when there is no settings file, so an update does not change the language that someone already has.
Without this file (portable version, Linux) it takes the first system language that it knows, and English when it knows none.

For trials set `MEDALCRAFT_CONFIG` to a test file: the program started by the installer inherits it too.

## Linux package

```sh
scripts/package-linux.sh dist/0.1.0-alpha.1
```

The script builds the program, downloads FFmpeg, collects licenses and makes `MedalCraft-<version>-x86_64.AppImage` with a SHA-256 hash.
It needs the packages from the "Linux" section, `python3` and `curl`; it downloads appimagetool and its runtime itself, with a pinned hash. It does not use FUSE.
The program requires at least the glibc of the system where it was built, so build on Ubuntu 24.04 (glibc 2.39).

Releases contain the AppImage: Flatpak encloses the application in its own process namespace where the `/proc` of games is not visible, so it detects them only in KDE, through KWin. The package takes libpipewire, fontconfig, ALSA and D-Bus from the system.
A started AppImage adds itself to the menu (`~/.local/share/applications`), because without a `.desktop` file the portals give no shortcuts
and do not know the name. It does not change someone else's entry with this name, and `--remove-data` removes its own.

### Flatpak

`scripts/package-flatpak.sh dist` builds a package from the last commit with the manifest `packaging/flatpak/io.github.aveldev.MedalCraft.yml`. The required tools
and environment are listed in [docs/install-linux.md](install-linux.md#flatpak), and the permissions in [docs/linux-compatibility.md](linux-compatibility.md#flatpak-package-permissions).
The build has no network: `scripts/cargo-sources.py` lists the crates from `Cargo.lock` as sources with hashes. FFmpeg 9.0.2, x264 and x265 are built from source, because the FFmpeg of the runtime does not have them.
Rust comes from the SDK extension, so it may be newer than in `rust-toolchain.toml`.
`--sources-only` stops before building and leaves the folder for `flatpak-builder-lint`.

For a new version, add it to `<releases>` in `packaging/linux/io.github.aveldev.MedalCraft.metainfo.xml`; the script warns when it is missing.
Before submitting to Flathub these are still needed: screenshots in the metadata (an address with a tag, not a branch), a `type: git` source with a tag in the manifest, and trials on a real computer.

Check the metadata with `desktop-file-validate` and `appstreamcli validate --no-net` on the files in `packaging/linux/`.

## Icon and licenses

The Windows icon and the other forms of the mark are made from the logo:
`python assets/icon/make.py apps/desktop/ui/logo.svg` (needs Pillow). `apps/desktop/build.rs` puts the icon into the exe file together with the name and version from `Cargo.toml`.
Icons in the colors of the skin, also those of the tray, are drawn by the program from the same file (`crates/platform/src/emblem.rs`).
The interface icons are Lucide (ISC); the fonts Inter, Atkinson Hyperlegible Next, Nunito and JetBrains Mono have the OFL 1.1 license. The license texts are in `assets/fonts` and go to the packages.

## Release

### List of changes

Changes are written in one place: `apps/desktop/src/gui/releases.rs`, in English, with translations in the `.po` files.
The "What's new" page takes them from there, and `CHANGELOG.md` is made from the English source texts; do not edit it by hand.

- **A new change** goes to the first entry of the list, with `out: None`. If there is none, add it at the beginning. The program does not show it, because a released version cannot talk about something that it does not have.
- One sentence for the player, up to 110 characters in English and up to 150 in a translation: no jargon, file names or numbers. At most 15 points per version. `section` leads to a settings page or is empty.
- **Raising the version:** together with `version` in `Cargo.toml`, change `out: None` in the first entry to `out: Some(("0.1.0-alpha.5", (2027, 1, 5)))`, that is, the version and the release day. Without it the tests fail and `package.ps1` makes no package.
- **Refresh `CHANGELOG.md`** after every change to the list:

```powershell
$env:MEDALCRAFT_WRITE_CHANGELOG = 1
cargo test -p medalcraft-desktop --features gui --bins changelog
Remove-Item Env:MEDALCRAFT_WRITE_CHANGELOG
```

The version whose changes someone has read is in `news.txt` in the data folder (`%LOCALAPPDATA%\MedalCraft\MedalCraft\data`), and with a different settings file next to it, as `<name>.news.txt`.
It is not in `config.toml`, because an older version of the program rejects settings with an unknown key and it would not be possible to go back to it.

### Packages and publishing

Packages are built on the maintainer's computer, not by GitHub Actions; the CI workflow runs only when started by hand.

```powershell
pwsh scripts/release.ps1                  # checks and packages in dist/<version>
pwsh scripts/release.ps1 -Upload -Ready   # a draft of the release from them
```

The script needs a clean commit, Rust, Docker (the AppImage is built in the Ubuntu 24.04 image from `packaging/linux/Dockerfile`)
and `gh` signed in to GitHub. It makes the installer, the portable ZIP, the AppImage, their checksums and the source code of FFmpeg.
Before `-Upload` the commit must be on `main`. `-Public` publishes at once instead of making a draft.
The version must match `Cargo.toml` and have a section in `CHANGELOG.md`. Keep `dist/<version>/symbols` to yourself: it is needed to read crash logs.

## New adapter

Implement the port behind a Send facade, keeping native resources on their thread, and connect it
in crates/runtime/src/lib.rs. Do not add fictional capabilities in feature flags;
return Unsupported for options that are not available. The GUI gets a status model and commands
through channels, without direct access to COM/PipeWire.
