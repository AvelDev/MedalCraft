# Installing on Linux

There are two ways: a single AppImage file or a Flatpak package. [docs/linux-compatibility.md](linux-compatibility.md) says what works in each.

## AppImage

You need a 64-bit system with glibc 2.39 or newer and PipeWire: Ubuntu 24.04, Fedora 40, Debian 13 or newer.
There is nothing else to install: FFmpeg is in the package. Recording needs a graphics card with a video encoder and its driver.

1. Download `MedalCraft-<version>-x86_64.AppImage` only from the [releases](https://github.com/AvelDev/MedalCraft/releases) page
   and check its sum: `sha256sum MedalCraft-*.AppImage`.
2. Put the file in a permanent place, for example `~/Applications`, and name it `MedalCraft.AppImage`. A fixed name helps when
   your own system shortcuts run MedalCraft commands.
3. Make it executable (`chmod +x ~/Applications/MedalCraft.AppImage`) and open it.

On the first start MedalCraft adds itself to the application menu. If you move the file, run it once from its new place.
If the system reports that FUSE is missing, install the `fuse3` package or run the file with `--appimage-extract-and-run`.

## Flatpak

A package for KDE Plasma in a Wayland session (for example CachyOS). **It is new and has not been tested on a real computer yet.** It is not on Flathub or in the releases; you build it from the source.

1. Install the tools. CachyOS and Arch: `sudo pacman -S --needed flatpak flatpak-builder git python`.
2. Add Flathub and the build environment:

   ```sh
   flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
   flatpak install --user flathub org.freedesktop.Platform//26.08 org.freedesktop.Sdk//26.08 \
     org.freedesktop.Sdk.Extension.rust-stable//26.08 org.freedesktop.Sdk.Extension.llvm22//26.08
   ```

3. In the source folder run `scripts/package-flatpak.sh dist`. It needs a few GB of disk space. `--jobs 2` limits the load on the computer.
4. Install the result with `flatpak install --user dist/MedalCraft-<version>-x86_64.flatpak` and start MedalCraft from the menu.

The program sees only the Videos folder. To save clips on another disk, give it access:
`flatpak override --user --filesystem=/path/to/clips io.github.aveldev.MedalCraft`.
The permissions and the reason for each are in the [table](linux-compatibility.md#flatpak-package-permissions).

To remove it: `flatpak uninstall --delete-data io.github.aveldev.MedalCraft`. Clips in the Videos folder stay.

## Permissions and shortcuts

- **X11:** MedalCraft sees the game window and catches the shortcuts by itself.
- **Wayland:** at the first game the system asks what to record. Choose the game window and leave the option to remember the choice on.
- **Second screen on Wayland:** the system asks separately. Choose the same monitor or program as in the MedalCraft settings.
- **KDE and GNOME 48 or newer:** the system also asks about the shortcuts. You can change them later in its settings.
- **Other desktops, including Ubuntu 24.04:** Settings → Shortcuts shows commands. Add your own shortcut in the system and paste one of them.

## Updating and removing the AppImage

Quit MedalCraft and replace the file. Settings and clips stay.

To remove the program, run `~/Applications/MedalCraft.AppImage --remove-data` and delete the file. The settings, the logs
and the menu entry disappear. **Clips, recordings and screenshots are not touched.** To keep the settings, delete only
the AppImage: the menu entry stops appearing.
