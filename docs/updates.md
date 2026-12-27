# Automatic updates (turned off)

The code is ready in `crates/updates`, but no package contains it. Without the `updates` build feature the program does not connect to the network,
does not check versions and shows nothing about it in the interface. This document describes how it works and what has to be done to turn it on.

## How it works

1. The program downloads `<address>/alpha.json` and `<address>/alpha.json.minisig`.
2. It checks the [minisign](https://jedisct1.github.io/minisign/) signature (Ed25519) with the public key built in at compile time.
   Without a good signature it reads nothing from the file.
3. It compares versions according to SemVer: `alpha.9` < `alpha.10` < `beta.1` < `rc.1` < a version without a suffix. It takes only a newer one.
   It saves the newest version it has been shown in `updates/newest.txt`. It rejects an older manifest, even one with a good signature,
   so nobody can take the program back to a version with a known bug.
4. It downloads the installer to a `.part` file in `%LOCALAPPDATA%\MedalCraft\MedalCraft\data\updates`. It stops when the file is longer than in the manifest,
   and then compares the size and SHA-256. A bad file is deleted at once.
5. It waits for the program to end normally. Nothing happens during recording or saving: the installer starts only after the engine is closed,
   when all files are saved.
6. Just before starting, it checks the hash once more and keeps the file open so that nobody can replace it. It runs it
   with `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CURRENTUSER`. Adding `/startagain=1` starts the new version in the background after the update.

| Where the program comes from | What the module does |
| --- | --- |
| Windows installer (`unins000.exe` is next to it) | Downloads and installs |
| Portable version, AppImage | Nothing. It may one day say that there is a new version; the user replaces the files (`Way::ByHand`) |
| Flatpak, distribution package, own build | Nothing, and it never asks the network: the store or system updates it (`Way::Store`) |

## Manifest

```json
{
  "format": 1,
  "channel": "alpha",
  "version": "0.1.0-alpha.7",
  "packages": [
    {
      "target": "windows-x86_64-setup",
      "url": "https://github.com/AvelDev/MedalCraft/releases/download/v0.1.0-alpha.7/MedalCraft-0.1.0-alpha.7-setup.exe",
      "size": 61234567,
      "sha256": "…"
    }
  ]
}
```

The `alpha` channel accepts every version, `beta` accepts `beta`, `rc` and final versions, `stable` only final ones. Unknown keys are allowed.
Changing the meaning of existing keys requires a new `format`: older programs will reject such a file and will have to be updated by hand.

## What to do to turn it on

1. **Key.** On the maintainer's computer, preferably offline: `minisign -G -p medalcraft.pub -s medalcraft.key`. The private key has a password
   and does not go to the repository, a server or GitHub Actions. Keep a copy in another place: without the key it is no longer possible to release an update
   for installed programs, and whoever has it can install anything on them.
2. **Address.** A permanent `https://` address for `alpha.json` and `alpha.json.minisig`, for example GitHub Pages. GitHub's "latest release" address
   skips prereleases, so it is not suitable.
3. **Consent and interface.** This does not exist yet and must be made before turning updates on:
   - an "Update by itself" setting (`config/default.toml`, `Settings`, `disclosure.rs`) and a question for consent, because today the program promises that it sends nothing by itself;
   - a message "The new version will be installed after closing" with a button to the list of changes, and only the information for the portable version and AppImage;
   - optionally an "Install now" button: active only when `Work::may_end()`, and with `start(true)`;
   - a note in `docs/install-windows.md` about what the program connects to.

   The place for it is `apps/desktop/src/gui/updates.rs`.
4. **Build.** In `scripts/package.ps1` set `MEDALCRAFT_UPDATE_KEY` (the second line of the `.pub` file) and `MEDALCRAFT_UPDATE_MANIFEST` (the address of `alpha.json`),
   and add `updates` to `--features gui`. Without these two variables even a program with the `updates` feature asks nobody.
5. **Every release.** First publish the installer, then describe and sign it, and upload the manifest with the signature last:

   ```powershell
   pwsh scripts/update-manifest.ps1 -Setup dist/<version>/MedalCraft-<version>-setup.exe -Url <address of the file in the release> -Out dist/updates
   minisign -S -s medalcraft.key -m dist/updates/alpha.json
   minisign -V -p medalcraft.pub -m dist/updates/alpha.json
   ```
6. **A trial on a separate computer or virtual machine:** from version N to N+1, also during recording, without a network, with a damaged file and with an old manifest.

## Things to remember

- Withdrawing a release: do not go back to an older number, release a newer one. A program that has seen the withdrawn version will not accept an older one.
- Whoever takes over the server can only hide new versions by showing an old manifest. They cannot plant their own file. The program does not detect such hiding.
- Changing the key: first a release signed with the old key that already has the new one built in.
- The installer has no Authenticode signature. SmartScreen does not ask about a file downloaded by the program, but Smart App Control may block it.
- Version N+1 is installed without questions, so it must not require administrator rights or a newer Windows than N.

## Tests

`cargo test -p medalcraft-updates` works on local data, without a network: the signature (a public example from the `minisign-verify` documentation, so there is no private key in the repository),
the manifest, version comparisons, going back, downloading and replacing the file. No test runs the real installer.
`cargo check -p medalcraft-desktop --features updates` checks the build with the interface.
