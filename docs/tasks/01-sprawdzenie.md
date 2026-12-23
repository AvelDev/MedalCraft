# Etap 1: sprawdzenie na żywo

Nowe GUI było testowane na obrazie testowym i testowej bibliotece. Ten etap zamyka to, czego tak nie widać.
Znalezione błędy naprawiaj w ramach taska.

## 1.1 Nagranie prawdziwej gry

**Stan:** z nowym GUI nagrywany był tylko `test-pattern`.

**Zakres**
- Trzy przypadki: pełny ekran, okno bez ramki, zwykłe okno.
- Źródła „Pełny ekran” i „Okno gry”, wyzwalacz „Gdy działa gra”.
- Zapis skrótem, gdy gra ma fokus. Alt+Tab i zmiana rozdzielczości w trakcie nagrywania.
- Fałszywe wykrycia: w testach aplikacja uznała BongoCat za grę. Ustal, czy tak ma być.

**Pliki:** `crates/capture/src/video.rs`, `crates/platform/src/{detection,catalog}.rs`

**Gotowe, gdy**
- [ ] Klip z każdego przypadku ma płynny obraz i zawiera chwilę sprzed naciśnięcia skrótu.
- [ ] Nagrywanie samo startuje z grą i kończy się po jej zamknięciu.
- [ ] Zapisany jest spadek FPS w grze i zużycie CPU/GPU z nagrywaniem i bez.

**Wyniki (22.12.2026).** Zamiast gry użyty był program testowy D3D11 (animacja z zakodowanym czasem
i dźwiękiem), więc kryteria zostają otwarte. Na nim wszystkie trzy są spełnione. Sprzęt: RTX 4070, Ryzen 5 7600,
1920×1080 przy 119 Hz, H.264 NVENC, 60 kl./s.

| Przypadek | Źródło | Kl./s w klipie | Najdłuższa przerwa | Klip zaczyna się przed skrótem |
| --- | --- | --- | --- | --- |
| Pełny ekran | ekran / okno gry | 59,4 / 60,1 | 33 / 17 ms | 15,3 s |
| Bez ramki | ekran / okno gry | 59,5 / 60,1 | 33 / 17 ms | 15,3 s |
| Zwykłe okno | ekran / okno gry | 59,9 / 58,9 | 50 / 33 ms | 15,3 s |

- Start 1,8 s po uruchomieniu programu, koniec do 1 s po zamknięciu.
- FPS programu, w tle nic nie nagrywa (średnie z dwóch par po 14 s):

  | Źródło | FPS bez / z nagrywaniem | GPU | NVENC | Rejestrator |
  | --- | --- | --- | --- | --- |
  | Okno gry | 72,7 / 72,4 (−0,4%) | 84 / 86% | 0 / 6% | 0,4% CPU, 174 MB RAM |
  | Ekran (jedna para) | 72,6 / 72,7 | 81 / 84% | 3 / 13% | 0,4% CPU, 185 MB RAM |

  Pierwsza para dla ekranu odrzucona: inny program obciążał wtedy GPU i NVENC.
- Poprawione: zamknięcie okna gry zgłaszało błąd nagrywania; wyjście z pełnego ekranu (Alt+Tab) kasowało bufor;
  okno gry otwarte później niż proces powodowało nagrywanie całego ekranu do końca sesji.
- BongoCat nie jest grą: programy ze sklepów, które nie są grami, są na liście `STORE_TOOLS` w `catalog.rs`.
  Kto chce je nagrywać, dopisuje je do `extra_games`.
- Po zmianie rozmiaru okna w trakcie obraz jest przy lewej krawędzi, a reszta kadru jest czarna (tak działa `gfxcapture`).

**Do sprawdzenia przez człowieka:** prawdziwa gra w trzech trybach, w tym zmiana rozdzielczości w jej ustawieniach
podczas nagrywania (test wymagałby zmiany ustawień ekranu), oraz FPS w grze bez innych programów w tle.

## 1.2 Dźwięk w klipie, odtwarzaczu i edytorze

**Stan:** ścieżki trafiają do pliku, ale nikt nie ocenił dźwięku ze słuchu.

**Zakres**
- Gra i mikrofon na osobnych ścieżkach, zgodność z obrazem na początku i końcu klipu 2 min.
- Odtwarzacz: pauza, przewijanie, głośność, zmiana urządzenia wyjściowego w trakcie.
- Edytor: suwaki głośności i wyciszenie słychać w podglądzie i w gotowym pliku.

