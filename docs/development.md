# Środowisko deweloperskie

## Wspólne

Rust przez rustup; wersja w rust-toolchain.toml. Cargo.lock jest wersjonowany.
Toolchain 1.99.1 jest punktem reprodukowalności, nie deklaracją MSRV.
Po aktualizacji zależności uruchom cały CI. Repo nie zawiera sekretów ani SDK GPU.

## Linux (Ubuntu 24.04 / Debian — nazwy pakietów mogą się różnić)

Podstawowy build potrzebuje Rust, linkera C oraz nagłówków PipeWire i libclang (z nich powstają powiązania dla Waylanda):

```sh
sudo apt-get update
sudo apt-get install -y build-essential pkg-config libpipewire-0.3-dev clang libclang-dev
cargo build --workspace --locked
```

Zależności integracyjne oraz opcjonalne GUI:

```sh
sudo apt-get install -y libdbus-1-dev libudev-dev libasound2-dev libfontconfig-dev \
  libwayland-dev libxkbcommon-dev libx11-dev libxcb1-dev libx11-xcb-dev \
  libxcb-shape0-dev libxcb-xfixes0-dev libegl1-mesa-dev
scripts/fetch-ffmpeg.sh ~/ffmpeg          # FFmpeg z dystrybucji bywa starszy niż wymagane 8.1
MEDALCRAFT_FFMPEG=~/ffmpeg/ffmpeg cargo run -p medalcraft-desktop --features gui --locked
```

`libasound2-dev` jest potrzebne do dźwięku w odtwarzaczu GUI (cpal), `libfontconfig-dev` do czcionek.
Eksperymentalna flaga `ffmpeg` wymaga jeszcze pakietów `libavcodec-dev libavformat-dev libavutil-dev libswresample-dev`.

W sesji X11 okno gry nagrywa się w całości tylko z menedżerem kompozycji (GNOME, KDE i Cinnamon mają go zawsze).
Bez niego (np. samo Openbox) zasłonięta część okna jest czarna. Zmiana rozmiaru okna wznawia źródło, a bufor zostaje.

W sesji Wayland źródło wybiera się w oknie systemu (portal ScreenCast). Aplikacja prosi o okno albo monitor, zależnie od
ustawienia „Źródło obrazu”, a token zgody trzyma w Secret Service, osobno dla każdego pliku ustawień. Bez Secret Service
system pyta po każdym starcie. KDE poznaje nowe okno tej samej gry; GNOME tylko wtedy, gdy gra ma plik `.desktop`,
w przeciwnym razie pyta przy każdym uruchomieniu gry (monitor nie ma tego ograniczenia). Portal zna nazwę aplikacji dopiero,
gdy w systemie jest `io.github.aveldev.MedalCraft.desktop`. Obraz idzie przez pamięć CPU: osobny proces FFmpeg nie przyjmie DMA-BUF.

Skróty globalne: na X11 `XGrabKey`, na Waylandzie portal GlobalShortcuts (KDE, GNOME od 48). Portal wymaga nazwy aplikacji, więc
bez pliku `.desktop` nie działa. Wtedy, i na pulpitach bez portalu, ustawienia pokazują polecenia do własnych skrótów systemu:
`medalcraft-desktop --save-clip`, `--toggle-recording`, `--screenshot`, `--add-mark`, `--overlay`. Wykonuje je działająca aplikacja; kod wyjścia 1 oznacza,
że nie działa albo nie odpowiada. Przytrzymanie ich nie dotyczy: skrót systemu działa od razu. Z własnym plikiem ustawień potrzebne jest też to samo `--config`. Na Windows tych poleceń nie ma.

Dla keyring potrzebny działający Secret Service i odblokowana kolekcja.
Driver GPU musi udostępniać wybrany encoder. VAAPI wymaga m.in. libva i właściwego
drivera; NVENC sterownika NVIDIA; QSV właściwego runtime Intel. FFmpeg z dystrybucji
może mieć inny zestaw encoderów niż oczekiwany. Nie uruchamiaj aplikacji jako root, aby obchodzić portal lub dostęp do urządzeń.

