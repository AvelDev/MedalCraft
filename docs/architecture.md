# Architektura i kontrakty wykonania

## Przepływ danych

```mermaid
flowchart LR
    D[GameDetector] --> E[Engine]
    UI[Slint] --> E
    E --> V[VideoCapturer]
    E --> A[AudioCapturer]
    V --> H[GPU surface → hardware encoder]
    A --> W[Audio worker / resample / encode]
    H --> R[Encoded GOP replay ring]
    W --> R
    R --> M[Mux worker → local clip]
    M --> Q[Durable upload queue]
    Q --> C[CloudUploader / Google Drive]
```

To projekt przepływu; szkielet nie uruchamia workerów ani połączeń między portami.
Engine ma być jedynym właścicielem lifecycle sesji. Maszyna stanów:
Idle → AwaitingPermission → Capturing → Saving → Capturing → Stopping → Idle.
Saving oznacza snapshot w tle; przechwytywanie trwa. Błędy przechodzą do Faulted,
anulowanie kończy zadania i zwalnia zasoby w ich właściwych wątkach.

## Własność i wydajność

Obiekty COM, konteksty PipeWire, powierzchnie DMA-BUF/D3D11 i fence'y są prywatne
w adapterze. Publiczny port video łączy capture i encoder: powierzchnie nie muszą
przechodzić przez API generycznego bufora CPU. Import GPU jest celem, nie obietnicą:
format, sterownik lub koder mogą wymagać konwersji/kopii. Nie wymuszamy Send na
natywnych uchwytach; Send dotyczy fasady z kanałem poleceń.

Kanały muszą mieć skończoną pojemność. Callbacki używają prealokowanych slotów i
try_send, bez blokowania, logowania, operacji dyskowych lub HTTP. Zapełnienie
kolejki video: odrzucenie przed encoderem albo reset do kolejnego keyframe;
nie wolno usuwać losowych pakietów referencyjnych po kodowaniu. Audio zgłasza
nieciągłość; worker uzupełnia ją zgodnie z zegarem. Worker sterujący zbiera liczniki
utraconych ramek, opóźnienia, długości kolejek i szacunkowy koszt kopii.

Replay przechowuje skompresowane GOP-y oraz powiązane pakiety audio w granicach
czasu i bajtów. Zapis zaczyna się od klatki kluczowej, zachowuje extradata kodeków
oraz poprawne PTS/DTS, rebazuje znaczniki do nowego kontenera i wyrównuje audio.
Snapshot przypina segmenty; limit obejmuje też przypięte dane. Gdy nie ma budżetu,
zapis należy odrzucić lub ograniczyć liczbę równoległych snapshotów. Muxer pisze
plik tymczasowy obok docelowego i wykonuje atomic rename po poprawnym zamknięciu.

Wszystkie ścieżki używają jednej monotonicznej osi czasu sesji. Kalibracja zegarów
urządzeń, drift correction i resampling są obowiązkiem workerów, nie GUI.

## Systemy i wykrywanie

| Obszar | Linux | Windows |
| --- | --- | --- |
| Video | Wayland: ScreenCast portal + PipeWire; X11: jawny adapter | WGC/D3D11; DXGI jako późniejszy fallback |
| Aktywne okno | X11 dostępne; Wayland zależne od compositora/uprawnień | Win32 foreground/window events |
| Audio aplikacji | identyfikacja węzłów PipeWire; PulseAudio jako ograniczony fallback | process loopback i drzewo PID, build >=20348 |
| GPU | NVENC / VAAPI / QSV wg drivera | NVENC / AMF / QSV wg drivera |

Wayland nie daje uniwersalnego, cichego wyboru dowolnego okna ani globalnej
obserwacji fokusu. Portal może wymagać wyboru użytkownika; restore token jest
traktowany jako wrażliwy i aktualizowany zgodnie z wersją portalu. Obsługujemy
runtime negocjację wersji i identyfikatory strumieni: serial, gdy dostępny,
w przeciwnym razie node ID w zakresie aktywnej sesji. Monitor procesów działa
niezależnie od ograniczonej obserwacji okien; użytkownik może wskazać grę ręcznie.

