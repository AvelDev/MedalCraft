# Etap 5: Linux

Próby szły w kontenerach Dockera na Windows (23.12.2026), bez prawdziwego Linuksa, monitora i gry. Kryterium z `[x]` jest
sprawdzone w całości; przy `[ ]` jest napisane, co działało w kontenerze, a co zostaje dla człowieka na prawdziwym Linuksie.

## 5.1 Uruchomienie GUI na Linuksie

**Zakres:** X11 i Wayland; `x11grab`, dźwięk systemu przez PulseAudio/PipeWire-Pulse, odtwarzacz (cpal + ALSA),
schowek plików w Nautilusie, Dolphinie i Discordzie, okna wyboru plików, wykrywanie gier Steam i Proton.
Interfejs nie pokazuje opcji, które działają tylko na Windows.

**Pliki:** `apps/desktop/src/gui/`, `crates/capture/src/{video,audio}.rs`, `docs/development.md`

**Gotowe, gdy**
- [ ] Na X11 działa cała droga: gra, zapis z okna, edycja, kopiowanie pliku.
  Przeszła w Xvfb z oknem udającym grę ze Steam. Zostaje prawdziwa gra w prawdziwej sesji.
- [x] Na Waylandzie nagrywanie zwraca jasny komunikat, a reszta aplikacji działa.
- [x] Tabela funkcji w README odpowiada temu, co sprawdzono.

**Wyniki (23.12.2026).** Ubuntu 24.04, Xvfb, Openbox i picom, PipeWire 1.0.5, FFmpeg 9.0.2-39, NVENC na RTX 4070 przez kontener.

- Program z `steamapps/common` z oknem 60 kl./s i tonem 440 Hz został wykryty jako gra. Klip z okna (H.264 1080p, dwie ścieżki dźwięku) odtworzył się,
  edytor zapisał przycięty klip, a schowek dostał `text/uri-list` z plikiem. Długie nagranie też się zapisało.
- `x11grab` nie zauważa nowego rozmiaru okna i dawał czarny obraz. Rozmiar jest teraz częścią celu, więc źródło startuje ponownie, a bufor zostaje.
- Bez menedżera kompozycji (samo Openbox) zasłonięta część okna jest czarna. GNOME, KDE i Cinnamon zawsze go mają.
- Każdy monitor z XRandR nagrywa się osobno; wcześniej wszystkie tworzyły jeden obraz.
- Wayland (Fedora 45, KWin 6.8.4 `--virtual`): komunikat, że potrzebna jest sesja X11; biblioteka, odtwarzanie i edytor działały. Task 5.2 to zmienia.
- Interfejs pokazuje tylko enkodery Linuksa, a zachowanie przy zamknięciu okna tylko wtedy, gdy pulpit ma zasobnik.
- Narzędzia uruchomione przez grę ze Steam (z `/usr`, z folderu Wine) nie są już brane za grę.
- Testy jednej instancji na gnieździe abstrakcyjnym przeszły pierwszy raz na Linuksie.

**Do sprawdzenia przez człowieka:** prawdziwa gra ze Steam i z Protona w sesji X11 (zapis z okna, zmiana na pełny ekran, edycja), wklejenie
klipu w Nautilusie, Dolphinie i Discordzie, okna wyboru plików, ikona w zasobniku, VAAPI na AMD lub Intelu.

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
