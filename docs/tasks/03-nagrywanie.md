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
- [x] Godzinne nagranie ma zgodny dźwięk, a pamięć nie rośnie.
- [x] Zabicie procesu zostawia plik, który da się odtworzyć.
- [x] Skrót klipu działa w trakcie nagrania.
- [x] Zerwanie i wznowienie przechwytywania nie psuje pliku.

**Wyniki (22.12.2026).** Skrót domyślny to Shift+F8 (w prototypie Alt+F9, które zajmuje nakładka NVIDII).
Jak to działa, opisuje `docs/architecture.md`. Próby w aplikacji: obraz testowy 640×360, 15 kl./s, dwa tony jako
gra i mikrofon, kodowanie na procesorze, okno na niewidocznym pulpicie.

- Prawdziwa godzina w tle: obraz 3599,33 s, obie ścieżki dźwięku 3599,24 s, jedyna cisza to pierwsze 0,46 s. Pamięć procesu:
  46 MB po 5 min, 50 MB od 35. minuty do końca, razem z trzema klipami zapisanymi po drodze. Domknięcie pliku trwało 0,2 s.
- Wcześniejsze godziny na zajętym komputerze pokazały trzy błędy, już poprawione. Kolejka przed koderem mieściła 0,64 s i gubiła dźwięk
  (35 s ciszy w godzinie). Cisza dla pustych ścieżek wypierała dźwięk, który tylko się spóźnił (11 s).
  W trybie „Ręcznie” uruchomienie gry przerywało nagranie. Testy: `noise_reduction_keeps_the_time_and_the_track_of_the_game`,
  `late_sound_is_not_replaced_by_silence`, `a_game_does_not_stop_what_was_started_by_hand`.
- Zabity proces aplikacji zostawił plik 10,93 s, który dekoduje się bez błędów. Następny start dodał go do biblioteki.
- Zabity w trakcie enkoder wznowił się sam. Powstał jeden plik 17,40 s; obraz i dźwięk skończyły się w odstępie 0,12 s.
- Klip zapisany skrótem w trakcie nagrania i nagranie zakończone po nim są w bibliotece jako dwa osobne pliki.
- „Zakończ” z menu ikony domknęło trwające nagranie przy schowanym oknie.
- Edytor: z godzinnego pliku 30-sekundowy klip z końca powstał w 5 s. Miniatury osi pojawiają się po kolei.
- Koder programowy opóźniał obraz względem dźwięku o ok. 1,5 s przy 15 kl./s, także w zwykłych klipach. Dostał `-tune zerolatency`.
- Testy: `crates/capture/src/record.rs`, `crates/engine/src/tests.rs` (`a_recording_*`, `recordings_of_a_killed_application_are_recovered`).

**Wyniki (23.12.2026).** Dwa nagrania okna programu testowego po 301 s, NVENC, 1920×1080, 60 kl./s. W programie jest zakodowany czas,
a co sekundę błysk z dźwiękiem.

| Dźwięk | Względem obrazu na początku / końcu | Skrajnie | Przerwy w dźwięku |
|---|---|---|---|
| „Cały system” (wirtualny głośnik) | −17 / −9 ms | −28…−3 ms | jedna, ok. 10 ms w 255. sekundzie |
| „Tylko gra” | −26 / −20 ms | −31…−14 ms | brak |

- Przyczyny tej jednej przerwy nie znamy. Nie wróciła w drugim nagraniu ani w nagraniu samego głośnika z tego czasu.
- Klip skrótem i zrzut w trakcie działają, a nagranie zostaje jednym plikiem. Najdłuższa przerwa w obrazie: 33 ms.
- Poprawione: przechwytywanie okna dawało w obu nagraniach 62 obrazy na sekundę, więc co ok. 26. miał ten sam czas co poprzedni (ok. 4% klatek za dużo).
  Teraz FFmpeg takie obrazy pomija. Test na źródle 62,5 kl./s: `a_source_faster_than_the_encoder_has_no_two_pictures_at_once`.
  Po poprawce 5 klipów z okna (NVENC) nie ma takich par, a 4 z nich mają 59,8–59,9 kl./s. Jeden, gdy oba tryby gubiły klatki,
  miał 54,3. Tego dnia stary tryb też już nie dawał par (układ monitorów był inny), więc naprawę pokazuje test, nie te klipy.