Detektor scala drzewo procesów, metadane wykonywalnego pliku, informacje Steam,
Wine prefix i Proton. Launcher nie jest automatycznie grą. Tożsamość to PID + czas
startu, bo PID może zostać użyty ponownie. DirectX pod Proton może oznaczać DXVK
lub VKD3D/Vulkan na hoście. GraphicsApi jest wskazówką z poziomem Unknown,
a nie dowodem działania gry. Iniekcja DLL, hooki i interakcja z anti-cheat nie
wchodzą w zakres pierwszej wersji. Skanowanie ma działać z normalnymi uprawnieniami.

PipeWire node może nie mieć wiarygodnego PID. W takim przypadku nie zgadujemy
źródła audio i nie przełączamy się po cichu na nagranie całego systemu.
PulseAudio może wymagać routingu do osobnego sinka; nie daje zawsze równoważnej
izolacji per-process. Kanały game, microphone i opcjonalny mix mają osobne TrackId.
Na starszych Windows jawnie zwracamy Unsupported dla process loopback;
nie obiecujemy wsparcia wszystkich wydań Windows 10.

EncoderCapabilities trzeba ustalać po otwarciu urządzenia: samo istnienie nazwy
NVENC/VAAPI/AMF/QSV w FFmpeg nie dowodzi dostępności sterownika. Probe obejmuje
kodek, format, rozdzielczość, import GPU i obsługę wielu sesji. Software fallback
wymaga jawnego wyboru konfiguracji. Obsługa AMF na Linuksie wymaga osobnej walidacji;
nie zakładamy jej dostępności. AV1 też podlega sprawdzeniu generacji GPU.

## Chmura i trwałość

CloudUploader jest portem dostawcy; kolejka i harmonogram są niezależne od Google.
OAuth: aplikacja typu Desktop, systemowa przeglądarka, losowy state, PKCE S256,
jednorazowy listener 127.0.0.1 z losowym portem, timeout i anulowanie. Nie umieszczamy
client secret w aplikacji; tokeny i URL sesji uploadu trafiają do keyring.
Secret Service może być niedostępny/zablokowany — zwracamy błąd, bez zapisu tokenu
jawnym tekstem. CredentialRef/UploadSession.id to wyłącznie referencje.

Minimalny zakres to drive.file. Upload resumable: chunk 8 MiB, wielokrotność 256 KiB,
wyjątek dla ostatniego chunka. Po HTTP 308 potwierdzony offset pochodzi z Range,
a po niejednoznacznym błędzie od query_status; nie z liczby wysłanych bajtów.
Postęp oznacza potwierdzone bajty, callback jest szybki i wywoływany poza capture.

SQLite WAL utrwala job i checkpoint. Migracje wersjonuje przyszły runner.
Claim jest transakcją z lease; po awarii lease wygasa. Retry dla 429/5xx z jitterem,
Retry-After i limitem prób; 401 odświeża token jednokrotnie, 403 wymaga klasyfikacji,
404 wygasłej sesji rozpoczyna nową sesję. Finalizacja z remote_id ogranicza duplikaty,
ale brak transakcji obejmującej API i lokalną bazę wymaga reconciliacji po awarii.
Klip jest niezmienny od enqueue; worker sprawdza rozmiar i odcisk pliku przed retry.
Anulowanie i usuwanie lokalnych danych są osobnymi działaniami. Chmura domyślnie
wyłączona, brak automatycznego publicznego udostępniania plików.

## Zakres testów

Testy szkieletu sprawdzają zgodność portów z dyn i brak fałszywych capabilities.
Docelowe testy: deterministyczny zegar i granice GOP, backpressure, drift audio,
restart kolejki/lease, OAuth state mismatch, timeout/anulowanie, resume 308,
wygaśnięcie sesji, utrata urządzenia i odmowa portalu. Testy sprzętowe muszą
obejmować X11, GNOME/KDE Wayland, Wine/Proton, Windows oraz GPU różnych producentów.
CI kompilujące stuby nie potwierdza tych funkcji.
