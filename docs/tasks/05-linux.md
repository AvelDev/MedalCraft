# Etap 5: Linux

Kod buduje się w CI, ale nikt nie uruchomił go na Linuksie. Pliki w `crates/platform/src/linux/` to puste miejsca
na przyszłe adaptery. Potrzebna jest maszyna z sesją graficzną i GPU; sama maszyna wirtualna nie wystarczy do 5.2.

## 5.1 Uruchomienie GUI na Linuksie

**Zakres:** X11 i Wayland; `x11grab`, dźwięk systemu przez PulseAudio/PipeWire-Pulse, odtwarzacz (cpal + ALSA),
schowek plików w Nautilusie, Dolphinie i Discordzie, okna wyboru plików, wykrywanie gier Steam i Proton.
Interfejs nie pokazuje opcji, które działają tylko na Windows.

**Pliki:** `apps/desktop/src/gui/`, `crates/capture/src/{video,audio}.rs`, `docs/development.md`

**Gotowe, gdy**
- [ ] Na X11 działa cała droga: gra, zapis z okna, edycja, kopiowanie pliku.
- [ ] Na Waylandzie nagrywanie zwraca jasny komunikat, a reszta aplikacji działa.
- [ ] Tabela funkcji w README odpowiada temu, co sprawdzono.

## 5.2 Wayland przez PipeWire

**Zakres:** ScreenCast portal (`ashpd`), strumień PipeWire, restore token trzymany jak dane wrażliwe, DMA-BUF do VAAPI/NVENC
z awaryjną kopią przez CPU, odmowa i cofnięcie zgody, zmiana rozmiaru okna.

**Pliki:** `crates/platform/src/linux/{portal,pipewire}.rs`, `crates/capture/src/video.rs`, `crates/runtime/src/lib.rs`

**Gotowe, gdy**
- [ ] Działa na GNOME i KDE, a kolejny start nie pyta ponownie o zgodę, jeśli portal na to pozwala.
- [ ] Odmowa zgody wraca do stanu „Nie nagrywam” z wyjaśnieniem.

## 5.3 Skróty globalne

**Zakres:** portal GlobalShortcuts na Waylandzie, `XGrabKey` na X11. Gdy portal nie istnieje, ustawienia podają polecenie,
które można przypisać w środowisku graficznym; wymaga to zdalnego zapisu klipu w działającej aplikacji.

**Pliki:** `crates/platform/src/hotkeys.rs`, `crates/platform/src/linux/`

**Gotowe, gdy**
- [ ] Skrót działa, gdy gra ma fokus, na X11 i KDE.
- [ ] Konflikt skrótu jest widoczny w ustawieniach.

## 5.4 Dźwięk samej gry

**Zakres:** dopasowanie węzłów PipeWire do drzewa procesów, także Proton. Gdy dopasowanie jest niepewne, aplikacja mówi o tym
i nie przełącza się po cichu na cały system.

**Pliki:** `crates/platform/src/linux/pipewire.rs`, `crates/capture/src/audio.rs`

**Gotowe, gdy**
- [ ] Klip z gry natywnej i z Protona nie zawiera dźwięku z Discorda.

## 5.5 Paczka dla Linuksa

**Zakres:** wybierz Flatpak albo AppImage. Przy Flatpaku sprawdź dostęp do procesów innych aplikacji, bo od niego zależy
wykrywanie gier. Plik `.desktop`, ikona, metadane AppStream.

**Gotowe, gdy**
- [ ] Paczka działa na Ubuntu i Fedorze bez instalowania zależności ręcznie.