**Zostało dla człowieka:** nagraj prawdziwą grę koderem sprzętowym i sprawdź, czy dźwięk pasuje do obrazu na początku i na końcu.

## 3.2 Zrzuty ekranu

**Zakres**
- Osobny skrót, PNG w pełnej rozdzielczości, folder gry.
- Źródło klatki działa bez włączonego bufora, a przy włączonym nie przerywa nagrywania.
- Biblioteka: rekord dostaje typ (wideo/obraz), zakładka „Zrzuty ekranu”, podgląd, kopiowanie obrazu do schowka.
- Akcje dla wideo (edycja, odtwarzanie) nie pojawiają się przy obrazach.

**Pliki:** `crates/core/src/library.rs`, `crates/capture/src/{video,library}.rs`, `crates/engine/src/lib.rs`, `apps/desktop/ui/library.slint`

**Gotowe, gdy**
- [ ] Zrzut z gry na pełnym ekranie nie jest czarny.
- [x] Stare biblioteki otwierają się bez migracji ręcznej.

**Wyniki (22.12.2026).** Skrót domyślny to Ctrl+F8 (w prototypie Alt+F1, które zajmuje nakładka NVIDII). Zrzut robi osobny proces FFmpeg
(`crates/capture/src/screenshot.rs`), ale prawdziwego ekranu jeszcze nie sprawdzono: wszystkie próby używały obrazu testowego.

- Od skrótu do pliku PNG minęło 0,35 s bez nagrywania i 0,33 s w trakcie długiego nagrania. Nagranie zostało jednym plikiem.
- Metadane bez pola `kind` czytają się jako klip, z ulubionymi i albumami. Obcy PNG w folderze gry nie trafia do biblioteki
  (`only_own_screenshots_are_listed_and_old_libraries_open`).
- Bez sesji i w trakcie nagrania: `screenshots_need_no_capture_and_leave_a_running_one_alone`.
- Zrzut nie ma edycji, odtwarzania ani wysyłki. Na liście, w podglądzie i w powiadomieniu jest „Kopiuj obraz”.

**Wyniki (23.12.2026).** Zrzut okna programu testowego przed długim nagraniem i w jego trakcie: 1280×720, czyli dokładnie wnętrze okna,
z właściwym obrazem (nie czarny). Obraz pochodzi z chwili ok. 0,25 s po skrócie. Kryterium czeka na prawdziwą grę.

**Zostało dla człowieka:** w grze na pełnym ekranie (także w trybie wyłącznym) naciśnij Ctrl+F8. Zrzut ma pokazać grę i mieć
rozdzielczość monitora. Sprawdź to samo przy włączonym nagrywaniu monitora i okna gry oraz przy HDR.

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
- [x] Testy pokazują, że nic chronionego nie jest usuwane.
- [x] Pełny dysk daje czytelny błąd i nie zostawia uszkodzonego klipu.

**Wyniki (22.12.2026).** Wybór klipów to czysta funkcja `plan` w `crates/engine/src/storage.rs`. Ten sam wynik widać w ustawieniach
i w oknie z pytaniem przed zapisaniem zmiany, więc podgląd nie różni się od działania.

- Limit liczy klipy w bibliotece, bez kosza i plików roboczych. Bez sprzątania kończy się na ostrzeżeniu.
- Nietykalne są: ulubione, klipy w albumach, szkice, klipy wysyłane i przygotowywane, klipy z ostatniej godziny oraz pliki spoza aplikacji
  (bez metadanych albo bez długości, którą dostaje każdy własny klip). Dotyczy to też kosza. Klip w koszu bez daty usunięcia zostaje.
