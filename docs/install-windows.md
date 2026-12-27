# Installing on Windows

You need 64-bit Windows 10 version 2004 or newer, or Windows 11. There is nothing else to install:
FFmpeg is in the package. The files are on the [releases](https://github.com/AvelDev/MedalCraft/releases) page:

| File | Who it is for |
| --- | --- |
| `MedalCraft-<version>-setup.exe` | Normal installation, without administrator rights |
| `MedalCraft-<version>-portable.zip` | No installation: extract it and run `medalcraft-desktop.exe` |
| `SHA256SUMS.txt` | Sums for checking both files |

## The “Windows protected your PC” warning

MedalCraft is free and has no paid digital signature. Windows therefore does not know the publisher and shows a blue
SmartScreen window at the first start. The browser may also warn you that the file is not commonly downloaded.

1. Download the file only from the releases page above.
2. Check its sum (below).
3. If it matches, choose “More info” in the window and then “Run anyway”.

If the sum does not match, do not run the file. Delete it and download it again.
On Windows 11 with Smart App Control on, an unsigned program may be blocked with no way to allow it.
Do not turn it off just for MedalCraft: turning it back on may require a system reset.

## Language

The installer first asks for the language and suggests the one Windows uses. The program gets the same language at its first start; you can change it in the settings.
An update does not change the language of the program. The portable version starts in the Windows language, or in English if it does not know that one.

## Checking the SHA-256 sum

The sum confirms that the file on your disk is the same as on the release page. In the folder with the downloaded file,
right-click an empty area, choose “Open in Terminal” and type (with the right file name):

```powershell
Get-FileHash .\MedalCraft-0.1.0-alpha.7-setup.exe
```

Compare the result with the line for this file in `SHA256SUMS.txt`. Upper and lower case do not matter.

## Updating

Run the newer installer. It closes a running MedalCraft by itself and waits until it saves the current clip or recording.
If the program does not finish within a few minutes, the installer stops and changes nothing. Settings
and the library stay. You can go back to an older version, but it may refuse a settings file from a newer one and ask what to do.

For the portable version, quit the program (the icon next to the clock → “Quit”) and replace the whole folder.
Both versions use the same settings.

## Uninstalling

Windows Settings → Apps → MedalCraft → Uninstall. This removes the program, the Start menu shortcut and starting with the system.
The uninstaller asks whether to delete the settings and logs too; by default they stay.
**Clips, recordings and screenshots are never deleted.** They are in the folder from Settings → Storage, usually `Videos\MedalCraft`.

For the portable version, turn off starting with the system in the settings and delete the folder. Settings are in `%APPDATA%\MedalCraft`
and logs in `%LOCALAPPDATA%\MedalCraft`.

## When something does not work

Settings → Report a problem → “Prepare a report”. It creates a ZIP file that you can look through completely before saving it.
Attach it to an [issue on GitHub](https://github.com/AvelDev/MedalCraft/issues); issues are public. MedalCraft sends nothing by itself.

The report contains logs of the last runs, the program version, hardware data (Windows, processor, memory, graphics card, monitors, type of disk),
some of the settings and the number of clips. It has no names of clips, games, programs and devices, no folders, accounts or addresses. A description of the problem is included only if you write one.

Logs take at most 50 MB, and the oldest ones are deleted automatically.

## Installing without windows

`MedalCraft-<version>-setup.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART` installs or updates without questions.
Choose the language with an extra option, for example `/LANG=pl` (the names are in `installer/languages.iss`); without it the Windows language is used.
If the program was running, it returns to the tray afterwards. Uninstalling: `unins000.exe /VERYSILENT /SUPPRESSMSGBOXES`; the settings stay.
