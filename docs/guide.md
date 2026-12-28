# MedalCraft early alpha: a short guide

MedalCraft keeps the last minutes of your game in memory. Press F8 and the last 30 seconds are saved as a clip on your disk.
The program starts in English. You can choose another language in the first step or in Settings → App → Language.
This guide describes Windows; for Linux see https://github.com/AvelDev/MedalCraft/blob/main/docs/install-linux.md.
This is an early public alpha. Expect bugs, and don't rely on it for anything you can't repeat.

## What you need

- 64-bit Windows 11, or Windows 10 version 2004 or newer. FFmpeg is in the package.
- A graphics card with a video encoder (NVIDIA, AMD or Intel). Without one the processor does the recording, but the game may run slower.
- About 170 MB for the program, plus space for clips: one minute takes roughly 120 MB.

## Installation

1. Download the program only from https://github.com/AvelDev/MedalCraft/releases and run `MedalCraft-…-setup.exe`. You don't need administrator rights.
2. Windows shows a blue window, “Windows protected your PC”, because the program has no paid digital signature.
   First compare the result of `Get-FileHash <file>` in PowerShell with the SHA-256 sum in `SHA256SUMS.txt` on the release page.
   If they match, choose “More info” and then “Run anyway”.
3. If Windows blocks the file without giving you that choice, Smart App Control is on. Don't turn it off, just let us know.

Version without installation: extract the whole `…-portable.zip` file and run `medalcraft-desktop.exe`.
Install a newer version over the current one. Your settings and clips stay.

## Your first clip

1. Go through the first steps: folder, shortcut, microphone, encoder and a test clip.
2. Start a game. Recording begins by itself. If the program asks whether something is a game, answer.
3. After a good moment press F8. You hear a short sound and a confirmation appears in the corner.
4. The clip is in the Library. You can watch it, trim it, copy it and paste it in a chat (Ctrl+V).
   You can also drag it with the mouse from the Library straight into a chat, a browser or a folder; the original stays where it is.

B puts a marker at the shown moment of a clip and takes away the one that is there. F2 changes the name.
“Save the sound” in the menu of a clip makes an MP3 of it with your edits, and on Windows “Share…” opens the share window of the system.

In the editor S cuts the clip at the playhead, and Delete removes the chosen part. A removed part stays dimmed on the timeline and can be brought back.
“Export” in the menu of a clip saves it with its edits, markers and albums to one `.medalcraft` file, and “Import a video” reads such a file.

Shift+F8 starts and stops a long recording, Ctrl+F8 takes a screenshot. When you close the window, it hides next to the clock and keeps recording.

To stream live, open Settings → Recording → Live streaming, turn on a service and paste its stream key. Then choose “Go live” in the recording menu at the top.
The key is kept in the keyring of the system. Viewers hear the game and the microphone; voice chat and music are off until you turn them on.

To exit the program, right-click its icon there and choose “Quit”.

## What is worth checking

We have not tested these things live yet, so your feedback helps most here:

- Real games: whether they were detected, whether the clip has picture and sound, and whether the game slowed down.
- A game in exclusive full screen, in a borderless window and in a normal window.
- A Discord call: whether the clip has it on a separate track and not in the game sound.
- The microphone turned on in the settings during a game. The bars in Settings → Audio show how loud each recorded source is.
- Headphones unplugged and plugged back in during recording.
- The computer put to sleep and woken up during recording.
- Changing the resolution, disconnecting a monitor or moving the game to another one.

Apart from that, use the program as usual: albums, search, the editor, the trash, used space (Settings → Storage).

## When something doesn't work

1. Open Settings → Report a problem, write what happened and choose “Prepare a report”. It is best to do it right after the error.
   After a crash the program suggests it by itself at the next start.
2. Look through the contents and choose “Save ZIP…”.
3. Open an issue at https://github.com/AvelDev/MedalCraft/issues and attach the ZIP. Issues are public.
   Add the time of the error and the name of the game, because the report doesn't contain it.

The report contains: logs of the last runs, the program version, hardware data (Windows, processor, memory, graphics card, monitors,
type of disk), some of the settings, the number of clips and your description.
It does not contain: videos, pictures and sound, names of clips, games, programs and devices, folders, accounts or addresses.
The program sends nothing by itself. Live streaming sends only after “Go live”.

## Known limits

- Everything works only on your computer. There are no accounts and clips are not uploaded.
  Voice Clipping (off by default) downloads VOSK from the internet once; your voice never leaves the computer.
- A stream of the whole screen may be interrupted by the service when nothing moves on it. SRT works without a key or password.
- Game events (Settings → Games, off by default) work with Counter-Strike 2, Dota 2, League of Legends, Teamfight Tactics, Rocket League and osu! with tosu.
  Names of clips from the games are in English. Your own replay in osu! from the last 24 hours counts like a played map.
- Picture protected against recording (for example films from streaming services) is black. The overlay may not be visible in a game in exclusive full screen.
- In games with a protection system nothing appears above the game: no messages and no quick settings. The save sound stays. You can change this in the settings.
- Separating the game sound from the voice chat needs Windows 11 or an up-to-date Windows 10.
- A change of the clip folder works after the program is restarted.
- The camera, your picture and the text over a clip are not in the file in the folder. They are added when you copy or share the clip, which takes a moment.
- Videos added to the folder outside the program have no thumbnail.

## How to uninstall

Windows Settings → Apps → MedalCraft → Uninstall. The program asks whether to delete the settings and logs too.
Clips, recordings and screenshots always stay, usually in `Videos\MedalCraft`. Delete them yourself if you want to.
With the version without installation, first turn off “Start with the system” (Settings → App), then delete its folder.
Settings are in `%APPDATA%\MedalCraft` and logs in `%LOCALAPPDATA%\MedalCraft`.