## Windows

- Visual Studio 2022 Build Tools: Desktop development with C++, MSVC x64/x86.
- Windows 10/11 SDK (np. 10.0.22621 lub nowszy), target x86_64-pc-windows-msvc.
- Rustup, Git; uruchamiaj kompilację w Developer PowerShell for VS.
- Runtime do process-specific loopback: Windows build >=19041 (Windows 10 2004) z aktualizacjami;
  poniżej 20348 aplikacja sprawdza próbą, czy działa.

```powershell
rustup target add x86_64-pc-windows-msvc
cargo build --workspace --locked
cargo check -p medalcraft-cli --features windows-native,cloud --locked
cargo run -p medalcraft-desktop --features gui --locked
pwsh scripts/check.ps1
```

Aplikacja używa programu `ffmpeg.exe`. Wersję z paczki, z przypiętą sumą, pobiera
`pwsh scripts/fetch-ffmpeg.ps1 -To <folder>`; z `-WithProbe` dokłada `ffprobe.exe` dla testów. Wskaż ją w `MEDALCRAFT_FFMPEG`.
Kompilacja dla MSVC wbudowuje bibliotekę C (`.cargo/config.toml`), żeby program działał bez pakietu Visual C++.

Eksperymentalna flaga `ffmpeg` (libav w procesie) jest osobna: dostarcz zgodny shared SDK z nagłówkami, bibliotekami
importowymi MSVC i DLL oraz libclang dla bindgen. Ustaw FFMPEG_DIR na katalog SDK
z include i lib, a PATH rozszerz o jego bin i lokalizację libclang (lub LIBCLANG_PATH).
Następnie uruchom `cargo check -p medalcraft-cli --features windows-native,cloud,ffmpeg`.
CI kompiluje ją tylko na Linuksie, a paczka jej nie używa.

## Google Drive

Konta społeczności i ich serwer: [server-local.md](server-local.md).

Utwórz własny projekt Google Cloud, włącz Drive API i skonfiguruj consent screen
oraz klienta OAuth typu Desktop. Użyj drive.file i PKCE, dodaj konta testowe zgodnie
z trybem projektu. Zbuduj aplikację z `--features cloud`, włącz chmurę w ustawieniach
i podaj client ID (lub MEDALCRAFT_GOOGLE_CLIENT_ID). Jeżeli Google wymaga przy wymianie
kodu sekretu klienta Desktop, ustaw MEDALCRAFT_GOOGLE_CLIENT_SECRET w środowisku.
Logowanie: GUI → Ustawienia → Google Drive → Zaloguj w przeglądarce albo polecenie `login` w konsoli CLI.
Tokeny trafiają do systemowego magazynu poświadczeń. Nie commituj refresh/access tokenów. Korzystanie z chmury
podlega limitom i warunkom dostawcy; projekt nie oferuje własnego hostingu.

## Interfejs

Widoki są w `apps/desktop/ui/`, logika w `apps/desktop/src/gui/`. Kolory, odstępy i rozmiary
pochodzą z `theme.slint`, wspólne kontrolki z `widgets.slint`. Zasady i stany widoków opisuje
[ui-design.md](ui-design.md), a klikalny prototyp leży w `design/`.
Jego filmy nie są w repo; tworzy je `design/media-src/render.py`.
Do prób bez ruszania własnych ustawień wskaż osobny plik w `MEDALCRAFT_CONFIG`
i ustaw w nim `clips.directory` oraz `capture.target = "test-pattern"`.
Taka aplikacja działa obok normalnej: ma własną blokadę instancji, bazę wysyłek i konto. Skrót ustaw inny.

