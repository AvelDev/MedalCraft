# Etap 3: nagrywanie

Funkcje z projektu, których engine nie ma. Wygląd jest w prototypie (`design/prototype`) i w `docs/ui-design.md`.
Najpierw engine z testami, potem interfejs.

## 3.1 Długie nagranie

**Cel:** nagrać cały mecz, a potem wyciąć z niego klipy.

**Zakres**
- Komendy `StartRecording` i `StopRecording`; zakodowane pakiety idą jednocześnie do bufora i na dysk, bez drugiego enkodera.
- Zapis odporny na awarię, np. fragmentowany MP4 albo MKV z przepakowaniem na końcu.
- Zatrzymanie przy końcu gry i przy małej ilości miejsca.
- GUI: przycisk i licznik czasu na górnym pasku, osobny skrót, oznaczenie „Nagranie” i filtr w bibliotece.
- Edytor: „Zapisz jako nowy klip” z fragmentu godzinnego pliku; miniatury osi liczone stopniowo.

**Pliki:** `crates/engine/src/lib.rs`, `crates/capture/src/{mux,video,library,edit}.rs`, `crates/core/src/{config,hotkey,library}.rs`

**Gotowe, gdy**
- [ ] Godzinne nagranie ma zgodny dźwięk, a pamięć nie rośnie.
- [ ] Zabicie procesu zostawia plik, który da się odtworzyć.
- [ ] Skrót klipu działa w trakcie nagrania.
- [ ] Zerwanie i wznowienie przechwytywania nie psuje pliku.

## 3.2 Zrzuty ekranu

**Zakres**
- Osobny skrót, PNG w pełnej rozdzielczości, folder gry.
- Źródło klatki działa bez włączonego bufora, a przy włączonym nie przerywa nagrywania.
- Biblioteka: rekord dostaje typ (wideo/obraz), zakładka „Zrzuty ekranu”, podgląd, kopiowanie obrazu do schowka.
- Akcje dla wideo (edycja, odtwarzanie) nie pojawiają się przy obrazach.

**Pliki:** `crates/core/src/library.rs`, `crates/capture/src/{video,library}.rs`, `crates/engine/src/lib.rs`, `apps/desktop/ui/library.slint`

**Gotowe, gdy**
- [ ] Zrzut z gry na pełnym ekranie nie jest czarny.
- [ ] Stare biblioteki otwierają się bez migracji ręcznej.

## 3.3 Limit dysku i sprzątanie

**Stan:** kosz rośnie bez końca, a gotowe pliki w `.medalcraft/renders` też zajmują miejsce.

**Zakres**
- Widoczne zajęte i wolne miejsce, z podziałem na klipy, kosz i pliki robocze.
- Opcjonalny limit; po przekroczeniu najstarsze klipy idą do kosza, a kosz czyści się po ustawionej liczbie dni.
- Ulubione, klipy w albumach, szkice i trwające wysyłki są nietykalne.
- Ostrzeżenie przed zapisem, gdy brakuje miejsca.
- Domyślnie automatyczne usuwanie jest wyłączone. Włączenie pokazuje, co zniknie.

**Pliki:** `crates/engine/`, `crates/capture/src/library.rs`, `crates/core/src/config.rs`, `apps/desktop/ui/settings.slint`

**Gotowe, gdy**
- [ ] Testy pokazują, że nic chronionego nie jest usuwane.
- [ ] Pełny dysk daje czytelny błąd i nie zostawia uszkodzonego klipu.

## 3.4 Redukcja szumów mikrofonu

**Zakres:** porównaj filtry FFmpeg (`afftdn`, `arnndn` z modelem o zgodnej licencji) i RNNoise. Przełącznik w ustawieniach
dźwięku oraz test mikrofonu z odsłuchem przed i po.

**Pliki:** `crates/capture/src/audio.rs`, `crates/core/src/config.rs`, `apps/desktop/ui/settings.slint`

**Gotowe, gdy**
- [ ] Filtr nie przesuwa dźwięku względem obrazu i nie dotyka ścieżki gry.
- [ ] Zmierzony jest koszt CPU.

## 3.5 Nakładka w grze

**Cel:** pokazać w grze stan nagrywania i potwierdzenie zapisu.

**Ograniczenie:** bez wstrzykiwania DLL i hooków, bo koliduje to z anti-cheatami. Tylko osobne okno zawsze na wierzchu,
przezroczyste dla kliknięć. W wyłącznym pełnym ekranie może być niewidoczne; wtedy zostaje dźwięk z 2.4.

**Zakres:** okno poza przechwytywanym obrazem (`SetWindowDisplayAffinity`), wybór rogu, wyłącznik, brak przejmowania fokusu.

**Pliki:** `apps/desktop/src/gui/`, `crates/platform/src/windows/`

**Gotowe, gdy**
- [ ] Nakładki nie ma na klipie i nie zmienia ona FPS w mierzalny sposób.
- [ ] Ustawienia mówią, kiedy nie będzie widoczna.

## 3.6 Lista gier w ustawieniach

**Stan:** `detection.extra_games` i `detection.ignored` można zmienić tylko w pliku TOML.

**Zakres:** lista gier dodanych i pominiętych, dodanie z uruchomionych procesów, „To nie jest gra” przy wykrytej grze
w menu nagrywania.

**Pliki:** `apps/desktop/ui/{settings,app}.slint`, `apps/desktop/src/gui/settings.rs`, `apps/desktop/src/form.rs`

**Gotowe, gdy**
- [ ] Zmiana działa od razu, bez restartu.
- [ ] Pominięcie gry w trakcie nagrywania zatrzymuje nagrywanie.
