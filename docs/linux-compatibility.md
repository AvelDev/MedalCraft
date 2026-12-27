# Linux compatibility

Goal: CachyOS with KDE Plasma 6 in a Wayland session, from a Flatpak package. The table is based on the code (`crates/platform/src/linux`, `capture`, `runtime`, `apps/desktop`).

**What has not been checked.** Everything marked "new" below compiles on Linux and has unit tests, but
**nobody has run it in a real Plasma session yet**. The Flatpak package has not been built. The list of checks is at the end.
Earlier trials on KWin 6.8 and GNOME covered the picture from the portal, sound and hotkeys.

## Features

"New" means: written recently, not checked in a real session.

| Feature | Windows | KDE Wayland, AppImage | KDE Wayland, Flatpak | X11 |
| --- | --- | --- | --- | --- |
| Game picture | window or monitor without asking | ScreenCast portal; the system asks once and remembers | same | `x11grab` without asking |
| Path of the picture | never leaves the card | through the computer's memory, so more load on the processor | same | through memory |
| Hardware encoder | NVENC, AMF, QuickSync | NVENC, VAAPI (AMD and Intel), QuickSync | NVENC, VAAPI | same as AppImage |
| Game detection | processes and windows | `/proc` and windows from KWin (new) | only windows from KWin (new) | `/proc` and windows |
| Games from Steam (also Proton), Heroic, Lutris | yes | yes | yes, with the limitations below | yes |
| Game in front and its window | yes | yes, from KWin (new) | yes, from KWin (new) | yes |
| Game, voice chat and microphone sound separately | yes | yes, PipeWire | yes, PipeWire | yes |
| Every program on a separate track | yes | yes (new) | yes (new) | yes (new) |
| Second screen: monitor, program, region | yes | yes, with a second consent (new) | same (new) | yes |
| Camera over the clips | yes | yes, Video4Linux (new) | no: the package has no access to devices | yes (new) |
| Monitor thumbnails in the settings | yes | no: the system would ask about every monitor | no | yes |
| Message over the game | yes | yes, layer-shell (new) | same (new) | yes, a separate window (new) |
| Message left out of the recording | yes | Plasma 6.6 or newer (new) | same | yes when recording a game window, no for a monitor |
| Global hotkeys | the program | GlobalShortcuts portal; the system assigns the keys | same | the program |
| Tray | yes | yes, StatusNotifierItem | same | yes, if the desktop has one |
| Start with the system | yes | a file in `~/.config/autostart` (new) | Background portal (new) | a file (new) |
| Copying a file, picture, text | yes | yes, from the window or as before (new) | yes, from the window, also through the FileTransfer portal (new) | yes |
| One running copy | yes | yes | yes, a file in the session folder (new) | yes |
| Graphics card load and game engine as hints | yes | yes | no | yes |
| Installer, checking for updates | installer | replace the file by hand | done by Flatpak | same as AppImage |

GNOME has no layer-shell and no list of windows, so on Wayland there is no message over the game there, and only the AppImage version recognizes games, by processes.

## How Flatpak sees games

Flatpak gives the program its own process namespace. There are no games in `/proc`, and process numbers from outside mean nothing there.
There are three ways out:

1. **`flatpak-spawn --host` (`--talk-name=org.freedesktop.Flatpak`)** gives everything, but it is a full escape from the sandbox: the program could
   run any command on the computer. Flathub does not accept it, apart from exceptions. **Rejected.**
2. **Getting windows through Wayland protocols** (`plasma_window_management`): KWin hides them from sandboxed programs. **Impossible.**
3. **A script in KWin (`--talk-name=org.kde.KWin`)**, the chosen one. MedalCraft loads a small script (`crates/platform/src/linux/kwin.js`), which reports
   the windows: class, title, process number, size, monitor, full screen and which one is in front. The script disappears together with the program.

**The cost of this way.** The permission for `org.kde.KWin` is wider than what we use: whoever has it can load their own script into KWin,
and so read window titles and control windows. It does not give access to files or let a program run commands. Without it everything works except game detection,
choosing a program window and hiding the message from the recording. You can take it away:
`flatpak override --user --no-talk-name=org.kde.KWin io.github.aveldev.MedalCraft`. You then turn on recording by hand.

The game follows from the window class: `steam_app_N` is the number of the game in Steam, `something.exe` is a program from Wine, and titles are compared with the lists of Heroic and Lutris.

What cannot be known because of this:

- **Native games from Steam** have no number in the class. The number is taken from `RunningAppID` in Steam's `registry.vdf` and assigned to a full-screen window. This is a guess, not checked on a real Steam. A game in a small window will not be recognized.
- **Games from outside the stores** must be added by hand in the settings: the game files are not visible, so there is nothing to recognize it by.
- **Steam libraries on other disks** are not visible, so a game may get its name from the window title. `flatpak override --user --filesystem=/path/SteamLibrary:ro io.github.aveldev.MedalCraft` helps.
- **An X11 session in Flatpak** has no game detection. Use the AppImage for X11.