- Sprzątanie czeka na koniec nagrania i zapisu, a przy włączonej chmurze także na wczytanie kolejki wysyłania.
- Testy: `nothing_protected_is_deleted`, `off_by_default`, `the_clean_up_moves_only_unprotected_clips_to_the_trash`,
  `the_clean_up_waits_for_a_recording`.
- Próba w aplikacji: 7 klipów (1,8 GB) przy limicie 1 GB i 2 klipy w koszu. Do kosza trafiły 3 zwykłe klipy, na zawsze zniknął 1 klip usunięty
  60 dni wcześniej. Ulubiony, klip z albumu, szkic i obcy plik zostały, choć limit nadal był przekroczony.
- Pełny dysk był symulowany. Gdy miejsca nie starczy, zapis kończy się od razu („Na dysku brakuje miejsca.”)
  (`a_full_disk_fails_a_save_before_it_starts`). Gdy zabraknie go w trakcie, znika też niedokończony plik
  (`a_full_disk_leaves_no_part_of_a_clip`, z zastępczym FFmpeg). Ostrzeżenie pojawia się poniżej 3 GB wolnego miejsca.

## 3.4 Redukcja szumów mikrofonu

**Zakres:** porównaj filtry FFmpeg (`afftdn`, `arnndn` z modelem o zgodnej licencji) i RNNoise. Przełącznik w ustawieniach
dźwięku oraz test mikrofonu z odsłuchem przed i po.

**Pliki:** `crates/capture/src/audio.rs`, `crates/core/src/config.rs`, `apps/desktop/ui/settings.slint`

**Gotowe, gdy**
- [x] Filtr nie przesuwa dźwięku względem obrazu i nie dotyka ścieżki gry.
- [x] Zmierzony jest koszt CPU.

**Wyniki (22.12.2026).** Wybrany jest RNNoise w wersji Rust: `nnnoiseless` 0.5.2, licencja BSD-3-Clause (zgodna z GPL-3.0), z modelem Xiph
w środku. Źródło: https://github.com/jneem/nnnoiseless, treść licencji: `assets/licenses/nnnoiseless.txt`.

Porównanie na syntetycznej mowie z szumem (szum w pauzach / zniekształcenie widma mowy, mniej znaczy lepiej):

| Filtr | Wentylator | Biały szum | Klawiatura | Przesunięcie |
|---|---|---|---|---|
| `afftdn`, najlepsze z 6 ustawień dla białego szumu | −0,8 dB / 11,2 dB | −19,6 dB / 11,1 dB | −8,5 dB / 14,3 dB | 25 ms |
| `arnndn`, model `std` | −22,6 dB / 9,5 dB | −20,3 dB / 10,7 dB | −14,2 dB / 3,0 dB | 10 ms |
| `nnnoiseless` | −29,0 dB / 9,7 dB | −18,6 dB / 10,5 dB | −11,1 dB / 2,9 dB | 0 po korekcie |

- `arnndn` działa podobnie, ale wymaga osobnego pliku modelu, a repozytorium modeli nie podaje dla niego zwykłej licencji.
  Oba filtry FFmpeg opóźniają dźwięk. Nasz filtr usuwa swoje opóźnienie co do próbki.
- Test `noise_reduction_keeps_the_time_and_the_track_of_the_game` koduje obie ścieżki do AAC przy 48 i 44,1 kHz: ścieżka gry jest
  identyczna co do próbki, a mikrofon przesunięty o najwyżej 3 próbki (0,06 ms).
- Przełącznik jest domyślnie wyłączony. Próbka z testu mikrofonu zostaje w pamięci i znika po wyjściu z ustawień.

**Wyniki (23.12.2026).** Ryzen 5 7600, ta sama syntetyczna mowa z szumem (120 s), trzy powtórzenia. Procent dotyczy jednego rdzenia.

| Mikrofon | Bez redukcji | Z redukcją |
|---|---|---|
| mono | do 0,01% | 0,34% |
| stereo | 0,01% | 0,66–0,69% |

