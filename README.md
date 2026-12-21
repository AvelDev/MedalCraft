# MedalCraft

Otwarty, lokalny rejestrator klipów z gier dla Linux i Windows. Bez reklam,
płatności i telemetrii. Chmura jest opcjonalna, a klipy mają pozostawać lokalne
bez logowania. To **kompilowalny szkielet architektury**, nie gotowy recorder.
Żaden backend nagrywania, detekcji, enkodowania ani uploadu nie jest zaimplementowany.

## 1. Stack i narzędzia

Rust + Cargo Workspace (edition 2024, resolver 3), przypięty toolchain oraz
Cargo.lock. Rust zapewnia kontrolę czasu życia zasobów i brak garbage collectora;
FFI umożliwia użycie PipeWire, WASAPI i API sterowników. Sam język nie gwarantuje
zero-copy ani niskiego narzutu: kluczowe są import powierzchni GPU, synchronizacja
oraz brak alokacji i blokowania w callbackach czasu rzeczywistego.

GUI: **Slint**, wybrany przez użytkownika. Bez WebView; w szkielecie backend winit
(X11/Wayland/Windows) z rendererem software. Docelowy renderer należy dobrać
pomiarami CPU/GPU przy zminimalizowanym oknie. UI działa w głównym wątku; Tokio
obsługuje operacje sterujące i I/O, a natywne pętle capture mają własne wątki.

| Warstwa | Biblioteki / interfejsy |
| --- | --- |
| Linux video | ashpd / ScreenCast portal → PipeWire; x11rb dla X11 |
| Windows video | windows-rs: Windows Graphics Capture / D3D11; docelowo DXGI Desktop Duplication |
| Audio | pipewire, libpulse-binding; windows-rs WASAPI process loopback |
| Kodowanie/mux | ffmpeg-next / libavcodec, libavformat; NVENC, VAAPI, AMF, QSV po runtime probe |
| Cloud | reqwest + rustls, oauth2 PKCE, keyring, SQLite/rusqlite |
| Orkiestracja | Tokio, bounded channels, CancellationToken, tracing |

Licencja projektu: GPL-3.0-or-later. Pełny tekst: [LICENSE](LICENSE).
Dobór dystrybuowanego FFmpeg i zależności wymaga zachowania ich licencji;
sterowniki i SDK producentów GPU nie są częścią repozytorium.

## 2. Struktura repozytorium

Pełne drzewo plików: [docs/repository-tree.txt](docs/repository-tree.txt).

```text
apps/
  cli/                 composition root, uruchomienie stubów
  desktop/             Slint i przyszły model prezentacji
crates/
  core/                DTO, błędy, kontrakty video/audio/detection/cloud
  platform/            Linux i Windows; izolacja natywnych zasobów
  capture/             video, audio, encoder, replay, mux
  cloud/               Google Drive, credential port, kolejka i migracja SQL
  engine/              wstrzykiwane usługi, stany i anulowanie
config/default.toml    przykład przyszłej konfiguracji
scripts/               lokalne sprawdzenia Bash / PowerShell
.github/workflows/     budowanie i testy Linux / Windows
```

Zależności: aplikacje → engine/core i adaptery; adaptery → core; core nie zależy
od GUI, systemu ani transportu HTTP. Engine otrzymuje trait objects przez DI.

## 3. Kluczowe interfejsy

- [VideoCapturer, ReplayBuffer, HardwareEncoder](crates/core/src/video.rs):
  `start`, `stop`, `replay_buffer`, `hardware_encoder`, `save_last`, `capabilities`.
- [AudioCapturer](crates/core/src/audio.rs): `list_streams`,
  `separate_tracks`, `capture_app_audio`, `stop`, `capabilities`.
- [GameDetector i GameEventHandler](crates/core/src/detection.rs):
  `watch`, `snapshot`, `get_process_info`, `on_game_start`, `on_game_exit`.
- [CloudUploader i UploadQueue](crates/core/src/cloud.rs): `authenticate`,
  `begin_upload`, `upload_chunk`, `query_status`, `revoke`, `ProgressCallback`;
  `enqueue`, atomowe `claim_next`, `checkpoint`, `cancel`.

Metody async są object-safe dzięki async-trait. To kontrakty sterowania;
nie należy wywoływać ich z hard-real-time callbacka. [Architektura](docs/architecture.md)
opisuje kolejki, zegar A/V, ograniczenia platform i kontrakty błędów.

## 4. Budowanie i zależności

```sh
rustup show
cargo build --workspace --locked
cargo test --workspace --locked
cargo run -p medalcraft-cli --locked
cargo run -p medalcraft-desktop --features gui --locked
```

CLI wypisuje stan `Idle` i informację o szkielecie, następnie kończy działanie.
GUI pokazuje jedynie okno statusu. Domyślne buildy nie włączają Slint ani bibliotek
natywnych. `--features` dołącza zależności, **nie implementuje backendu**.

```sh
# Linux: po instalacji pakietów dev
cargo check -p medalcraft-cli --features linux-native,ffmpeg,cloud --locked
# Windows: MSVC + Windows SDK; wariant bez FFmpeg
cargo check -p medalcraft-cli --features windows-native,cloud --locked
```

Pełne manifesty: [Cargo.toml](Cargo.toml) i manifesty każdego crate'a.
[GitHub Actions](.github/workflows/ci.yml) uruchamia fmt, clippy, testy oraz build
release na obu systemach. Dodatkowo kompiluje zależności integracyjne i GUI;
nie testuje nagrywania bez fizycznego GPU, sesji desktop i zgód użytkownika.

## 5. Środowisko deweloperskie

Zobacz [dokładne pakiety Linux i SDK Windows](docs/development.md).
Uruchom `bash scripts/check.sh` lub `pwsh scripts/check.ps1`.
Przykładowe ustawienia: [config/default.toml](config/default.toml),
publiczny identyfikator klienta OAuth: [.env.example](.env.example).
Wczytywanie TOML i zmiennych środowiskowych pozostaje do implementacji.

## Stan i dalsze moduły

1. Runtime capability probes i wybór dozwolonego źródła obrazu.
2. Adaptery video + per-app audio, wspólny zegar i drift correction.
3. Import GPU → sprzętowy encoder → GOP ring → atomowy zapis klipu.
4. Detekcja gier, mapowanie Wine/Proton i lifecycle procesu.
5. OAuth i trwała kolejka uploadów, a następnie model prezentacji Slint.

Dokumenty: [CONTRIBUTING](CONTRIBUTING.md), [SECURITY](SECURITY.md),
[architektura](docs/architecture.md), [źródła](docs/references.md).
