# MedalCraft

Otwarty, lokalny rejestrator klipów z gier. Bez reklam, płatności i telemetrii.
Trzyma w pamięci ostatnie minuty rozgrywki i zapisuje klip po naciśnięciu skrótu
(domyślnie F8). Klipy zostają na dysku.

Pierwsze wydanie to zamknięta alfa 0.1.0-alpha.7: [instrukcja dla testera](docs/guide.md). Paczki powstają bez funkcji `cloud`, więc nie ma w nich
społeczności, kont ani Google Drive.

| Funkcja | Windows | Linux |
| --- | --- | --- |
| Obraz | monitor lub okno gry, enkoder sprzętowy (FFmpeg) | X11: monitor lub okno gry (`x11grab`); Wayland: okno lub monitor wybrany w oknie systemu (portal, PipeWire); NVENC |
| Dźwięk | każdy program i mikrofon na osobnej ścieżce albo sama gra (Windows 10 2004 lub nowszy) | to samo z PipeWire; bez niego system i mikrofon |
| Wykrywanie gier | tak | tak, także Wine/Proton |
| Skrót globalny | tak | X11: tak; Wayland: klawisze przydziela KDE lub GNOME; gdzie indziej polecenie do własnego skrótu |
| Google Drive | tak (`--features cloud`) | tak (`--features cloud`), wymaga Secret Service |

Rozwój i testy odbywają się na Windows. Linux sprawdzono w kontenerach: Ubuntu 24.04 z X11
oraz GNOME 46 i Fedora 45 z KDE Plasma 6.8 oraz GNOME 51 (Wayland), z NVENC na karcie NVIDIA i programem udającym grę.
Pakiet Flatpak i nowe funkcje dla KDE Plasma czekają na próby; stan opisuje [docs/linux-compatibility.md](docs/linux-compatibility.md).
Prawdziwej gry ani VAAPI nikt tam jeszcze nie sprawdził. Wysyłanie do Google Drive jest testowane na atrapie serwera, bez
prawdziwego konta.

## Aplikacja

- Biblioteka: gry, daty, albumy, ulubione, wyszukiwarka, kosz i import wideo.
- Odtwarzacz z dźwiękiem, pełnym ekranem i przewijaniem po klatce.
- Edytor: przycinanie, kadr 9:16, 1:1 i 4:5, teksty, filtry i głośność. Oryginał zostaje bez zmian.
- Gra, rozmowa z Discorda, muzyka, każda przeglądarka i mikrofon na osobnych ścieżkach (Windows 11 i aktualny Windows 10). W edytorze ściszysz lub wyciszysz każdą z nich, także tylko we fragmencie.
- „Kopiuj plik” wkłada gotowy klip do schowka, więc na czacie wystarczy Ctrl+V. Może zmieścić go w 10, 20, 25, 50 MB albo w rozmiarze, który wpiszesz.
- Zamknięte okno chowa się do zasobnika, a nagrywanie i skrót działają dalej. Program może też startować z systemem (Ustawienia → Aplikacja).
- Długie nagranie (Shift+F8) zapisuje cały mecz obok klipów. Potem można z niego wyciąć klipy w edytorze.
- Nakładka w grze z potwierdzeniem zapisu, bez wstrzykiwania kodu do gry (Windows, X11 i KDE Plasma).
- Wykrywanie gier: nazwy ze sklepów na dysku (Steam, Epic, GOG, Xbox i inne), a poza nimi po zachowaniu programu. Gdy brak pewności, MedalCraft raz pyta „Czy to gra?” i do odpowiedzi nie nagrywa.
- Lista gier: dodawanie z uruchomionych programów i „To nie jest gra” w menu nagrywania.
- Opcjonalna redukcja szumów mikrofonu z testem przed i po.
- Opcjonalny limit miejsca. Automatyczne sprzątanie jest domyślnie wyłączone, a przed włączeniem pokazuje, co zniknie.
- Zrzut ekranu (Ctrl+F8) zapisuje PNG w pełnej rozdzielczości, także bez włączonego nagrywania.
- Dźwięk potwierdza zapis klipu w grze, a inny oznacza błąd. Przy schowanym oknie przychodzi też powiadomienie.
- Raport o problemie (Ustawienia → Zgłoś problem): plik ZIP z dziennikami pracy i opisem sprzętu, bez nazw i ścieżek. Najpierw widzisz całą jego treść, a program sam nic nie wysyła.
- W budowie z `cloud`: strona główna i profil to podgląd z przykładowymi danymi. Wyłącza go Ustawienia → Aplikacja.
- W budowie z `cloud`: opcjonalne konto społeczności, ze znajomymi i statusem „w grze”, jest w budowie i działa na razie tylko z [lokalnym serwerem](docs/server-local.md).

