# Instalacja w Linuksie

Są dwie drogi: jeden plik AppImage albo pakiet Flatpak. Co działa w której, mówi [docs/linux-compatibility.md](linux-compatibility.md).

## AppImage

Potrzebny jest 64-bitowy system z glibc 2.39 lub nowszą i z PipeWire: Ubuntu 24.04, Fedora 40, Debian 13 albo nowsze.
Nic więcej nie trzeba instalować: FFmpeg jest w paczce. Do nagrywania potrzebna jest karta z koderem wideo i jej sterownik.

1. Pobierz `MedalCraft-<wersja>-x86_64.AppImage` tylko ze strony [wydań](https://github.com/AvelDev/MedalCraft/releases)
   i sprawdź sumę: `sha256sum MedalCraft-*.AppImage`.
2. Połóż plik w stałym miejscu, np. w `~/Programy`, i nazwij go `MedalCraft.AppImage`. Stała nazwa przydaje się, gdy
   własne skróty systemu mają uruchamiać polecenia MedalCraft.
3. Pozwól go uruchamiać (`chmod +x ~/Programy/MedalCraft.AppImage`) i otwórz.

Przy pierwszym uruchomieniu MedalCraft dodaje się do menu programów. Jeśli przeniesiesz plik, uruchom go raz z nowego miejsca.
Gdy system zgłasza brak FUSE, zainstaluj pakiet `fuse3` albo uruchom plik z opcją `--appimage-extract-and-run`.

## Flatpak

Pakiet dla KDE Plasma w sesji Wayland (np. CachyOS). **Jest nowy i nie był jeszcze sprawdzony na prawdziwym komputerze.** Nie ma go na Flathubie ani w wydaniach; zbudujesz go z kodu.

1. Zainstaluj narzędzia. CachyOS i Arch: `sudo pacman -S --needed flatpak flatpak-builder git python`.
2. Dodaj Flathub i środowisko do budowania:

   ```sh
   flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
   flatpak install --user flathub org.freedesktop.Platform//26.08 org.freedesktop.Sdk//26.08 \
     org.freedesktop.Sdk.Extension.rust-stable//26.08 org.freedesktop.Sdk.Extension.llvm22//26.08
   ```

3. W folderze z kodem uruchom `scripts/package-flatpak.sh dist`. Potrzeba kilku GB na dysku. `--jobs 2` ogranicza obciążenie komputera.
4. Zainstaluj wynik: `flatpak install --user dist/MedalCraft-<wersja>-x86_64.flatpak` i uruchom MedalCraft z menu.

Program widzi tylko folder Wideo. Aby zapisywać klipy na innym dysku, daj mu dostęp:
`flatpak override --user --filesystem=/sciezka/do/klipow io.github.aveldev.MedalCraft`.
Uprawnienia i powody każdego z nich są w [tabeli](linux-compatibility.md#uprawnienia-pakietu-flatpak).

Usunięcie: `flatpak uninstall --delete-data io.github.aveldev.MedalCraft`. Klipy w folderze Wideo zostają.

## Zgody i skróty

- **X11:** MedalCraft sam widzi okno gry i sam przejmuje skróty.
- **Wayland:** przy pierwszej grze system pyta, co nagrywać. Wybierz okno gry i zostaw włączone zapamiętanie wyboru.
- **Drugi ekran na Waylandzie:** system pyta osobno. Wybierz ten sam monitor lub program co w ustawieniach MedalCraft.
- **KDE i GNOME 48 lub nowszy:** system pyta też o skróty. Zmienisz je potem w jego ustawieniach.
- **Inne pulpity, w tym Ubuntu 24.04:** Ustawienia → Skróty pokazują polecenia. Dodaj w systemie własny skrót i wklej jedno z nich.

## Aktualizacja i usunięcie AppImage

Zakończ MedalCraft i podmień plik. Ustawienia i klipy zostają.

Aby usunąć program, uruchom `~/Programy/MedalCraft.AppImage --remove-data` i skasuj plik. Znikają ustawienia, logi
i wpis w menu. **Klipów, nagrań i zrzutów ekranu to nie rusza.** Aby zachować ustawienia, skasuj tylko
AppImage: wpis w menu przestanie się pokazywać.