**Pliki:** `apps/desktop/src/gui/player.rs`, `crates/capture/src/{audio,edit}.rs`

**Gotowe, gdy**
- [x] Nie słychać trzasków, a przesunięcie dźwięku nie jest zauważalne.
- [x] Brak urządzenia audio nie blokuje odtwarzania obrazu.

**Wyniki (22.12.2026).** Dźwięk oceniony pomiarami, nie ze słuchu; mikrofon zastąpiony tonem syntetycznym.

- Klip 2 min z programu testowego (dźwięk z procesu, 7223 klatki): dźwięk względem obrazu +1 ms na początku
  i −4 ms na końcu, skrajnie −38…+12 ms; bez przerw i skoków fazy.
- Dwa tory (440 Hz i 880 Hz): bez przerw, skoków i przesłuchów między torami.
- Odtwarzacz na tym samym klipie: przesunięcie ±10 ms na początku i końcu, najdłuższa przerwa między obrazami 23 ms.
- Suwaki i wyciszenie zmierzone w podglądzie i w gotowym pliku (testy `sound_follows_a_new_device_and_the_track_gains`,
  `renders_an_edited_clip`). Brak urządzenia: `missing_audio_device_does_not_stop_the_picture`.
- Poprawione: po zmianie urządzenia w trakcie odtwarzania dźwięk nie wracał; nagrywanie po odłączeniu albo zmianie
  urządzenia domyślnego miało ciszę do końca sesji; dźwięk mógł stale spóźniać się o 100 ms (teraz najwyżej 40 ms).
- Dźwięk mono (np. z importu) jest w podglądzie o 3 dB cichszy niż w gotowym pliku.

