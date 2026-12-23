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

**Pliki:** `crates/platform/src/linux/{screen,secrets}.rs`, `crates/engine/src/screen.rs`, `crates/capture/src/video.rs`, `crates/runtime/src/lib.rs`

**Gotowe, gdy**
- [ ] Działa na GNOME i KDE, a kolejny start nie pyta ponownie o zgodę, jeśli portal na to pozwala.
  Przeszło na obu, z prawdziwym portalem, ale bez monitora i z programem udającym grę. Zostaje prawdziwa sesja i gra.
- [x] Odmowa zgody wraca do stanu „Nie nagrywam” z wyjaśnieniem.

**Wyniki (23.12.2026).** Fedora 45: KWin 6.8.4 (`--virtual`) z xdg-desktop-portal-kde 6.8.4 oraz GNOME Shell 51.2 (`--headless`,
makieta logind) z portalem GNOME 51.0; xdg-desktop-portal 1.22.2, PipeWire 1.6.12, gnome-keyring, NVENC na RTX 4070.

- KDE: zgoda w oknie systemu na okno i na monitor, klipy H.264 1080p 60 kl./s z dwiema ścieżkami dźwięku, zrzut ekranu i długie nagranie.
- GNOME: zgoda na okno i klipy z niego. Strumień ma tam rozmiar monitora, a okno wycina się z metadanych. Monitora nie próbowano.
- Zmiana rozmiaru okna wznawia źródło na obu pulpitach; klip obejmuje obraz sprzed zmiany i po niej.
- Token jest w Secret Service. Po restarcie aplikacji żaden pulpit nie pyta. Nowe okno gry: KDE nie pyta, GNOME nie pyta tylko wtedy, gdy gra ma plik `.desktop`.
- Odmowa (KDE) i zakończenie udostępniania (KDE przez D-Bus, GNOME ikoną w pasku) dają „Nie nagrywam” z wyjaśnieniem i sposobem powrotu.
- Aplikacja, która wyszła bez odebrania przez rodzica (zombie), nie jest już brana za działającą grę.
- **Nie zrobiono:** DMA-BUF do VAAPI/NVENC. Osobny proces FFmpeg nie przyjmie takich buforów, więc obraz zawsze idzie przez pamięć CPU.

**Do sprawdzenia przez człowieka:** prawdziwa gra na GNOME i KDE (także pełny ekran i Proton przez XWayland), narzut kopii przez CPU
w 1440p i 4K, monitor na GNOME, karty AMD i Intel.

## 5.3 Skróty globalne

**Zakres:** portal GlobalShortcuts na Waylandzie, `XGrabKey` na X11. Gdy portal nie istnieje, ustawienia podają polecenie,
które można przypisać w środowisku graficznym; wymaga to zdalnego zapisu klipu w działającej aplikacji.

**Pliki:** `crates/platform/src/hotkeys.rs`, `crates/platform/src/linux/{keys,shortcuts}.rs`, `crates/platform/src/instance.rs`

**Gotowe, gdy**
- [ ] Skrót działa, gdy gra ma fokus, na X11 i KDE.
  Działa z programem udającym grę w Xvfb i w KWin bez monitora. Zostaje prawdziwa gra, zwłaszcza pełnoekranowa.
- [x] Konflikt skrótu jest widoczny w ustawieniach.

**Wyniki (23.12.2026).** Te same środowiska co w 5.1 i 5.2; klawisze wciskane przez XTEST, fake input KWin i RemoteDesktop w Mutterze.

- X11, KDE i GNOME: z fokusem na oknie gry zadziałały zapis klipu, zrzut ekranu oraz początek i koniec długiego nagrania.
- X11: Num Lock i Caps Lock nie przeszkadzają, przytrzymanie daje jeden klip, zmiana układu klawiatury nie gubi skrótów.
- Konflikt: na X11 zajęte skróty wymienia strona „Skróty i długość”. W KDE ostrzega okno systemu, a skrót bez klawiszy ma w ustawieniach „Brak skrótu” z wyjaśnieniem.
- Na Waylandzie klawisze przydziela system: nasze są propozycją, ustawienia pokazują te prawdziwe, a „Zmień skróty” otwiera stronę MedalCraft w ustawieniach KDE.
  W GNOME ten przycisk nie był sprawdzony.
- Okno KDE z pytaniem chowało się pod oknem aplikacji, dlatego pytamy dwie sekundy po starcie, a do odpowiedzi aplikacja o nim przypomina.
- Bez portalu (GNOME bez pliku `.desktop`) ustawienia pokazują polecenia. Wszystkie trzy zadziałały w około 10 ms; bez działającej aplikacji kończą się błędem.

**Do sprawdzenia przez człowieka:** gra pełnoekranowa na X11 (gra, która przejmuje całą klawiaturę, blokuje `XGrabKey`) i na KDE, Proton.

## 5.4 Dźwięk samej gry

**Zakres:** dopasowanie węzłów PipeWire do drzewa procesów, także Proton. Gdy dopasowanie jest niepewne, aplikacja mówi o tym
i nie przełącza się po cichu na cały system.

