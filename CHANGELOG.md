# Changelog

This file is made from `apps/desktop/src/gui/releases.rs`, like the page "What's new" in the program. Do not edit it by hand;
[docs/development.md](docs/development.md#release) says how to refresh it.
The version number is only in `Cargo.toml` (`workspace.package`); the program, the exe file and the installer take it from there.

## [Unreleased]

### Added

- Live streaming to Twitch, YouTube, Kick or your own server, several at once, while clips keep working.
- Your camera over clips, recordings and screenshots. You can still move it after recording.
- "Record friends": Discord next to the game with one click.
- One film with both screens: in the corner, side by side, one above the other or 9:16.
- Clips named after what happened in Counter-Strike 2, Dota 2, League of Legends, Rocket League and osu!
- Markers for kills, deaths and goals, and clips saved by themselves after the events you choose.
- Cut parts out of the middle of a clip and bring them back at any time (S and Delete).
- Drag clips straight from MedalCraft into a chat, a browser or a folder.
- Export clips with their edits, markers and albums to one file, and import them on another computer.
- Crop to 16:9, 4:3 or any shape, and save in a lower resolution or frame rate.
- Clips up to 60 minutes. What does not fit in memory waits on the disk.
- Up to 540 frames per second, when your graphics card is fast enough.
- Smooth motion, and the right colors in clips and screenshots of HDR screens.

### Changed

- Shortened clips save much faster in their original quality. Saving a frame is now Shift+S.
- Nothing appears above protected games any more. You can change this in the settings.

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