**Wyniki (23.12.2026).** Odtwarzacz i edytor w aplikacji na niewidocznym pulpicie. Dźwięk szedł na wirtualny głośnik
([zmienna do testów](../development.md#interfejs)) i stamtąd był nagrywany; w klipie był ton, z którego widać miejsce w pliku.

- Pauza ucisza dźwięk w ok. 50 ms, a wznowienie zaczyna w tym samym miejscu. Przewinięcie na 12 i 20 s trafia w te miejsca.
  Głośność 80% i 50% daje wzmocnienie 0,64 i 0,25. Wyciszenie to cisza. Wewnątrz odtwarzanych fragmentów nie było przerw.
- Dźwięk był 28–40 ms za obrazem. Pomiar porównuje go ze zrzutami okna, więc zawiera też ich opóźnienie.
- Edytor: suwak gry 40% i mikrofonu 150% dały w podglądzie 0,40 i 1,50, a wyciszenie ciszę. W gotowym klipie gra ma 0,40,
  a wyciszony mikrofon 0.
- Bez urządzenia obraz idzie dalej, nic nie gra, a w dzienniku jest przyczyna.

**Do sprawdzenia przez człowieka:** własny mikrofon razem z grą oraz przełączenie słuchawek i głośników podczas
nagrywania i odtwarzania (w testach urządzenie jest zastępcze).

## 1.3 Import wideo przez okno systemowe

**Stan:** import w engine ma testy, wybór pliku w oknie systemowym nie był klikany.

**Zakres:** MP4, MKV, WebM i MOV; anulowanie wyboru; uszkodzony plik; plik o już zajętej nazwie; bardzo duży plik.

**Pliki:** `apps/desktop/src/gui/mod.rs`, `crates/capture/src/library.rs`

**Gotowe, gdy**
- [x] Każdy format da się odtworzyć i edytować albo aplikacja jasno mówi, dlaczego nie.
- [x] Plik źródłowy zostaje bez zmian.

**Wyniki (22.12.2026).** Okno systemowe obsłużone w działającej aplikacji, test: `imports_formats_and_leaves_the_sources_alone`.

- MP4 (H.264), MKV (HEVC 10 bit), WebM (VP9, także bez zapisanej długości) i MOV z obrotem 90° odtwarzają się i otwierają w edytorze.
- Anulowanie nic nie zmienia. Zajęta nazwa dostaje „(2)”. Ucięty i losowy plik: „Plik jest uszkodzony albo nie zawiera obrazu”.
- Plik 5,2 GB: 1,3 s, okno reaguje przez cały czas. Suma kontrolna i data źródeł bez zmian.
- Poprawione: obrócone nagrania z telefonu i WebM bez długości nie dawały się odtworzyć; równoległe importy o tej samej
  nazwie mogły się nadpisać; kopia pliku tylko do odczytu nie dawała się usunąć; komunikaty były po angielsku.

## 1.4 Google Drive na prawdziwym koncie

**Stan:** wysyłanie testowane na atrapie serwera.

**Potrzebne:** projekt Google Cloud, client ID i konto testowe użytkownika. Danych logowania nie zapisuj w repo.

**Zakres**
- Logowanie, „Prześlij i kopiuj link”, anulowanie, utrata sieci w połowie, restart aplikacji w trakcie.
- Link otwarty w przeglądarce bez zalogowania.
- Odczyt nagłówka `Retry-After`, którego kod jeszcze nie obsługuje.

**Pliki:** `crates/cloud/src/google_drive.rs`, `crates/engine/src/uploads.rs`

**Gotowe, gdy**
- [ ] Wysyłanie wznawia się po restarcie bez duplikatu na Drive.
- [ ] Plik staje się dostępny z linkiem tylko po wyraźnym poleceniu.

**Wyniki (22.12.2026).** Bez konta Google, na atrapie serwera Drive z możliwością zerwania sieci (`crates/engine/tests/drive.rs`).
Kryteria zostają otwarte do sprawdzenia na prawdziwym koncie; na atrapie oba są spełnione.

- Restart w połowie: ta sama sesja, każdy fragment wysłany raz, jeden plik.
- Zgubiona odpowiedź na ostatni fragment: aplikacja znajduje gotowy plik po prywatnej właściwości `medalcraftJob` i nie wysyła go drugi raz.
- Zerwana sieć: ponowienie i dokończenie tej samej sesji. Brak sieci nie kończy już wysyłania błędem po 8 próbach.
- `Retry-After` (sekundy i data) wydłuża przerwę; w tym czasie serwer nie dostaje kolejnych zapytań.
- Anulowanie przeżywa restart i nie zostawia pliku.
- Uprawnienie „każdy z linkiem” powstaje dopiero po poleceniu udostępnienia. Po restarcie wysyłanie się kończy,
  ale link trzeba skopiować ponownie.

**Do sprawdzenia przez człowieka:** client ID i konto testowe. Zalogować się, przesłać klip, wyłączyć sieć w połowie, zamknąć
i uruchomić aplikację, policzyć pliki na Drive, otworzyć link w oknie prywatnym.

## 1.5 Samoistna zmiana rozmiaru okna

**Stan:** w dwóch próbach okno urosło do rozmiaru ekranu. Osiem kolejnych przejść i cztery starty tego nie powtórzyły.

**Zakres:** dodaj log zmian rozmiaru na poziomie debug, sprawdź podwójne kliknięcie w odtwarzaczu, `F`, Esc,
skalowanie 125% i drugi monitor.

**Pliki:** `apps/desktop/ui/{app,player}.slint`, `apps/desktop/src/gui/mod.rs`

**Gotowe, gdy**
- [x] Znana jest przyczyna i jest poprawka albo 50 automatycznych przejść nie daje błędu.

**Wyniki (22.12.2026).**

- Przyczyna: Slint po każdym zdarzeniu rozmiaru wpisuje do okna jego dotychczasowy stan. Zdarzenie, które trafiło między `F`
  lub Esc a zastosowanie zmiany, na stałe zrywało wiązanie `full-screen`: okno zostawało w złym rozmiarze, a `F` przestawało działać.
  Wywołane celowo zmianą rozmiaru tuż po `F`: błąd w pierwszej próbie.
- Poprawka: stanem steruje Rust (`keep_full_screen`) i wyrównuje go po każdej zmianie. Po niej 0 błędów w 25 takich próbach.
- 120 przejść na ekranie 3440×1440 i 100 na drugim, 1920×1080, oba przy 125%: `F`, Esc, dwuklik i przycisk, co drugie
  w odstępie 0–300 ms. Bez błędu, okno wraca na swoje miejsce.
- Przy mocno zajętym procesorze przejście trwa do 2 s, ale kończy się dobrze.
- Log: `RUST_LOG=medalcraft_desktop=debug`, wpisy „window changed”.
- Miganie drugiego ekranu zgłoszone podczas testów: przyczyny nie ustalono. Aplikacja nie zmienia trybu ekranu, a okna testowe były
  na niewidocznym pulpicie. Sterownik NVIDIA zgłosił tego dnia 4 błędy (zdarzenie 153), z tego 3 przed początkiem testów.
  Aplikacja sprawdzała jednak kodery na karcie przy każdym starcie, a testy uruchamiały ją często. Teraz robi to dopiero po
  otwarciu ustawień albo przy nagrywaniu.
- Przy okazji: zamknięcie aplikacji podczas startu odtwarzania zostawiało zawieszony proces FFmpeg. Aplikacja na niego teraz czeka.

## 1.6 Klawiatura i czytnik ekranu

**Stan:** kontrolki mają etykiety, ale przejście całej ścieżki klawiaturą nie było sprawdzone.

**Zakres:** kolejność Tab, widoczny fokus, Esc w dialogach i menu, strzałki w siatce klipów, Narrator w bibliotece i ustawieniach.

**Pliki:** `apps/desktop/ui/widgets.slint` i widoki

**Gotowe, gdy**
- [x] „Znajdź, przytnij, kopiuj” da się zrobić bez myszy.
- [x] Fokus nie ucieka pod otwarty dialog.

**Wyniki (22.12.2026).**

- Od startu aplikacji samymi klawiszami, w oknie 960×620: Biblioteka, wyszukanie, menu karty → Edytuj, przycięcie przez `I` i `O`,
  „Kopiuj plik”. Gotowy plik ma ustawioną długość. Sam zapis do schowka zastąpiono wpisem w logu, żeby nie nadpisać schowka użytkownika.
- Czytnik ekranu nie widział wcześniej niczego: Slint był zbudowany bez funkcji `accessibility`. Teraz drzewo UI Automation
  zawiera nazwy, role, stany, wartości, fokus i otwarte menu w bibliotece i ustawieniach.
- Naprawione: strzałki, Home, End, PageUp i PageDown w siatce i na liście; spacja zaznacza; menu na strzałki; uchwyty przycinania
  na strzałki; okna dialogowe trzymają Tab i oddają fokus; powrót z klipu na jego kartę; po usunięciu klipu fokus dostaje sąsiad.
- Do sprawdzenia przez człowieka: Narrator na słuch (kolejność i brzmienie) oraz Shift+Tab i skróty z Ctrl, bo test nie symuluje klawiszy modyfikujących.

## 1.7 Duża biblioteka

**Stan:** testowane na 14 klipach.

**Zakres:** 1000 klipów z miniaturami. Zmierz czas startu, przewijanie, pamięć i czas odświeżenia listy.

**Pliki:** `apps/desktop/src/gui/shelf.rs`, `apps/desktop/ui/library.slint`, `crates/capture/src/library.rs`

**Gotowe, gdy**
- [x] Przewijanie jest płynne, a miniatury spoza ekranu nie zajmują pamięci bez potrzeby.
- [x] Zapis klipu nie zamraża okna.

**Wyniki (22.12.2026).** 1000 klipów z miniaturami 640×360, okno 1280×800, obraz testowy i koder procesora. „Zwłoka” to czas,
po którym wątek okna odpowiada na komunikat, mierzony co kilka milisekund. Po dwa przebiegi.

| | Przed | Po |
|---|---|---|
| Okno widoczne od startu | 0,4 s | 0,1–0,4 s |
| Pierwszy odczyt listy | 201 ms | 68–97 ms |
| Odświeżenie listy po zmianie | 146–161 ms | 5–8 ms |
| Zwłoka przy szybkim przewijaniu, 95% / najdłuższa | 8–19 / 20–54 ms | 6 / 15–22 ms |
| Pamięć na miniatury po przewinięciu | +68 MB | +38 MB |
| Najdłuższa zwłoka podczas zapisu klipu | 8–13 ms | 6–9 ms |

- Miniatury dekoduje osobny wątek, od najnowszego żądania. W pamięci zostaje 48 ostatnich (było 96).
- Odświeżenie czyta z dysku tylko zmienione opisy klipów. Test: `a_repeated_listing_notices_every_change`.
- Czas odświeżenia: `RUST_LOG=medalcraft_engine=debug`, wpis „library refreshed”.
- Pomiar na oknie poza ekranem i syntetycznych klipach. Płynność na oko na prawdziwym monitorze może potwierdzić człowiek.