**Pliki:** `crates/platform/src/linux/pipewire.rs`, `crates/engine/src/policy.rs`

**Gotowe, gdy**
- [ ] Klip z gry natywnej i z Protona nie zawiera dźwięku z Discorda.
  Sprawdzone z programami, które udają grę i Discorda, natywnie i pod Wine 9.0. Zostaje prawdziwy Proton i prawdziwy Discord.

**Wyniki (23.12.2026).** PipeWire 1.0.5 (Ubuntu 24.04, X11) i 1.6.12 (Fedora 45, KDE), WirePlumber, wirtualne głośniki.
Gra grała 440 Hz, „Discord” i muzyka 1000–3000 Hz.

- Gra natywna przez PulseAudio i przez PipeWire: w klipie tylko 440 Hz. Obce tony są co najmniej 45 dB ciszej, na poziomie przecieku pomiaru.
- Wine: tak samo, także gdy dźwięk gra inny proces niż okno gry, a „Discord.exe” działa pod Wine z innym folderem.
- Gra bez dźwięku: po 15 s aplikacja podaje, czego nie znalazła i co teraz słychać; ścieżka gry jest pusta, bez Discorda.
- Restart PipeWire w trakcie: aplikacja wraca do nagrywania dźwięku gry.
- Dźwięk względem obrazu wypada tak samo jak przy „Cały system”: w KDE bez karty graficznej wyprzedza obraz o około 80 ms.
- „Tylko gra” bez znanej gry albo bez wsparcia systemu nagrywa cały system, tak jak wcześniej, ale teraz mówi o tym (także na Windows).
- Przy okazji: raz na około 25 prób KWin udostępnił okno, z którego nie przyszedł żaden obraz. Aplikacja otwiera wtedy udostępnienie jeszcze raz.

**Do sprawdzenia przez człowieka:** gra z Protona na Steamie i Discord (natywny i z Flatpaka), dźwięk przestrzenny 5.1,
synchronizacja obrazu z dźwiękiem na prawdziwej karcie.

## 5.5 Paczka dla Linuksa

**Zakres:** wybierz Flatpak albo AppImage. Przy Flatpaku sprawdź dostęp do procesów innych aplikacji, bo od niego zależy
wykrywanie gier. Plik `.desktop`, ikona, metadane AppStream.

**Pliki:** `scripts/package-linux.sh`, `scripts/crate-licenses.py`, `packaging/linux/`, `crates/platform/src/linux/menu.rs`, `docs/instalacja-linux.md`

**Gotowe, gdy**
- [ ] Paczka działa na Ubuntu i Fedorze bez instalowania zależności ręcznie.
  Działa w kontenerach z pakietami ich pulpitów, bez monitora i z programem udającym grę. Zostaje zwykła instalacja obu systemów.

**Decyzja: AppImage.** Flatpak ma własną przestrzeń procesów, więc aplikacja nie widzi `/proc` gier, a od tego zależą wykrywanie gier
i „Tylko gra”. Wynika to z dokumentacji Flatpaka; paczki Flatpak nie zbudowano.

**Wyniki (23.12.2026).** `MedalCraft-0.1.0-x86_64.AppImage`, 81 MB, zbudowany na Ubuntu 24.04, z FFmpeg i licencjami w środku.

| | Ubuntu 24.04.5, `ubuntu-desktop-minimal` | Fedora 45, `workstation-product-environment` |
| --- | --- | --- |
| Brakujące biblioteki (`ldd`), start przez FUSE | 0, tak | 0, tak |
| Pulpit | GNOME Shell 46.0 | GNOME Shell 51.2 |
| Zgoda, klip 1080p (NVENC), zrzut | tak | tak, a zapamiętana zgoda działa z oo7 |
| Dźwięk „Tylko gra” | tylko gra | tylko gra |
| Skróty | brak portalu: ustawienia podają polecenia ze ścieżką AppImage; zapis klipu i zrzut zadziałały | klawisze od GNOME, F8 zapisuje klip, po restarcie bez pytania |
| Wpis w menu z ikoną, `--remove-data` | tak, klipy zostają | tak, klipy zostają |

- Bibliotek nie sprawdzano z dodatkami: `ldd` i start przez FUSE poszły przed doinstalowaniem narzędzi do prób.
- Sterownik NVIDIA pochodził z kontenera, a logind był makietą.
- `desktop-file-validate` i `appstreamcli validate` nie zgłaszają błędów.
- Wymaga glibc 2.39, więc nie ruszy na Ubuntu 22.04 ani Debianie 12.
- **Nie zrobiono:** budowanie AppImage w CI i dołączanie go do wydania (`release.yml` tworzy tylko paczki Windows).

**Do sprawdzenia przez człowieka:** AppImage na świeżo zainstalowanym Ubuntu i Fedorze: podwójne kliknięcie w menedżerze plików, wpis w menu,
nagranie prawdziwej gry ze zwykłym sterownikiem.