## Instalacja w Linuksie

Jeden plik AppImage z FFmpeg w środku. Wymagania i pierwsze uruchomienie: [docs/install-linux.md](docs/install-linux.md).

## Instalacja w Windows

Instalator i wersja przenośna mają FFmpeg w środku. Jak je sprawdzić, co znaczy ostrzeżenie SmartScreen
i co zostaje po odinstalowaniu: [docs/install-windows.md](docs/install-windows.md).

## Szybki start

Potrzebny jest Rust (rustup) oraz FFmpeg 8.1 lub nowszy. MedalCraft szuka go kolejno:
w ustawieniach, w `MEDALCRAFT_FFMPEG`, w folderze programu i w PATH.
Wersję z paczki pobiera `pwsh scripts/fetch-ffmpeg.ps1 -To <folder>`, a dla Linuksa `scripts/fetch-ffmpeg.sh <folder>`.

```sh
cargo run --release -p medalcraft-desktop --features gui,cloud --locked   # aplikacja
cargo run --release -p medalcraft-cli --features cloud --locked           # wersja konsolowa
cargo run -p medalcraft-cli --locked -- probe                             # diagnostyka
```

`medalcraft-cli help` opisuje polecenia i opcje. Ustawienia: ekran w GUI albo plik
TOML (`medalcraft-cli config path`), wzór w [config/default.toml](config/default.toml).
Konfiguracja Google Drive: [docs/development.md](docs/development.md#google-drive).

## 1. Stack i narzędzia

Rust + Cargo Workspace (edition 2024, resolver 3), przypięty toolchain oraz
Cargo.lock. Rust zapewnia kontrolę czasu życia zasobów i brak garbage collectora;
FFI umożliwia użycie PipeWire, WASAPI i API sterowników. Sam język nie gwarantuje
zero-copy ani niskiego narzutu: kluczowe są import powierzchni GPU, synchronizacja
oraz brak alokacji i blokowania w callbackach czasu rzeczywistego.

GUI: **Slint**, wybrany przez użytkownika. Bez WebView; backend winit
(X11/Wayland/Windows) z rendererem software. Docelowy renderer należy dobrać
pomiarami CPU/GPU przy zminimalizowanym oknie. UI działa w głównym wątku; Tokio
obsługuje operacje sterujące i I/O, a natywne pętle capture mają własne wątki.

| Warstwa | Biblioteki / interfejsy |
| --- | --- |
| Linux video | X11: FFmpeg `x11grab`; Wayland: ScreenCast portal (ashpd) → PipeWire (pipewire-rs) → FFmpeg |
| Windows video | FFmpeg `ddagrab` (Desktop Duplication) i `gfxcapture` (Windows Graphics Capture) |
| Audio | WASAPI loopback, także per-process; na Linuksie FFmpeg `pulse` i PipeWire |
| Kodowanie/mux | proces `ffmpeg`; NVENC, AMF, QSV, VAAPI, Media Foundation po próbnym kodowaniu |
| Cloud | reqwest + rustls, OAuth PKCE, keyring, SQLite/rusqlite |
| Orkiestracja | Tokio, bounded channels, CancellationToken, tracing |

Licencja projektu: GPL-3.0-or-later. Pełny tekst: [LICENSE](LICENSE).
Paczka zawiera niezmieniony FFmpeg 9.0.2 (GPL v3) jako osobny program:
[assets/licenses/ffmpeg.txt](assets/licenses/ffmpeg.txt). Sterowniki i SDK producentów GPU nie są częścią repozytorium.
Redukcja szumów używa nnnoiseless (RNNoise, BSD-3-Clause): [assets/licenses/nnnoiseless.txt](assets/licenses/nnnoiseless.txt).
Klipy na głos używają VOSK i jego modelu (Apache-2.0). Nie ma ich w paczce, program pobiera je po włączeniu tej funkcji: [assets/licenses/vosk.txt](assets/licenses/vosk.txt).

## 2. Struktura repozytorium

Pełne drzewo plików: [docs/repository-tree.txt](docs/repository-tree.txt).

```text
apps/
  cli/                 rejestrator konsolowy i diagnostyka
  desktop/             GUI Slint: biblioteka, odtwarzacz, edytor, ustawienia
crates/
  core/                DTO, błędy, kontrakty video/audio/detection/cloud
  platform/            Linux i Windows; izolacja natywnych zasobów
  capture/             video, audio, encoder, replay, mux
  cloud/               Google Drive, credential port, kolejka i migracja SQL
  voice/               rozpoznawanie mowy VOSK: pobieranie i nasłuch
  engine/              stany, komendy, konfiguracja, worker uploadów
  runtime/             composition root wspólny dla CLI i GUI, treść raportu
  logs/                logi w plikach, filtr prywatności, ślad po awarii, ZIP
design/                klikalny prototyp interfejsu (HTML)
config/default.toml    przykład konfiguracji
installer/             instalator Windows (Inno Setup)
packaging/linux/       plik .desktop i metadane AppStream
packaging/flatpak/     manifest Flatpak
scripts/               sprawdzenia, FFmpeg i paczki
.github/workflows/     budowanie i testy Linux / Windows
```

Zależności: aplikacje → runtime → engine/core i adaptery; adaptery → core; core nie zależy
od GUI, systemu ani transportu HTTP. Engine otrzymuje trait objects przez DI.

## 3. Kluczowe interfejsy

- [VideoCapturer, ReplayBuffer, HardwareEncoder](crates/core/src/video.rs):
  `start`, `stop`, `replay_buffer`, `hardware_encoder`, `save_last`, `capabilities`.
- [AudioCapturer](crates/core/src/audio.rs): `list_streams`,
  `separate_tracks`, `capture_app_audio`, `stop`, `capabilities`.
- [GameDetector i GameEventHandler](crates/core/src/detection.rs):
  `watch`, `snapshot`, `get_process_info`, `on_game_start`, `on_game_exit`.
- [CloudUploader i UploadQueue](crates/core/src/cloud.rs): `authenticate`,
  `restore`, `begin_upload`, `upload_chunk`, `query_status`, `revoke`;
  `enqueue`, atomowe `claim_next`, `renew_lease`, `checkpoint`, `cancel`.

Metody async są object-safe dzięki async-trait. To kontrakty sterowania;
nie należy wywoływać ich z hard-real-time callbacka. [Architektura](docs/architecture.md)
opisuje kolejki, zegar A/V, ograniczenia platform i kontrakty błędów.

## 4. Budowanie i zależności

```sh
rustup show
cargo build --workspace --locked
cargo test --workspace --features medalcraft-cli/cloud --locked
```

Flagi: `gui` (Slint, aplikacja desktopowa), `cloud` (Google Drive, kolejka SQLite),
`windows-native` i `linux-native` (domyślne; każda działa tylko na swoim systemie).
`ffmpeg` dołącza tylko biblioteki libav dla przyszłego adaptera.

Testy potoku nagrywania używają syntetycznego obrazu i zainstalowanego FFmpeg.
[GitHub Actions](.github/workflows/ci.yml) uruchamia fmt, clippy, testy oraz build
release na obu systemach, w Windows także nagrywanie z FFmpeg. Paczki po tagu `v*` tworzy
[release.yml](.github/workflows/release.yml). CI nie testuje nagrywania na fizycznym GPU ani sesji desktop.

## 5. Środowisko deweloperskie

Zobacz [dokładne pakiety Linux i SDK Windows](docs/development.md).
Uruchom `bash scripts/check.sh` lub `pwsh scripts/check.ps1`.
Zmienne środowiskowe: [.env.example](.env.example).

## Dalsze moduły

1. Wayland: obraz bez kopii przez CPU (DMA-BUF do NVENC / VAAPI).
2. Testy sprzętowe na GPU różnych producentów, prawdziwe gry na Linuksie.
3. Wysyłanie równoległe i anulowanie wysyłki z GUI.

Dokumenty: [CONTRIBUTING](CONTRIBUTING.md), [SECURITY](SECURITY.md),
[architektura](docs/architecture.md), [źródła](docs/references.md).