- Cały proces CLI z obrazem testowym i tonem zamiast mikrofonu, po 45 s: bez redukcji 2,3 i 2,5% rdzenia, z redukcją 2,6 i 3,5%.
- Odsłuch próbki na wirtualnym głośniku: obie wersje grają po 5 s. Próbką był ton, nie prawdziwy mikrofon.

**Zostało dla człowieka:** nagraj próbkę prawdziwym mikrofonem i posłuchaj obu wersji.

## 3.5 Nakładka w grze

**Cel:** pokazać w grze stan nagrywania i potwierdzenie zapisu.

**Ograniczenie:** bez wstrzykiwania DLL i hooków, bo koliduje to z anti-cheatami. Tylko osobne okno zawsze na wierzchu,
przezroczyste dla kliknięć. W wyłącznym pełnym ekranie może być niewidoczne; wtedy zostaje dźwięk z 2.4.

**Zakres:** okno poza przechwytywanym obrazem (`SetWindowDisplayAffinity`), wybór rogu, wyłącznik, brak przejmowania fokusu.

**Pliki:** `apps/desktop/src/gui/`, `crates/platform/src/windows/`

**Gotowe, gdy**
- [x] Nakładki nie ma na klipie i nie zmienia ona FPS w mierzalny sposób.
- [x] Ustawienia mówią, kiedy nie będzie widoczna.

**Wyniki (22.12.2026).** Osobne okno Win32 (`crates/platform/src/windows/overlay.rs`), widoczne tylko przez 3 s po zdarzeniu: start nagrywania,
zapis klipu lub zrzutu, początek i koniec długiego nagrania, błąd. Ustawienia → Aplikacja: wyłącznik i sześć miejsc na ekranie z grą.

- Sprawdzone w aplikacji na niewidocznym pulpicie: okno ma `WDA_EXCLUDEFROMCAPTURE` (0x11), style „zawsze na wierzchu”,
  „bez aktywacji” i „przezroczyste dla kliknięć”. Fokus po komunikacie był ten sam, a okno znikło po 2,97 i 2,99 s.
- Zmiana miejsca i wyłączenie działają po zapisie ustawień, bez restartu. Wyłączenie usuwa okno.
- Windows przed 10 2004 (kompilacja 19041) nagrałby w miejscu nakładki czarny prostokąt, więc tam się nie włącza. Nie ma jej też na Linuksie.
- Gdy okno MedalCraft jest schowane, nakładka zastępuje powiadomienie systemowe o udanym zapisie. Błąd pokazują oba.

**Wyniki (23.12.2026).** Program testowy w zwykłym oknie na głównym ekranie, nakładka nad jego obrazem.

- Klip z okna i klip z ekranu: nakładka była widoczna przez 185 klatek, a obraz pod nią różni się od wzoru najwyżej o 0 i 2 z 255.
  Zwykłe okienko położone obok dla kontroli widać na wszystkich 275 klatkach klipu z ekranu.
- FPS na przemian z nakładką i bez niej, po 7 s, w tle nagrywanie okna (NVENC):

  | GPU | Bez | Z nakładką |
  |---|---|---|
  | lekkie obciążenie, 4 pary | 116,3 | 116,3 |
  | ok. 60%, 4 pary | 115,9 | 116,8 |
  | pełne obciążenie, 4 pary | 35,4 (33,8–37,0) | 35,2 (34,5–35,9) |
  | duże obciążenie, 5 par, mediana | 112,4 | 112,5 |

  Mediana, bo w jednym odcinku bez nakładki coś innego zajęło kartę (73,9 kl./s).

- Najdłuższa klatka przy pełnym obciążeniu: 34 ms bez nakładki, 34–50 ms z nią i raz 847 ms, w pierwszym odcinku.
  W 16 pozostałych odcinkach z nakładką tak długa klatka się nie powtórzyła. Przyczyny nie znamy.

**Zostało dla człowieka:** nagraj grę w oknie bez ramek z przechwytywaniem ekranu i okna gry i sprawdź, że komunikatu nie ma na klipie.
Porównaj FPS gry z nakładką i bez niej w chwili komunikatu.

## 3.6 Lista gier w ustawieniach