Każdą próbę uruchamiaj z `MEDALCRAFT_TEST_AUDIO_OUTPUT=silent`: podgląd i sygnały działają jak zwykle, ale dźwięk nie trafia do żadnego urządzenia.
`scripts/trial-game.ps1` sprawdza całą drogę na prawdziwym przechwytywaniu: wykrycie gry, nakładkę, klip i zrzut samego okna, koniec z końcem gry.
Pokazuje na pół minuty zielone okno na głównym ekranie. Grę udaje `cargo build -p medalcraft-platform --example trial_game`.
Testy jednostkowe mają to domyślnie. Dźwięk w pliku sprawdzaj przez FFmpeg, nie słuchem.
Ustaw też `MEDALCRAFT_TEST_CLIPBOARD` na plik: skopiowane ścieżki i teksty trafiają wtedy do niego, a nie do schowka osoby przy komputerze.
Schowek jest wspólny także dla ukrytego pulpitu i osobnej stacji okien.
`MEDALCRAFT_TEST_ENCODERS=software` pomija próby kodeków karty graficznej, więc testy nie zabierają jej grze, w którą ktoś właśnie gra.
`MEDALCRAFT_TEST_WINDOWS_BUILD=19045` udaje Windows 10 na nowszym: monitor nagrywa wtedy `ddagrab` zamiast `gfxcapture`, a dźwięk programów zależy od próby.
Z tą zmienną prawdziwe ekrany sprawdza `cargo test -p medalcraft-runtime --features windows-native --test duplication -- --ignored --nocapture`. Obraz zostaje w pamięci.
AV1 na karcie graficznej sprawdza `cargo test -p medalcraft-capture --test av1 -- --ignored --nocapture`: kilka sekund obrazu testowego, bez okien, dźwięku i ekranu. Uruchamiaj, gdy nikt nie gra.

Drugi obraz z prawdziwych monitorów sprawdza się dwoma oknami z zegarem: `cargo build -p medalcraft-platform --example trial_clock`. Paski w oknie to milisekundy zapisane bitami,
więc przesunięcie między plikami da się policzyć z klatek bez oglądania ekranu.
Robi to `python scripts/trial-second-screen.py --yes`, około 7 minut. Pokazuje dwa małe okna z paskami i nagrywa oba monitory, więc uruchamiaj go tylko za zgodą osoby przy komputerze i nigdy, gdy gra.
Bez `--yes` sprawdza same ustawienia i niczego nie pokazuje. Opis kroków jest na początku pliku. `--part sizes` sprawdza pytanie o rozmiar, zapamiętany limit i zmniejszanie nowych klipów na pulpicie, którego nikt nie widzi, ale też uruchamia program.

Nagranie samego ekranu sprawdza się w konsoli `medalcraft-cli --config <osobny plik>`: `screen 0` nagrywa monitor 0, `screen 0 100,100,1280,720` jego fragment, a `rec` kończy.
To nagrywa prawdziwy ekran, więc tylko za zgodą osoby przy komputerze.

Wygląd i klawisze okna da się sprawdzić bez uruchamiania programu: `gui/offscreen.rs` rysuje je w pamięci, bez okna, karty graficznej i schowka.
`MEDALCRAFT_TEST_LENGTH=<sekundy>` wydłuża klip w `cargo test -p medalcraft-runtime --test length_e2e`; bez niego ma 12 s. Ta próba nie rejestruje skrótów.

Wszystkie widoki naraz rysuje `every_view_can_be_drawn`: `MEDALCRAFT_GALLERY="pl,de library settings"` to języki i początki nazw obrazów,
a `MEDALCRAFT_GALLERY_LOOK=<plik>` plik ustawień z sekcją `[look]`, `MEDALCRAFT_GALLERY_SMALL=1` najmniejsze okno. Koszt jednej klatki motywu: `MEDALCRAFT_TEST_PACE=1` i `cost_of_a_picture`.

