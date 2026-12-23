# Instalacja w Linuksie

Potrzebny jest 64-bitowy system z glibc 2.39 lub nowszą i z PipeWire: Ubuntu 24.04, Fedora 40, Debian 13 albo nowsze.
Nic więcej nie trzeba instalować: FFmpeg jest w paczce. Do nagrywania potrzebna jest karta z koderem wideo i jej sterownik.

1. Pobierz `MedalCraft-<wersja>-x86_64.AppImage` tylko ze strony [wydań](https://github.com/AvelDev/MedalCraft/releases)
   i sprawdź sumę: `sha256sum MedalCraft-*.AppImage`.
2. Połóż plik w stałym miejscu, np. w `~/Programy`, i nazwij go `MedalCraft.AppImage`. Stała nazwa przydaje się, gdy
   własne skróty systemu mają uruchamiać polecenia MedalCraft.
3. Pozwól go uruchamiać (`chmod +x ~/Programy/MedalCraft.AppImage`) i otwórz.

Przy pierwszym uruchomieniu MedalCraft dodaje się do menu programów. Jeśli przeniesiesz plik, uruchom go raz z nowego miejsca.
Gdy system zgłasza brak FUSE, zainstaluj pakiet `fuse3` albo uruchom plik z opcją `--appimage-extract-and-run`.

## Zgody i skróty

- **X11:** MedalCraft sam widzi okno gry i sam przejmuje skróty.
- **Wayland:** przy pierwszej grze system pyta, co nagrywać. Wybierz okno gry i zostaw włączone zapamiętanie wyboru.
- **KDE i GNOME 48 lub nowszy:** system pyta też o skróty. Zmienisz je potem w jego ustawieniach.
- **Inne pulpity, w tym Ubuntu 24.04:** Ustawienia → Skróty i długość pokazują polecenia. Dodaj w systemie własny skrót i wklej jedno z nich.

## Aktualizacja i usunięcie

Zakończ MedalCraft i podmień plik. Ustawienia i klipy zostają.

Aby usunąć program, uruchom `~/Programy/MedalCraft.AppImage --remove-data` i skasuj plik. Znikają ustawienia, lista wysyłania,
logowanie do Google Drive i wpis w menu. **Klipów, nagrań i zrzutów ekranu to nie rusza.** Aby zachować ustawienia, skasuj tylko
AppImage: wpis w menu przestanie się pokazywać.