**Stan:** `detection.extra_games` i `detection.ignored` można zmienić tylko w pliku TOML.

**Zakres:** lista gier dodanych i pominiętych, dodanie z uruchomionych procesów, „To nie jest gra” przy wykrytej grze
w menu nagrywania.

**Pliki:** `apps/desktop/ui/{settings,app}.slint`, `apps/desktop/src/gui/settings.rs`, `apps/desktop/src/form.rs`

**Gotowe, gdy**
- [x] Zmiana działa od razu, bez restartu.
- [x] Pominięcie gry w trakcie nagrywania zatrzymuje nagrywanie.

**Wyniki (22.12.2026).** Ustawienia → Gry: dodane gry, dodawanie z uruchomionych programów (w Windows tylko tych z oknem) i pominięte programy.
Ta strona zapisuje się od razu, bez „Zapisz zmiany”. „To nie jest gra” jest przy nazwie gry w menu nagrywania.

- W aplikacji (obraz testowy, okno `charmap.exe` w roli gry, niewidoczny pulpit): „Dodaj” dało wykrycie w ułamku sekundy.
  „To nie jest gra” podczas długiego nagrania w ułamku sekundy zakończyło je i nagrywanie, a plik trafił do biblioteki. Program działał dalej.
- Próba w aplikacji szła w trybie „Ręcznie”. Tryb „Gdy działa gra” sprawdza test `ignoring_the_game_stops_everything_at_once`,
  także po ręcznym wyłączeniu i włączeniu nagrywania w trakcie gry.
- Prawdziwy wykrywacz sprawdza test `an_ignored_game_exits_and_an_added_one_starts`.
- Program jest najwyżej na jednej liście, a wielkość liter nie ma znaczenia. W Wine liczy się nazwa programu Windows.

## 3.7 Odrzucony plik ustawień

**Stan:** gdy plik ustawień ma nieznany klucz, złą wartość albo nie da się go odczytać, aplikacja rusza z domyślnymi
i może nagrywać do domyślnej biblioteki. Zdarza się to po literówce i po powrocie do starszej wersji.

**Zakres:** wstrzymanie startu, okno z przyczyną i wyborem, błąd w CLI.

**Pliki:** `crates/engine/src/config.rs`, `crates/runtime/src/broken.rs`, `apps/desktop/ui/broken.slint`,
`apps/desktop/src/gui/broken.rs`, `apps/cli/src/main.rs`

**Gotowe, gdy**
- [x] Przy odrzuconym pliku nie rusza nagrywanie, wykrywanie gier, skróty ani sprzątanie, a w folderze klipów nic nie powstaje.
- [x] Okno podaje plik, wiersz i klucz. Można otworzyć folder, spróbować ponownie albo zacząć z domyślnymi.
- [x] Start z domyślnymi najpierw zapisuje obok kopię starego pliku. Bez kopii nic się nie zmienia.
- [x] Okno pojawia się także przy `--background`.
- [x] CLI kończy się błędem i podaje to samo miejsce.
- [x] Brak pliku nadal oznacza ustawienia domyślne.

**Wyniki (23.12.2026).** Engine powstaje dopiero po wczytaniu pliku albo po decyzji użytkownika. Kopia ma nazwę `config.toml.old1`, potem `.old2` itd.

- W aplikacji (niewidoczny pulpit, osobny plik i folder klipów) sprawdzone: nieznany klucz, zła wartość, błąd składni, ponowienie po naprawie,
  start z domyślnymi, brak możliwości zapisania kopii, zamknięcie okna i drugie uruchomienie, które pokazuje to samo okno.
- „Zacznij z domyślnymi” szło w próbnej kompilacji, w której domyślne ustawienia wskazywały folder testowy.
  Prawdziwe domyślne sprawdza test `starting_over_keeps_every_old_file`.
- „Otwórz folder z plikiem” nie było klikane, bo Eksplorator otworzyłby się na pulpicie użytkownika. Używa tej samej funkcji co „Pokaż w folderze” przy klipie.
- `medalcraft-cli config path` działa także przy odrzuconym pliku.
