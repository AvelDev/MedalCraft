# Changelog

This file is made from `apps/desktop/src/gui/releases.rs`, like the page "What's new" in the program. Do not edit it by hand;
[docs/development.md](docs/development.md#release) says how to refresh it.
The version number is only in `Cargo.toml` (`workspace.package`); the program, the exe file and the installer take it from there.

## [0.1.0-alpha.11] - 2027-01-01

### Changed

- Clips open faster: the picture from the library shows at once, and opened clips are remembered.
- Playing a clip and opening the editor need less of the processor.
- MedalCraft reads the disk less often while you play, and on Linux finds games with less work.

## [0.1.0-alpha.10] - 2026-12-29

### Added

- The tray icon can be white or dark, to match the taskbar. Choose it in App.

### Changed

- The icons on the taskbar, in the tray, in shortcuts and above games take your accent color.

## [0.1.0-alpha.9] - 2026-12-29

### Changed

- The clip length is now set only in Shortcuts, next to the keys.
- MedalCraft keeps in memory only as much as your longest clip needs, so it often takes less.
- Long recordings start from the recording menu. A counter in the top bar shows that one is on.
- "Save clip" always saves both screens. The game or the second screen alone have their own shortcuts.
- "Copy one film" uses the layout from the settings. Choose Discord like any other program.
- The save sound is now in App, next to the in-game overlay.
- Diagnostics and the choice of FFmpeg are now in "Report a problem".
- Fewer repeated buttons: on clip cards, in the recording menu and in the settings.

### Fixed

- Wide screens such as 21:9 are recorded in their own shape, in full height and without black bars.

## [0.1.0-alpha.8] - 2026-12-29

### Added

- Live streaming to Twitch, YouTube, Kick or your own server, several at once, while clips keep working.
- Your camera over clips, recordings and screenshots. You can still move it after recording.
- "Record friends": Discord next to the game with one click, and one film with both screens.
- Markers and automatic clips for events in Counter-Strike 2, Dota 2, League of Legends, Rocket League and osu!
- Cut parts out of the middle of a clip and bring them back at any time (S and Delete).
- Drag clips into a chat, a browser or a folder, and move them with their edits to another computer.
- Crop to 16:9, 4:3 or any shape, and save in a lower resolution or frame rate.
- Clips up to 60 minutes. What does not fit in memory waits on the disk.
- Up to 540 frames per second, smooth motion, and the right colors from HDR screens.
- Save only the sound of a clip as an MP3. On Windows, clips also open in the share window.
- Level meters, the same microphone sound on both sides, and a limiter for loud moments.

### Changed

- Shortened clips save much faster in their original quality. Saving a frame is now Shift+S.
- Nothing appears above protected games any more. You can change this in the settings.
- F2 renames a clip, B adds a marker while you watch, and the logo takes your accent color.

### Fixed

- Long recordings survive a quick restart of the game. In "Always" mode, those of the whole screen outlive it.

## [0.1.0-alpha.7] - 2026-12-27

### Added

- Several shortcuts for one action, for example one for the last 30 seconds and another for 2 minutes.
- One key can do two jobs: tap it for a short clip, hold it for a long one.
- Voice clipping: save a clip with your own phrase, in English or Polish. It is off by default.
- A turquoise palette and accent color.

### Changed

- The shortcuts have a new, simpler page.

### Fixed

- Windows 10 no longer draws a yellow border around the recorded second screen.
- Separate audio tracks for programs also work on Windows 10.

### Thanks

- Thank you to willowowy for the feedback.

## [0.1.0-alpha.6] - 2026-12-26

### Added

- A shortcut can work only when you hold its keys, so a press by accident does nothing.
- Quick settings over the game, with a shortcut of their own. They are off until you set it.
- The recording menu in the top bar records the screen or a part of it, also without a game.
- The clip length can also be set in Recording: with one click, a slider or by hand.
- Smaller clips in the AV1 format, if your graphics card supports it.
- The editor can overwrite the original clip. The old version goes to the trash.

### Changed

- The sound and the message come right after the shortcut. If saving fails, another message says so.
- Messages over the game have a new look and let the game show through.
- The problem report is one ZIP file. You choose where to save it, or copy it with one click.
- The installer suggests the language of your system, and MedalCraft first starts in the one you choose.

## [0.1.0-alpha.5] - 2026-12-26

### Added

- A light and a dark look, or the one of the system, with palettes and your own colors.
- A choice of the font, text size, icons, spacing and width of the bars.
- Your own skins, which you can save, export to a file and import.
- Optional seasonal decorations. They do not move while you play.
- Ctrl+Shift+F12 brings the default look back.
- The page “What's new” with the changes of every version.

### Fixed

- Saving the settings keeps a bitrate and a memory limit entered in their file.

## [0.1.0-alpha.4] - 2026-12-26

### Added

- A second screen recorded next to the game: a monitor, a program or a part of the screen.
- Both pictures are one clip in the library. You can copy both files, one of them or a joint video.
- Extra shortcuts that save only the game or only the second screen.
- Copying a clip asks for the largest file size and can remember your choice.
- New clips can be made smaller automatically.
- On Windows 11, music, browsers and other programs have their own audio tracks.
- The volume of each program can be set in the player and the editor.
- Any clip length from 5 seconds to 20 minutes.
- Icons of games and programs next to their names.
- Ctrl+C copies the open or selected clip.

### Changed

- The option “Whole system” now records programs on separate tracks.

### Fixed

- Clips longer than about 2 minutes are no longer cut short.

## [0.1.0-alpha.3] - 2026-12-25

### Added

- The interface in 22 languages, changed without a restart.

### Changed

- English is now the default language.

### Fixed

- Simplified Chinese characters are shown in the names of clips and games.

## [0.1.0-alpha.2] - 2026-12-25

### Changed

- The game window is recorded by default instead of the whole screen.
- The overlay shows the name of the game, the shortcut and a preview of the saved clip.

### Fixed

- A game window that is not 16:9 is recorded without black bars.

## [0.1.0-alpha.1] - 2026-12-25

### Added

- Saving the last moments of a game with one shortcut.
- Long recordings with markers, and screenshots.
- Separate tracks for the game, the microphone and, on Windows 11, the voice chat.
- Optional noise reduction for the microphone.
- A library with albums, favorites and a trash.
- An editor with trimming, cropping, texts, filters, speed and volume.
- Copying a clip with a size limit, and up to 10 seconds of it as a GIF.
- An overlay and a sound confirm that a clip is saved.
- Recording continues in the system tray after the window is closed.
- A view of the disk space used, and a limit for it.
- A problem report that you can read before you send it to anyone.