Z `MEDALCRAFT_TEST_PICTURES=<folder>` testy zapisują tam obrazy PNG do obejrzenia: `cargo test -p medalcraft-desktop --features gui gui::fit`.

Rozdzielanie prawdziwych programów sprawdza `cargo build -p medalcraft-platform --features windows-native --example trial_programs`, a potem
`target\debug\examples\trial_programs.exe --yes`, około 30 sekund. Trzy kopie grają bardzo ciche tony (66 dB poniżej pełnej głośności), a nagrywane są tylko one.
Uruchamiaj ją za zgodą osoby przy komputerze i nigdy, gdy gra: gra też by się nagrała. Bez `--yes` tylko mówi, co zrobi.

Tylko gdy próba musi nagrać dźwięk systemu, ustaw `MEDALCRAFT_TEST_AUDIO_OUTPUT` na identyfikator urządzenia wyjściowego Windows, najlepiej wirtualnego
(`{0.0.0.00000000}.{…}`, w Menedżerze urządzeń: „Wejścia i wyjścia audio” → Ścieżka wystąpienia urządzenia, bez `SWD\MMDEVAPI\`).
Odtwarzacz, sygnały zapisu i odsłuch mikrofonu grają wtedy tylko na nim, a „Cały system” nagrywa tylko jego dźwięk.
Rozmowa zostaje wtedy w ścieżce gry i aplikacja to zgłasza: nagranie systemu bez jednego programu obejmuje wszystkie urządzenia, więc zmienna nic by nie dała.
Rozdzielanie sprawdzaj z „Tylko gra” i własnym programem dopisanym do `audio.voice_programs`, nie z prawdziwą rozmową.
Gdy zmienna jest ustawiona, choćby pusta lub błędna, a takiego urządzenia nie ma, w logu jest błąd i jest cisza; urządzenie domyślne
nie jest używane. Zmienna nie dotyczy mikrofonu ani nagrywania „Tylko gra” i nie zmienia ustawień Windows.
Korzystają z niej też testy `cargo test`: bez niej dwa z nich na chwilę otwierają urządzenie domyślne (grają ciszę i nagrywają 0,3 s do pamięci).
Na Linuksie „Cały system” przy ustawionej zmiennej zgłasza błąd, a odtwarzacz szuka urządzenia ALSA o tym identyfikatorze.

Argumenty aplikacji okienkowej: `--config <plik>`, `--background` (start w zasobniku, bez okna),
`--default-look` (przywraca domyślny wygląd; gdy program już działa, tylko pokazuje okno, więc użyj wtedy `Ctrl+Shift+F12` albo menu ikony)
i `--remove-autostart` (usuwa wpis startu z systemem i kończy). Dla instalatora są jeszcze
`--quit` (kończy działające kopie tego samego pliku; kod 0: nic nie działało, 10: zakończono, 1: nadal działa)
i `--remove-data` (usuwa ustawienia, listę wysyłania, logi i logowanie, nigdy klipy).

### Teksty i języki

Tekst źródłowy jest po angielsku, w kodzie: `@tr("Save")` w Slincie, `tr!("Clip saved: {title}", title = t)` w Ruście,
`trn!("{n} clip", "{n} clips", n)` dla liczby mnogiej. Oba czytają te same pliki `apps/desktop/lang/<kod>/LC_MESSAGES/medalcraft-desktop.po`,
wbudowane w exe: dla Slinta robi to `slint-build`, dla Rusta `build.rs`. Brak wpisu oznacza tekst angielski.

- **Nowy tekst:** wpisz go po angielsku w kodzie, dopisz do pliku `pl` (jest pełny i pilnuje tego test). Innych języków na razie nie uzupełniamy ([dlaczego](translations.md)).
  Tekst zapisany w stałej oznacz `text_id!`. Liczba mnoga działa tylko w Ruście. Słowo o dwóch znaczeniach dostaje kontekst: `@tr("after" => "…")`.
- **Tekst trzymany w Ruście** (nie w `@tr`) musi się odświeżyć po zmianie języka: robi to `Gui::relabel`.
- **Nowy język:** plik `.po` z nagłówkiem `Plural-Forms`, kod i nazwa w `LANGUAGES` w `crates/core/src/config.rs`, kod w komentarzu `config/default.toml`.
  Warunki liczby mnogiej pisz jako `a ? 0 : b ? 1 : 2`, bez zewnętrznych nawiasów.
- Słownik i źródła: [translations.md](translations.md). Logi, CLI, nazwy plików i raport nie są tłumaczone.
- Sprawdza to `cargo test -p medalcraft-desktop --features gui lang`.

## Logi

Aplikacja okienkowa pisze na terminal (`RUST_LOG`, domyślnie `warn,medalcraft=info`) i do pliku (`MEDALCRAFT_LOG`, domyślnie
`warn,medalcraft=debug,ffmpeg=debug`). Oba miejsca dostają przefiltrowany tekst. Gdzie są pliki i jak działa filtr: [architecture.md](architecture.md#logi-i-raport).

Log trafia do obcej osoby, więc:

- Nie loguj nazw plików, ścieżek, tytułów, albumów, gier, programów, urządzeń, kont, adresów ani tokenów. Pisz `label::clip(id)`, `label::game(nazwa)`, `label::program(plik)`.
- Nazwę w treści błędu stawiaj w cudzysłowie (`cannot open "…"`): filtr usuwa wszystko, co w nim stoi.
- Wolno: liczby, czasy, rozmiary, stany, kody błędów, kodery, formaty i nazwy własnych poleceń.
- Bez wpisu na każdą klatkę lub pakiet. Zamiast nich jest podsumowanie co 30 s (nagrywanie) i co minutę (proces).
- Nowe pole ustawień dopisz w `engine/src/disclosure.rs`: do listy albo do pól prywatnych w teście.

`cargo test -p medalcraft-runtime --test private_logs` przechodzi całą drogę klipu na plikach z charakterystyczną nazwą i szuka jej w logach i raporcie.
`MEDALCRAFT_TEST_CRASH=panic|thread|native|abort` kończy aplikację po 3 sekundach; działa tylko z osobnym plikiem ustawień.

Stos w logu to przesunięcia (`program+0x1a2b`), bo program nie zawiera nazw funkcji. Odczytasz je z pliku PDB, który `package.ps1` zostawia w `symbols/` obok paczek.
Zachowaj go dla każdej wydanej wersji: `llvm-symbolizer --relative-address --obj=<plik.pdb lub exe> 0x1a2b`.

## Paczki dla Windows

Potrzebny jest [Inno Setup](https://jrsoftware.org/isinfo.php) 7.1 lub nowszy; może być w wersji przenośnej
(`innosetup-7.1.1-x64.exe /PORTABLE=1 /CURRENTUSER /DIR=<folder>`). Najprościej: `pwsh scripts/fetch-inno.ps1 -To <folder>`, bo skrypt dokłada też
cztery tłumaczenia (grecki, indonezyjski, rumuński, wietnamski), których Inno Setup nie ma w swoim instalatorze. Pochodzą z folderu
`Files/Languages/Unofficial` repozytorium Inno Setup, z przypiętego commita i z sumą SHA-256. Bez nich skrypt instalatora się nie skompiluje.

```powershell
pwsh scripts/package.ps1 -Out dist/0.1.0-alpha.1 -Iscc <folder>/ISCC.exe
```

Skrypt buduje program, pobiera FFmpeg, zbiera licencje i tworzy instalator, ZIP oraz `SHA256SUMS.txt`. Każde wydanie ma własny folder
(np. `dist/0.1.0-alpha.1`), a gdy leży w nim AppImage tej wersji, jego suma też trafia do pliku.
Obok paczek jest `Guide.txt` dla testera (`docs/guide.md`), bo ostrzeżenie SmartScreen przychodzi przed instalacją.
Paczki powstają bez funkcji `cloud`: społeczność, konta i Google Drive nie mają jeszcze publicznego serwera. Bez niej interfejs nie pokazuje ich
wcale, także gdy włącza je stary plik ustawień (`App.online`, `ONLINE` w `gui/mod.rs`). Wartości w pliku zostają.
Ścieżki źródeł w programie zamienia na `cargo` i `medalcraft`, a gdy mimo to zostałby w nim folder użytkownika, kończy się błędem. Zwykłe `cargo build --release` tego nie robi, więc takiego pliku nie rozdawaj.
`-Test` robi instalator z osobnym identyfikatorem, nazwą i folderem, bez skrótu, więc nie dotyka prawdziwej instalacji.

Instalator pyta o język i proponuje język systemu. Lista języków i jego własne teksty są w `installer/languages.iss`; test
`the_installer_speaks_the_languages_of_the_application` pilnuje, żeby zgadzały się z językami aplikacji. Brakuje filipińskiego, bo Inno Setup nie ma dla niego
żadnego pliku: na takim systemie instalator jest po angielsku, a aplikacja po filipińsku.
Wybór trafia do `language.ini` obok programu. Aplikacja czyta go tylko wtedy, gdy nie ma pliku ustawień, więc aktualizacja nie zmienia języka, który ktoś już ma.
Bez tego pliku (wersja przenośna, Linux) bierze pierwszy język systemu, który zna, a gdy nie zna żadnego, angielski.

Przy próbach ustaw `MEDALCRAFT_CONFIG` na plik testowy: dziedziczy go także program uruchamiany przez instalator.

## Paczka dla Linuksa

```sh
scripts/package-linux.sh dist/0.1.0-alpha.1
```

Skrypt buduje program, pobiera FFmpeg, zbiera licencje i tworzy `MedalCraft-<wersja>-x86_64.AppImage` z sumą SHA-256.
Potrzebuje pakietów z rozdziału „Linux”, `python3` i `curl`; appimagetool i jego runtime pobiera sam, z przypiętą sumą. Nie używa FUSE.
Program wymaga glibc co najmniej z systemu, w którym powstał, więc buduj na Ubuntu 24.04 (glibc 2.39).

W wydaniach jest AppImage: Flatpak zamyka aplikację we własnej przestrzeni procesów i nie widać w niej `/proc` gier, więc wykrywa je tylko w KDE, przez KWin. libpipewire, fontconfig, ALSA i D-Bus paczka bierze z systemu.
Uruchomiony AppImage dopisuje się do menu (`~/.local/share/applications`), bo bez pliku `.desktop` portale nie dają skrótów
i nie znają nazwy. Cudzego wpisu o tej nazwie nie zmienia, a `--remove-data` usuwa własny.

### Flatpak

`scripts/package-flatpak.sh dist` buduje z ostatniego commita pakiet z manifestu `packaging/flatpak/io.github.aveldev.MedalCraft.yml`. Potrzebne narzędzia
i środowisko wymienia [docs/install-linux.md](install-linux.md#flatpak), a uprawnienia [docs/linux-compatibility.md](linux-compatibility.md#uprawnienia-pakietu-flatpak).
Budowanie nie ma sieci: `scripts/cargo-sources.py` spisuje crate'y z `Cargo.lock` jako źródła z sumami. FFmpeg 9.0.2, x264 i x265 powstają z kodu, bo FFmpeg ze środowiska ich nie ma.
Rust pochodzi z rozszerzenia SDK, więc bywa nowszy niż w `rust-toolchain.toml`.
`--sources-only` zatrzymuje się przed budowaniem i zostawia folder dla `flatpak-builder-lint`.

Przy nowej wersji dopisz ją w `<releases>` w `packaging/linux/io.github.aveldev.MedalCraft.metainfo.xml`; skrypt ostrzega, gdy jej brakuje.
Przed zgłoszeniem na Flathub potrzebne są jeszcze: zrzuty ekranu w metadanych (adres z tagiem, nie z gałęzią), źródło `type: git` z tagiem w manifeście i próby na prawdziwym komputerze.

Metadane sprawdzisz poleceniami `desktop-file-validate` i `appstreamcli validate --no-net` na plikach z `packaging/linux/`.

## Ikona i licencje

Ikona Windows, ikony zasobnika (`apps/desktop/ui/tray/`) i pozostałe postacie znaku powstają z logo:
`python assets/icon/make.py apps/desktop/ui/logo.svg` (potrzebny Pillow). Ikony interfejsu to Lucide (ISC), fonty Inter, Atkinson Hyperlegible Next, Nunito i JetBrains Mono mają licencję OFL 1.1; teksty licencji leżą w `assets/fonts` i trafiają do paczek. `apps/desktop/build.rs` wkłada ją do pliku exe razem z nazwą i wersją z `Cargo.toml`.

## Wydanie

### Lista zmian

Zmiany są zapisane w jednym miejscu: `apps/desktop/src/gui/releases.rs`, po angielsku, z polskim tłumaczeniem w pliku `.po`.
Stąd bierze je strona „Co nowego”, a z polskich tłumaczeń powstaje `CHANGELOG.md`, którego nie zmienia się ręcznie.

- **Nowa zmiana** trafia do pierwszego wpisu listy, z `out: None`. Gdy go nie ma, dodaj go na początku. Program go nie pokazuje, bo wydana wersja nie może mówić o tym, czego nie ma.
- Jedno zdanie dla gracza, po angielsku do 110 znaków, w tłumaczeniu do 150: bez żargonu, nazw plików i numerów. Najwyżej 15 punktów na wersję. `section` prowadzi do strony ustawień albo jest puste.
- **Podbicie wersji:** razem z `version` w `Cargo.toml` zmień w pierwszym wpisie `out: None` na `out: Some(("0.1.0-alpha.5", (2027, 1, 5)))`, czyli wersję i dzień wydania. Bez tego testy nie przejdą, a `package.ps1` nie zrobi paczki.
- **Odświeżenie `CHANGELOG.md`** po każdej zmianie listy:

```powershell
$env:MEDALCRAFT_WRITE_CHANGELOG = 1
cargo test -p medalcraft-desktop --features gui --bins changelog
Remove-Item Env:MEDALCRAFT_WRITE_CHANGELOG
```

Wersja, której zmiany ktoś przeczytał, jest w `news.txt` w folderze danych (`%LOCALAPPDATA%\MedalCraft\MedalCraft\data`), a przy innym pliku ustawień obok niego, jako `<nazwa>.news.txt`.
Nie ma jej w `config.toml`, bo starsza wersja programu odrzuca ustawienia z nieznanym kluczem i nie dałoby się do niej wrócić.

### Tag

Tag `v<wersja>` uruchamia `.github/workflows/release.yml`: sprawdzenia, testy z przypiętym FFmpeg, paczki, próbną instalację
i szkic wydania z sumami oraz kodem źródłowym FFmpeg. Publikuje go człowiek. Wersja musi zgadzać się z `Cargo.toml` i mieć sekcję w `CHANGELOG.md`.
Tag z dopiskiem, np. `v0.1.0-alpha.1-test1`, robi próbną paczkę tej samej wersji. Workflow sprawdza [actionlint](https://github.com/rhysd/actionlint).

## Nowy adapter

Zaimplementuj port za fasadą Send, zachowując natywne zasoby na ich wątku, i podłącz go
w crates/runtime/src/lib.rs. W feature flags nie dodawaj fikcyjnych capabilities;
zwracaj Unsupported dla niedostępnych opcji. GUI otrzymuje model statusu i komendy
przez kanały, bez bezpośredniego dostępu do COM/PipeWire.
