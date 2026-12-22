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
- FPS programu przy GPU zajętym w 90%: 72,5 bez nagrywania i 72,4 z nagrywaniem. Rejestrator: 0,2–1,1% CPU,
  170–190 MB RAM, 0–3 p.p. GPU, 9–16 p.p. układu NVENC. W tle przez cały czas nagrywała druga kopia MedalCraft
  użytkownika, więc punkt odniesienia nie jest czysty.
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
- [ ] Nie słychać trzasków, a przesunięcie dźwięku nie jest zauważalne.
- [ ] Brak urządzenia audio nie blokuje odtwarzania obrazu.

## 1.3 Import wideo przez okno systemowe

**Stan:** import w engine ma testy, wybór pliku w oknie systemowym nie był klikany.

**Zakres:** MP4, MKV, WebM i MOV; anulowanie wyboru; uszkodzony plik; plik o już zajętej nazwie; bardzo duży plik.

**Pliki:** `apps/desktop/src/gui/mod.rs`, `crates/capture/src/library.rs`

**Gotowe, gdy**
- [ ] Każdy format da się odtworzyć i edytować albo aplikacja jasno mówi, dlaczego nie.
- [ ] Plik źródłowy zostaje bez zmian.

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

## 1.5 Samoistna zmiana rozmiaru okna

**Stan:** w dwóch próbach okno urosło do rozmiaru ekranu. Osiem kolejnych przejść i cztery starty tego nie powtórzyły.

**Zakres:** dodaj log zmian rozmiaru na poziomie debug, sprawdź podwójne kliknięcie w odtwarzaczu, `F`, Esc,
skalowanie 125% i drugi monitor.

**Pliki:** `apps/desktop/ui/{app,player}.slint`, `apps/desktop/src/gui/mod.rs`

**Gotowe, gdy**
- [ ] Znana jest przyczyna i jest poprawka albo 50 automatycznych przejść nie daje błędu.

## 1.6 Klawiatura i czytnik ekranu

**Stan:** kontrolki mają etykiety, ale przejście całej ścieżki klawiaturą nie było sprawdzone.

**Zakres:** kolejność Tab, widoczny fokus, Esc w dialogach i menu, strzałki w siatce klipów, Narrator w bibliotece i ustawieniach.

**Pliki:** `apps/desktop/ui/widgets.slint` i widoki

**Gotowe, gdy**
- [ ] „Znajdź, przytnij, kopiuj” da się zrobić bez myszy.
- [ ] Fokus nie ucieka pod otwarty dialog.

## 1.7 Duża biblioteka

**Stan:** testowane na 14 klipach.

**Zakres:** 1000 klipów z miniaturami. Zmierz czas startu, przewijanie, pamięć i czas odświeżenia listy.

**Pliki:** `apps/desktop/src/gui/shelf.rs`, `apps/desktop/ui/library.slint`, `crates/capture/src/library.rs`

**Gotowe, gdy**
- [ ] Przewijanie jest płynne, a miniatury spoza ekranu nie zajmują pamięci bez potrzeby.
- [ ] Zapis klipu nie zamraża okna.