## Other limitations

- **The consent for the second screen** is separate. The portal does not allow selecting a monitor for the user, so the system shows its own list. MedalCraft checks the position of the selected monitor and rejects one other than in the settings. It cannot check this for a program window. After a refusal, or after sharing is stopped in the system, it does not ask until the next recording.
- **Drawing a screen region** on Wayland does not hide the MedalCraft window, because the program cannot bring it back by itself. Move it to the other monitor before you start.
- **Copying in Flatpak** requires the MedalCraft window to have the keyboard. If preparing a file takes longer and you switch to another program meanwhile, the file does not reach the clipboard; a message appears.
- **The message over the game:** KWin itself chooses the monitor (usually the one with the active window). GNOME does not have the message. On Plasma older than 6.6 and on X11 it is visible in a recording of the whole monitor.
- **Starting straight to the tray in Flatpak:** KWin knows our process number only after the window has been shown at least once. Until then the message may get into a recording of the monitor.
- **Hotkeys:** the system assigns the keys, and you change them in its settings. The program cannot impose them.
- **Process numbers from PipeWire** come from the computer, not from the sandbox, and this is how they are matched with windows. A game from another Flatpak (for example Steam) may give a different number; the sound is then looked for by the program name.
- **QuickSync** is not included in the Flatpak. Intel cards record through VAAPI.
- **AMD and Intel encoders in the sandbox** are in the extension `org.freedesktop.Platform.GL.default` in the branch `26.08-extra`. If H.264 through VAAPI does not work, install it: `flatpak install flathub org.freedesktop.Platform.GL.default//26.08-extra`.
- **VAAPI** always uses `/dev/dri/renderD128`. With two cards this may be the one that the game is not running on.

## Flatpak package permissions

The package **has no network access**: packages are made without the community and Google Drive, and live streaming is hidden.

| Permission | What for | Without it |
| --- | --- | --- |
| `--socket=wayland` | window, clipboard and message over the game | the program does not open |
| `--socket=fallback-x11`, `--share=ipc` | an X11 session and fast drawing in it; inactive on Wayland | does not work in X11 |
| `--device=dri` | VAAPI and NVENC | the processor encodes, which is noticeable in the game |
| `--socket=pulseaudio` | player sound and signals | silence in the program |
| `--filesystem=xdg-run/pipewire-0` | separate sound of every program and the microphone; the portal does not provide sound | only the whole system sound |
| `--filesystem=xdg-videos` | clips in the Videos folder | clips locked in `~/.var/app` |
| `--talk-name=org.kde.KWin` | game windows, described above | no game detection |
| `--talk-name=org.kde.StatusNotifierWatcher` | tray icon | no icon |
| `--talk-name=org.freedesktop.secrets` | tokens of the consents for recording the screen | a question after every start |
| `~/.steam`, `xdg-data/Steam` and their equivalents from the Steam Flatpak, `:ro` | names, numbers and covers of games | games without names and icons |
| Heroic and Lutris (`xdg-config/heroic`, `xdg-data/lutris/games`, `xdg-config/lutris/games` and their Flatpaks), `:ro` | the list of their games | these games are not recognized |

The Steam and Heroic folders also contain sign-in data. The access is read-only and the program reads only lists of games and pictures from them, but the permission itself
covers the whole folder. A narrower one is not enough: Steam keeps the list of libraries, the games and the covers in different subfolders. If you do not want to give it, take it away with `flatpak override`.

Portals (ScreenCast, GlobalShortcuts, Background, FileTransfer, file chooser) need no entries in the package.
Deliberately left out: `org.freedesktop.Flatpak`, `--filesystem=home` and `host`, `--device=all`, `--share=network`.

## What to check on CachyOS

1. `scripts/package-flatpak.sh dist` builds the package, `ffmpeg -encoders` inside has `h264_vaapi`, `h264_nvenc`, `libx264` and `aac`, and `ffmpeg -decoders` has `libdav1d` (without it AV1 clips cannot be watched or edited).
2. A Proton game, a native Steam game, a game from Heroic and one from Lutris: name, start of the recording, end with the game.
3. The message over a full-screen game: it is visible, does not take clicks and is not in a clip of the whole monitor.
4. The consent for the screen is asked for once, also after the program restarts.
5. A second monitor, a Discord window and a screen region; choosing a monitor other than in the settings gives an understandable message. Scale 125% and 150%.
6. Tracks: game, Discord, music, browser, microphone.
7. "Copy file" and Ctrl+V in Dolphin, in Discord from a package and from Flatpak, in a browser.
8. Tray, start with the system, a second start that opens the running window, hotkeys.
9. Processor load while recording 1440p and 4K.
