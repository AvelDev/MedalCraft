# MedalCraft

Instructions for contributors are in `CONTRIBUTING.md` and `docs/development.md`.

## After every update

An update is any change that users can see: a feature, a changed behaviour or a fix. It is finished only when all of this is done, without being asked:

1. **Change list.** Add the change to the first entry of `apps/desktop/src/gui/releases.rs`, translate it with `scripts/translate.py`
   and make `CHANGELOG.md` again (`docs/development.md`, "List of changes"). Look through `git log` since the last version for changes that nobody wrote down.
2. **Version and date.** Raise `version` in `Cargo.toml`, give the entry `out: Some((version, (year, month, day)))` with the day of the build,
   and add the version to `packaging/linux/io.github.aveldev.MedalCraft.metainfo.xml`.
3. **Packages.** Build the Windows installer (`MedalCraft-<version>-setup.exe`) and the AppImage into `dist/<version>/`.
   On Linux: `scripts/package-linux.sh` in the image from `packaging/linux/Dockerfile`, and `scripts/package.ps1 -Exe` with a program built by `cargo xwin`.

A fix whose cause is not proven is described as what it changes, not as the end of the reported problem.
Commit, push and publish on GitHub only when the user asks for it.
