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

Engine jest jedynym właścicielem lifecycle sesji. Maszyna stanów:
Idle → AwaitingPermission → Capturing → Saving → Capturing → Stopping → Idle.
Saving oznacza snapshot w tle; przechwytywanie trwa. Błędy przechodzą do Faulted,
anulowanie kończy zadania i zwalnia zasoby w ich właściwych wątkach.
Gdy samo źródło obrazu się skończy (gra zmienia tryb ekranu, okno znika), engine wznawia je
bez utraty bufora i dźwięku; inny format obrazu zaczyna bufor od nowa. Okno gry wskazuje detektor
razem z rozmiarem, z którego bierze się kształt obrazu. Nowy rozmiar w trakcie długiego nagrania czeka na jego koniec, bo plik ma jeden format. Okno jest podawane
także gdy pojawi się później niż proces.

## Własność i wydajność

Obiekty COM, konteksty PipeWire, powierzchnie DMA-BUF/D3D11 i fence'y są prywatne
w adapterze. Publiczny port video łączy capture i encoder: powierzchnie nie muszą
przechodzić przez API generycznego bufora CPU. Import GPU jest celem, nie obietnicą:
format, sterownik lub koder mogą wymagać konwersji/kopii. Nie wymuszamy Send na
natywnych uchwytach; Send dotyczy fasady z kanałem poleceń.

Kanały muszą mieć skończoną pojemność. Callbacki używają prealokowanych slotów i
try_send, bez blokowania, operacji dyskowych lub HTTP. Zapełnienie
kolejki video: odrzucenie przed encoderem albo reset do kolejnego keyframe;
nie wolno usuwać losowych pakietów referencyjnych po kodowaniu. Audio zgłasza
nieciągłość; worker uzupełnia ją zgodnie z zegarem. Worker sterujący zbiera liczniki
utraconych ramek, opóźnienia, długości kolejek i szacunkowy koszt kopii.

Replay przechowuje skompresowane GOP-y oraz powiązane pakiety audio w granicach
czasu i bajtów. Zapis zaczyna się od klatki kluczowej, zachowuje extradata kodeków
oraz poprawne PTS/DTS, rebazuje znaczniki do nowego kontenera i wyrównuje audio.
Sięga tak daleko, jak dłuższa z dwóch wartości: `clips.clip_seconds` i `replay.duration_seconds` (`Settings::reach_seconds`). Dłuższy klip
wydłuża więc bufor sam, a krótszy nie zmienia tego, co ktoś wybrał świadomie. Limit bajtów liczy `core/src/memory.rs`: przepływność obrazu
razy 1,5 (tyle koder może dać przy trudnym obrazie), wszystkie ścieżki dźwięku i części między klatkami kluczowymi, osobno dla obu obrazów, razem najwyżej 1/3
pamięci komputera. Domyślne `max_bytes` znaczy „dobierz sam”, każda inna wartość to twardy limit z pliku (najwyżej połowa pamięci).
Zmiana długości w trakcie nagrywania tylko przestawia granice (`Engine::fit_buffers`): koder działa dalej, a to, co już jest w buforze, zostaje.
Bufor drugiego obrazu nie maleje, dopóki jakiś klip czeka na dźwięk. `EngineEvent::ClipSaved` mówi w `short`, że w pamięci było mniej, niż chciano.
Snapshot przypina segmenty; limit obejmuje też przypięte dane. Gdy nie ma budżetu,
zapis należy odrzucić lub ograniczyć liczbę równoległych snapshotów. Muxer pisze
plik tymczasowy obok docelowego (`.nazwa.partial`), utrwala go na dysku i dopiero wtedy zmienia mu nazwę.
Nazwy rozdaje biblioteka; nazwa obiecana jednemu klipowi nie trafi do drugiego, nawet gdy pliku jeszcze nie ma.
FFmpeg, który zawisł przy zapisie klipu (4 min) albo edycji (10 min bez znaku życia), jest kończony.

Ścieżka, która zaczyna się później niż obraz, dostaje na początku ciszę (`mux::late_starts`), bo FFmpeg odrzuca plik ze ścieżką, której
nie znajdzie na początku. Długie nagranie czeka na wszystkie ścieżki do 10 s; gdy dźwięk przyjdzie później, zaczyna jeden nowy plik.

Dźwięk przychodzi z kodera później niż obraz. Klip i kończące się nagranie czekają więc na dźwięk do końca swojego
obrazu, najwyżej 10 s (`saving.rs`). Klip, którego nie udało się zapisać, silnik trzyma w pamięci 10 minut:
`Command::RetryClip` zapisuje go jeszcze raz.
`EngineEvent::SaveStarted` wychodzi zaraz po wycięciu klipu z bufora, zanim powstanie plik: wtedy gracz słyszy sygnał i widzi kartę.
Pusty bufor i brak miejsca są sprawdzane wcześniej i dają od razu `SaveFailed`; takie samo żądanie w trakcie zapisu daje `SaveBusy`.
`ClipSaved` niczego już nie ogłasza, a gdy plik się nie uda, przychodzi `SaveUndone` i `SaveFailed`.
Jedna akcja może mieć wiele skrótów (`[[hotkeys.more]]`), a skrót klipu własną długość; pamięć sięga najdłuższej z nich (`Settings::reach_seconds`).
Te same klawisze mogą robić jedną rzecz po naciśnięciu, a drugą po przytrzymaniu: `Settings::chords` składa je w jeden `Chord`, więc adapter rejestruje każdą kombinację raz
i mówi tylko o jej miejscu na liście. Naciśnięcie czeka na puszczenie klawisza tylko wtedy, gdy przytrzymanie robi coś innego. Czas liczy `core/src/hold.rs`, a pilnuje go osobne zadanie (`engine/src/hold.rs`), bo silnik bywa zajęty.
Adaptery mówią tylko o wciśnięciu i puszczeniu klawisza; RegisterHotKey o puszczeniu nie mówi, więc Windows pyta o stan klawisza, dopóki jest wciśnięty.
Gdy przed grą z prawami administratora stanu klawisza nie widać, skrót z dwiema akcjami działa jak naciśnięty, a skrót tylko do przytrzymania jak przytrzymany.
Portal Waylanda dostaje osobną nazwę dla każdej kombinacji (`save-clip`, `save-clip-120s`), żeby pulpit pamiętał jej klawisze.
Koder dźwięku, który umarł, wraca po 5 s, a przerwa po uśpieniu
komputera nie jest wypełniana ciszą. Nagranie z przerwą dłuższą niż minuta dzieli się na dwa pliki.

Długie nagranie bierze te same zakodowane pakiety co bufor, więc drugi enkoder nie jest potrzebny. Wątek
zapisu składa z nich MPEG-TS i podaje procesowi FFmpeg, który pisze pofragmentowany MP4 w
`.medalcraft/recordings`. Przerwany plik da się odtworzyć, a na końcu FFmpeg zamienia go w miejscu na zwykły
MP4 (`hybrid_fragmented`, FFmpeg ≥ 7.1; starszy zostawia fragmenty). Engine nigdy nie czeka na dysk: gdy
kolejka pakietów się zapełni, nagranie omija obraz do następnej klatki kluczowej. Nagranie żyje dłużej niż
sesja przechwytywania. Przerwę widać jako stojący obraz i ciszę, a inny format obrazu zaczyna następny plik.
Kończy je użytkownik, koniec gry, mniej niż 1 GB wolnego miejsca albo minuta bez obrazu. Pliki po zabitym
programie naprawia i dodaje do biblioteki następny start.

Drugi obraz (`engine/src/second.rs`) ma własny proces FFmpeg, własny bufor z osobnym limitem pamięci i własne błędy; żaden z nich nie zatrzymuje nagrywania gry.
Gdy nic nie jest wybrane, nie powstaje ani proces, ani bufor. Oba procesy biorą czasy klatek z jednego zegara monotonicznego systemu w chwili ich pobrania
(`VideoConfig::paired`), więc nie trzeba ich potem zgrywać. Źródłem jest `gfxcapture`, które daje klatkę tylko po zmianie obrazu: koder drugiego strumienia
nie czeka na następne, a plik ma zmienną liczbę klatek i znacznik w `handler_name`, po którym podgląd, edytor i render wiedzą, że trzymać ostatnią klatkę (`edit::held_filter`).
Zapis (`second::fit`) rozciąga obraz dokładnie na granice klipu z gry. Drugi obraz, który zaczął się później, stoi na początku; w długim nagraniu jego plik zaczyna się później, a różnicę trzyma `Pair::offset_ms`.

**Windows 10 i żółta ramka.** Przed build 20348 Windows Graphics Capture rysuje ramkę wokół nagrywanego ekranu i nie da się jej wyłączyć (`IsBorderRequired`; od 20348 `gfxcapture` sam ją wyłącza).
Monitor i jego wycinek bierze tam więc `ddagrab` (Desktop Duplication), także do zrzutów i podglądów. `displays::duplicated` znajduje monitor po uchwycie, bo numer DXGI (karta i wyjście) to nie numer z listy monitorów.
Bez skalowania obraz zostaje na karcie. Skalowanie, obrócony monitor i monitor innej karty idą przez pamięć (`hwdownload`), bo `scale_d3d11` nie działa na każdej karcie. Gdy `ddagrab` nie ruszy, zostaje `gfxcapture` z ramką.
Okno gry lub programu nadal bierze `gfxcapture`, z ramką: Desktop Duplication zna tylko cały monitor, więc po Alt+Tab nagrałby inne programy.

Co 2 s silnik sprawdza monitory i okna przez `Screens`. Monitor pamiętany jest po modelu i gnieździe, nie po numerze. Zamknięte lub zminimalizowane okno programu, odłączony monitor, wycinek poza ekranem
i gra na tym samym ekranie dają stan `NoSecond` i jeden komunikat; nigdy nie nagrywa się wtedy czegoś innego. Pod Waylandem drugi obraz ma w portalu własną zgodę (`linux/second.rs`).

W bibliotece para to dwa pliki z tym samym `Pair::id` w metadanych. `library::join_pairs` składa je w jeden rekord (`ClipRecord::second`), a kosz, przywracanie, nazwa, ulubione, albumy i limit miejsca działają na obu.
Edycje i szkice należą do plików. Gdy jednego pliku brakuje, drugi jest zwykłym klipem. Film z dwóch obrazów robi `capture/src/edit/compose.rs` z zapisanych edycji obu.

Nagranie samego ekranu (`engine/src/only_screen.rs`, `Command::RecordScreen`) to zwykłe długie nagranie z innym źródłem: monitorem albo jego fragmentem.
Na ten czas sesja startuje od nowa z tym źródłem, bufor zaczyna się od zera, a drugi obraz stoi. Zapisane ustawienia się nie zmieniają.
Gra, która wystartuje albo się skończy w trakcie, niczego nie zmienia; jej bufor rusza po końcu nagrania. Drugie nagranie w trakcie pierwszego dostaje odmowę.
Klipy i nagrania mają w metadanych stałą nazwę `library::SCREEN`, którą interfejs tłumaczy. Ścieżka „gry” to wtedy dźwięk systemu, chyba że jest wyłączona.
Tak samo działa stałe źródło `capture.target = "region"`, tylko o czasie nagrywania decyduje `detection.trigger`, jak zawsze.

Źródło `CaptureTarget::Monitor` daje klatkę tylko po zmianie obrazu, więc plik ma ten sam znacznik co drugi obraz, a ostatnia klatka trwa do końca dźwięku.
Co 2 s silnik szuka monitora po tożsamości. Nowa rozdzielczość daje nowy plik, a fragment jest przycinany do tego, co zostało, zawsze do parzystych boków.
Odłączonego monitora nic nie zastępuje: silnik próbuje dalej, a po minucie kończy nagranie. Położenie monitora na pulpicie i skalowanie nie mają znaczenia, bo fragment liczy się w jego pikselach.
Pod Waylandem ekran wskazuje się w oknie systemu, a fragment wycina filtr `crop` z obrazu portalu. Zgoda na takie nagranie ma własny token, więc nie zmienia zapamiętanego wyboru dla gier.

Instalator nie zabija programu. Każda kopia trzyma nazwane zdarzenie sesji `Local\MedalCraft-quit-<skrót ścieżki exe>`
(`crates/platform/src/closing.rs`). `--quit` sygnalizuje je i czeka, aż nazwa zniknie, czyli aż ostatni proces tego pliku się skończy.
Program robi wtedy to samo co po „Zakończ”: domyka nagranie i czeka na zapisywane klipy. Działa to też w oknie o odrzuconych ustawieniach.

FFmpeg jest szukany kolejno w ustawieniach, `MEDALCRAFT_FFMPEG`, folderze programu i PATH. Plik wskazany w dwóch pierwszych
miejscach musi istnieć; nic go nie zastępuje. Bez FFmpeg GUI działa bez silnika i pokazuje ekran, z którego można go wskazać;
`Gui::start_engine` uruchamia wtedy silnik bez restartu programu. Przy pierwszym uruchomieniu silnik rusza
dopiero po wyborze folderu, skrótu i mikrofonu (`gui/welcome.rs`).

Zrzut ekranu robi osobny, krótki proces FFmpeg z tym samym źródłem co nagranie, ale w pełnej rozdzielczości.
Działa więc bez sesji i jej nie przerywa. PNG pojawia się w folderze gry dopiero jako cały plik. W bibliotece
rekord ma typ (klip, nagranie, zrzut); brak typu w starych metadanych oznacza klip. Obcych plików PNG biblioteka nie pokazuje.

Nakładka (`crates/platform/src/windows/overlay.rs`) to osobne okno z własnym wątkiem. Nie wchodzi do procesu gry, nie bierze fokusu ani kliknięć,
a `WDA_EXCLUDEFROMCAPTURE` wyłącza je z przechwytywania. Kartę rysuje GDI+ (`card.rs`) raz na komunikat; potem okno tylko się przesuwa i zanika. O treści decyduje `gui/overlay.rs` na podstawie zdarzeń silnika, więc działa też bez okna programu.

Szybkie ustawienia nad grą (`gui/panel.rs`, `ui/panel.slint`) to zwykłe okno Slinta na cały monitor gry, przezroczyste na środku. Otwiera je skrót `hotkeys.overlay`
(domyślnie wyłączony) przez zdarzenie `OverlayAsked`; ten sam skrót, Esc albo kliknięcie w pusty środek zamyka. Okno bierze klawiaturę i mysz, a po zamknięciu oddaje fokus grze.
Zmiana idzie tą samą drogą co w ustawieniach: sprawdzenie, plik, `ReloadSettings`. To, czego wymaga system (miejsce nad grą, brak na pasku zadań, wyłączenie z nagrań), robi
`crates/platform/src/panel.rs`. Pod Waylandem okna rysowane bez karty graficznej są nieprzezroczyste, więc panel jest tam małym, pełnym oknem.

Po zmianie listy gier silnik uruchamia wykrywanie od nowa i przekazuje mu znane gry. Gra, która przestała się liczyć, daje zwykłe `GameExited`,
więc nagrywanie i długie nagranie kończą się tak samo jak po wyjściu z gry.

Redukcja szumów (`denoise.rs`, RNNoise) działa w wątku, który karmi koder AAC, i tylko na ścieżce mikrofonu.
Opóźnienie sieci jest usuwane przed kodowaniem, więc znaczniki czasu się nie zmieniają. Kolejka przed koderem mieści 10 s dźwięku,
żeby chwilowy brak procesora nie zostawiał ciszy. Ścieżka bez dźwięku dostaje ciszę dopiero sekundę po ostatnim pakiecie.

Co kilka sekund silnik czyta wolne miejsce, a po zapisie i co 10 minut sprawdza limit (`storage.rs`). Automatyczne
sprzątanie jest domyślnie wyłączone. Wybór klipów jest osobną funkcją bez skutków ubocznych, używaną też do podglądu.

Wszystkie ścieżki używają jednej monotonicznej osi czasu sesji. Kalibracja zegarów
urządzeń, drift correction i resampling są obowiązkiem workerów, nie GUI.

### Klipy na głos

Domyślnie wyłączone (`[voice]`). Port `VoiceListener` jest w `core/src/voice.rs`, adapter VOSK w `crates/voice`, a silnik (`engine/src/voice.rs`)
uruchamia go tylko wtedy, gdy funkcja jest włączona i działa bufor powtórki albo trwa próba mikrofonu w ustawieniach. Po zatrzymaniu model znika z pamięci.
Zdarzenie `Heard` niesie numer frazy; silnik zapisuje klip o jej długości tak samo jak po skrócie, a podczas próby niczego nie zapisuje.
`Settings::reach_seconds` uwzględnia najdłuższą frazę.

- Pobieranie (`files.rs`) rusza dopiero po włączeniu w oknie: adresy, rozmiary i SHA-256 są stałe w kodzie, suma jest sprawdzana przed rozpakowaniem,
  ścieżki spoza folderu są odrzucane, a gotowy folder pojawia się na końcu jedną zmianą nazwy. Biblioteka jest ładowana z pełnej ścieżki.
- Są dwa modele. Angielski przychodzi z biblioteką, polski (53 MB) sam, gdy jakaś fraza nie jest angielska; każdy ładuje się tylko, gdy ma swoją frazę.
  Polskie słowo spoza listy modelu składa się ze znanych kawałków („klipuj” to „klip uj”), bo po polsku czyta się tak, jak się pisze.
- Dźwięk (`listen.rs`) to osobny strumień wybranego mikrofonu, 16 kHz mono, w wątku o niskim priorytecie. Brak mikrofonu oznacza ciche ponawianie.
- Gramatyka to frazy, `[unk]` i kilka częstych słów, które przejmują podobnie brzmiące zdania. Fraza liczy się, gdy wynik częściowy jest stały,
  końcowy ją potwierdza z wystarczającą pewnością i minęły 2 s od poprzedniej.
- Ani dźwięk, ani rozpoznany tekst nie trafia do logów, raportu ani na dysk. Raport mówi tylko, czy funkcja jest włączona i ile jest fraz.
- Windows x64 i Linux x86_64 z glibc; Flatpak nie ma dostępu do sieci, więc karta mówi, że funkcja jest niedostępna.
- Próby z prawdziwym VOSK: `MEDALCRAFT_TEST_VOICE=<folder> cargo test -p medalcraft-voice -- --ignored`. Mowę tworzy Windows prosto do plików.

## Systemy i wykrywanie

| Obszar | Linux | Windows |
| --- | --- | --- |
| Video | Wayland: ScreenCast portal + PipeWire (kopia przez CPU, surowe klatki na stdin FFmpeg); X11: `x11grab` | WGC/D3D11; DXGI jako późniejszy fallback |
| Okna i aktywne okno | X11: EWMH, PID z XRes; KDE Wayland: skrypt w KWin (`linux/kwin.rs`); inne pulpity: brak | Win32 foreground/window events |
| Audio aplikacji | połączenia tylko z węzłami PipeWire tej gry; bez PipeWire brak | process loopback i drzewo PID, każdy program osobno; Windows 10 od build 19041 po próbie, od 20348 zawsze |
| Skróty globalne | X11: XGrabKey; Wayland: portal GlobalShortcuts, w zapasie polecenia przez gniazdo jednej instancji | RegisterHotKey |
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

**Po czym poznajemy grę.** Pierwsza pasująca odpowiedź wygrywa:

1. Ustawienia: `ignored` nigdy, `extra_games` zawsze. Porównujemy samą nazwę pliku, więc dwa różne programy `game.exe` mają wspólną odpowiedź.
2. Lista znanych plików (`catalog.rs`), a po niej lista programów, które grą nie są: przeglądarki, odtwarzacze, edytory, launchery, komunikatory, narzędzia.
3. Dane sklepu na dysku (`stores.rs`), razem z prawdziwą nazwą: Steam (`appmanifest_*.acf`; typ „narzędzie” z pamięci podręcznej Steama odpada), Epic (`.item`),
   GOG (rejestr, `goggame-*.info`), Xbox (`MicrosoftGame.config`), EA (`installerdata.xml`), Riot, Ubisoft i Battle.net (rejestr), a na Linuksie zmienne Heroic i Lutris.
   Uszkodzony plik jest pomijany i zostaje nazwa folderu biblioteki.
4. Zachowanie (`traces.rs`), tylko dla programów z oknem:

| Ślad | Cały monitor | Karta graficzna (3D) | Wynik |
| --- | --- | --- | --- |
| pliki silnika obok programu (Unity, Unreal, Godot i inne) | tak | – | gra |
| pliki silnika obok programu | nie | ≥ 2% | gra |
| wpis Windows (`GameConfigStore`) | tak | – | gra |
| wpis Windows | nie | ≥ 10% przez 3 odczyty | pytanie |
| brak | tak | ≥ 10% przez 3 odczyty, bez dekodowania wideo | pytanie |
| pliki Chromium, CEF lub Gecko | dowolnie | dowolnie | nic |

`GameConfigStore` myli się na pojedynczych narzędziach, dlatego sam nie wystarcza. Film 4K60 na całym ekranie zajmował ok. 3% karty (RTX 4070), stąd próg 10%.
Lekka gra bez śladów silnika może go nie przekroczyć; wtedy zostaje „Dodaj z uruchomionych”.
Kartę czytamy tylko dla kandydatów: liczniki „GPU Engine” na Windows, `/proc/<pid>/fdinfo` na Linuksie. Sterownik NVIDIA na Linuksie nic tam nie podaje,
więc liczą się pliki silnika i cały ekran.

Na Windows procesy otwieramy wyłącznie z `PROCESS_QUERY_LIMITED_INFORMATION`, bez czytania pamięci, modułów i hooków. Dlatego nie używamy tam `sysinfo`,
które prosi o `PROCESS_VM_READ`. Skan bierze same numery procesów, a szczegóły tylko nowych.

Gra ze sklepu liczy się na Windows dopiero, gdy ma okno. Procesy o tej samej nazwie gry to jedna gra; gdy launcher się zamknie, zastępuje go proces z oknem.
Z kilku gier nagrywana jest ta na wierzchu, a długie nagranie zostaje przy swojej. Pod Waylandem poza KDE cudzych okien nie widać: pliki silnika i załadowana biblioteka
graficzna dają grę, a o nieznane programy nie pytamy.

Niepewny program wysyła `GameEvent::Unsure`. Silnik go nie nagrywa i raz ogłasza `GameUnsure`; pytanie trafia do `detection.unsure`,
a odpowiedź do `extra_games` albo `ignored`. Powód rozpoznania (`Evidence`) idzie z grą aż do interfejsu.

PipeWire node może nie mieć wiarygodnego PID. W takim przypadku nie zgadujemy
źródła audio i nie przełączamy się po cichu na nagranie całego systemu.
Na Linuksie `GameAudioCapturer` łączy swój strumień z wyjściami gry. Klient PipeWire ma numer procesu sprawdzony przez serwer,
klient PulseAudio tylko podaje swój, więc numer porównujemy z `/proc` (także `NSpid` w kontenerach) i z nazwą programu.
Do gry należą jej potomkowie oraz programy z tym samym folderem Proton/Wine. Gdy pasuje też ktoś obcy, strumień nie jest nagrywany.
Po 15 s bez dopasowania status dostaje `audio_problem`. Dźwięku całego systemu aplikacja wtedy nie bierze.

PulseAudio może wymagać routingu do osobnego sinka; nie daje zawsze równoważnej
izolacji per-process. Gra, rozmowa, mikrofon i miks mają osobne `TrackId`.

**Rozmowa.** Programy z `audio.voice_programs` mają własną ścieżkę (`AudioSource::Programs`), a „Cały system” je pomija
(`AudioSource::SystemWithout`). Role ścieżek zapisuje i czyta `Sound` z `core/src/media.rs`: tytuły „Gra”, „Rozmowa”, „Mikrofon”
w MP4 i MKV; pliki bez tych nazw mają role według kolejności.

- Windows: process loopback bierze jedno drzewo procesów na strumień i albo je nagrywa, albo pomija. Rozmowa to jeden strumień na program,
  zsumowane w `windows/voice.rs`. Pominąć da się tylko jeden program naraz; gdy grają dwa, drugi zostaje w ścieżce gry, a `audio_problem` go wymienia.
  Listę programów czyta jeden wątek dla obu ścieżek, co 0,4 s. Zmiana pomijanego programu to przejęcie przez nowy strumień bez luki.
- Tryb pomijania słyszy wszystkie urządzenia wyjściowe. Mikser, który odtwarza dźwięk drugi raz (Sonar, VoiceMeeter), może przez to dać echo
  albo wpuścić rozmowę do ścieżki gry. Wtedy pomaga ustawienie „Razem z grą”.
- Linux: `GameAudioCapturer` ma osobny strumień PipeWire dla każdej ścieżki i łączy go z wyjściami właściwych programów; tu można pominąć ich dowolnie wiele.
  Wyjścia filtrów i pętli (`node.link-group`) nie trafiają do ścieżki gry, bo powtarzają cudzy dźwięk. Bez PipeWire rozmowa zostaje w dźwięku systemu.
- Gdy rozdzielić się nie da, silnik zgłasza `NO_VOICE_TRACK`. Klip bez rozmowy nie dostaje jej pustej ścieżki; długie nagranie ją ma, bo nie wiadomo z góry,
  czy ktoś się odezwie, a edytor ukrywa pasek, na którym jest sama cisza.

**Każdy program osobno.** Domyślne przy „Cały system”, Windows od 10 2004 (build 19041): jedno źródło `AudioSource::EveryProgram`
zastępuje wtedy ścieżki gry i rozmowy. „Tylko gra”, „Wyłączony” i rozmowa „Razem z grą” działają jak wyżej. Decyzje (`platform/src/programs.rs`)
nie wywołują systemu, więc testy sprawdzają je na zmyślonych programach; `windows/programs.rs` tylko czyta sesje i procesy i otwiera strumienie.

- Kto gra: sesje audio co 0,2 s, lista procesów co 1 s albo od razu, gdy pojawi się nieznany numer. Proces to PID i czas startu, a rodzic młodszy od dziecka się nie liczy.
- `trees` wybiera drzewa, z których żadne nie zawiera innego, a każdy grający proces jest w dokładnie jednym. Przeglądarka otwarta z Discorda ma własne drzewo,
  dopóki Discord milczy. Gdy grają oba, Windows daje tylko ich sumę: idzie na jedną ścieżkę, a `audio_problem` wymienia te programy.
- Gra, rozmowa, muzyka i przeglądarki dostają strumień, zanim zagrają. Inny program może stracić początek pierwszego dźwięku, do około 0,2 s.
- 12 ścieżek: 11 własnych i jedna wspólna („Inne”) dla reszty i dla programów z wyborem „Razem”. Ścieżka należy do programu do końca sesji,
  więc po restarcie wraca na swoją. Dźwięków systemu (proces 0) nie ma na żadnej ścieżce.
- Wszystkie ścieżki idą jednym pakietem o 24 kanałach (`TrackId::PROGRAMS`) do jednego procesu FFmpeg, który koduje 12 strumieni AAC.
  Nowy program nie zmienia więc kodera ani bufora. Mikrofon ma swój koder, jak dotąd. 60 s dźwięku na 12 ścieżkach to 7,8 s pracy procesora.
- Zapis pomija ścieżki, na których przez cały plik była cisza, także mikrofon. Długie nagranie robi to na końcu.
- Kim jest ścieżka, mówi jej tytuł w pliku: `Muzyka: Spotify [Spotify.exe]`. Przechodzi przez edycję, kopię i import; ta sama lista jest w metadanych klipu (`slots`).
  Nazwy programów nie trafiają do logów ani raportu.
- Gdy rozdzielić się nie da (starszy Windows, Linux bez PipeWire), zostaje podział na grę i rozmowę, a ustawienia to mówią.

**Ikony programów.** `platform/src/icons.rs` bierze ikonę z pliku exe na osobnym wątku i zapisuje PNG do 128 px w `.medalcraft/icons` w bibliotece.
Klip pokazuje ją także po odinstalowaniu programu. Bez ikony jest symbol rodzaju: nuta, przeglądarka, rozmowa. Nic nie jest pobierane z sieci.

**Ikony gier.** Kluczem jest nazwa gry (`game_icon_key`), bo tak samo gra nazywa się w klipach i folderach: inna ścieżka albo wersja exe niczego nie zmienia, a dwie gry z takim samym plikiem mają dwie ikony.
Silnik zapisuje ikonę przy wykryciu gry (`IconStore::keep_game`). Kolejność: ikona ze sklepu (Steam, Xbox, GOG, Epic, Riot, Battle.net), plik exe gry, małe 32 px z pamięci Steam. Pierwsza o boku 48 px lub większa zostaje na zawsze, mniejsza ustępuje lepszej.
Java, Electron, Python, DOSBox i inne programy, które tylko uruchamiają gry (`is_runtime`), nie dają swojej ikony. Minecraft bierze blok trawy z plików gry albo z launchera.
Gry ze starszych klipów są szukane raz, po pierwszym odczycie biblioteki; `icons/games.json` pamięta, czego już szukano (same skróty nazw), i które programy to które gry (nazwa pliku i gry, bez ścieżek).

`platform/src/pictures.rs` czyta ICO, PNG, JPG i ikony z plików PE jako obce dane: limity rozmiaru, wymiarów i pamięci, a zły plik to brak ikony. Działa tak samo w Linuksie, więc gry z Wine i Protona też mają ikony.
Okno pyta o ikonę przez `Games.look` (`gui/games.rs`, element `GameMark`). Pliki czyta osobny wątek, a obraz w rozmiarze dokładnie co do piksela jest jeden dla wszystkich kart. Bez ikony jest kafelek z pierwszą literą i stałym kolorem; prawie czarne ikony dostają jasne tło.

**Edycja dźwięku.** `part_gain` w `core/src/edit.rs` liczy głośność fragmentów z przejściem 20 ms. Podgląd (`gui/player.rs`, `limiter.rs`) i zapis
(`capture/src/edit.rs`) stosują ten sam wzór i ogranicznik; test `the_preview_sounds_like_the_finished_file` porównuje wynik.
Microsoft obiecuje process loopback od build 20348, ale Windows 10 od 2004 (19041) z aktualizacjami też go ma. Tam `wasapi.rs` raz
otwiera na chwilę oba rodzaje strumieni i dopiero wynik mówi, czy dźwięk programów da się rozdzielić; nieudaną próbę powtarza po 30 s.
Na starszych Windows jawnie zwracamy Unsupported dla process loopback;
nie obiecujemy wsparcia wszystkich wydań Windows 10.

EncoderCapabilities trzeba ustalać po otwarciu urządzenia: samo istnienie nazwy
NVENC/VAAPI/AMF/QSV w FFmpeg nie dowodzi dostępności sterownika. Probe obejmuje
kodek, format, rozdzielczość, import GPU i obsługę wielu sesji. Software fallback
wymaga jawnego wyboru konfiguracji. Obsługa AMF na Linuksie wymaga osobnej walidacji;
nie zakładamy jej dostępności. AV1 też podlega sprawdzeniu generacji GPU.

**AV1.** FFmpeg zapisuje AV1 w MPEG-TS jako dane bez nazwy (typ 0x06) i nie umie ich stamtąd odczytać. Od kodera do nas to wystarcza:
nasz demuxer bierze całe obrazy z czasami, a klatkę kluczową i nagłówek sekwencji rozpoznaje `av1.rs` z samych OBU, nie z flagi w TS.
W drugą stronę, do zapisu klipu i długiego nagrania, AV1 idzie jako Matroska (`mkv.rs`, wybór w `pipe.rs`); H.264 i HEVC dalej jako TS.
Drugi obraz jest zawsze w H.264, a edytor po zmianie obrazu też zapisuje H.264. Koder programowy to libaom w Windows (dołączany FFmpeg nie ma SVT-AV1) i SVT-AV1 w Linuksie.
Gdy wybrano AV1, a nic dozwolonego tu go nie koduje, `select_recording` przechodzi na H.264 i silnik mówi o tym raz (`NO_AV1`).
Próba kodera AV1 używa tych samych opcji co nagrywanie. Gdy mimo niej nagrywanie nie rusza drugi raz z rzędu, silnik próbuje od razu H.264 z tym samym źródłem.
Jeśli to działa, winny jest koder: H.264 zostaje do zmiany kodeka lub kodera albo do ponownego uruchomienia. Jeśli nie, winne jest źródło i AV1 zostaje.

## Chmura i trwałość

Konta społeczności mają osobny port `Community` (`crates/core/src/community.rs`) i adapter `crates/cloud/src/appwrite.rs`. Silnik nagrywania o nich nie wie:
odpowiedzi trafiają tylko do ustawień (`gui/account.rs`) i widoku znajomych (`gui/friends.rs`). Bez adresu serwera port nie powstaje, a bez sesji aplikacja
łączy się dopiero po kliknięciu logowania. Sesja jest w magazynie systemowym pod skrótem pary adres + projekt, a klient HTTP nie podąża za przekierowaniami,
więc nie trafi do innego serwera. Kod serwera jest w `server/`, opis w [server.md](server.md).

Bez otwarcia tych widoków łączy się tylko status (`gui/presence.rs`), i to po włączeniu przez użytkownika. Jedno zadanie w tle wysyła po kolei: sygnał co 10 minut
albo po zmianie gry (najwyżej raz na minutę) i usunięcie statusu przy wyłączeniu, schowaniu okna bez gry, wylogowaniu i końcu programu. Na to ostatnie program
czeka najwyżej 4 sekundy. Nieudanego sygnału nie ponawia przed następnym terminem.

CloudUploader jest portem dostawcy; kolejka i harmonogram są niezależne od Google.
OAuth: aplikacja typu Desktop, systemowa przeglądarka, losowy state, PKCE S256,
jednorazowy listener 127.0.0.1 z losowym portem, timeout i anulowanie. Nie umieszczamy
client secret w aplikacji; tokeny i URL sesji uploadu trafiają do keyring.
Usługę otwiera silnik w tle przez UploadSinkFactory: przy starcie i po zmianie ustawień
chmury, więc zablokowany keyring nie opóźnia nagrywania. Secret Service może być niedostępny/zablokowany — zwracamy błąd, bez zapisu tokenu
jawnym tekstem. CredentialRef/UploadSession.id to wyłącznie referencje.

Minimalny zakres to drive.file. Upload resumable: chunk 8 MiB, wielokrotność 256 KiB,
wyjątek dla ostatniego chunka. Po HTTP 308 potwierdzony offset pochodzi z Range,
a po niejednoznacznym błędzie od query_status; nie z liczby wysłanych bajtów.
Postęp oznacza potwierdzone bajty, callback jest szybki i wywoływany poza capture.

SQLite WAL utrwala job i checkpoint; migracje wersjonuje user_version.
Claim jest transakcją z lease, odnawianym w trakcie wysyłki; po awarii lease wygasa.
Retry dla błędów sieci, 429/5xx i 403 z powodem *RateLimitExceeded z jitterem i limitem
prób; brak sieci i `Retry-After` nie zużywają limitu, a przerwa trwa co najmniej tyle, ile każe serwer.
Dwa chunki bez postępu przerywają próbę.
401 odświeża token jednokrotnie, 404 wygasłej sesji rozpoczyna nową sesję.
Zadania wysyła jeden worker; max_parallel_uploads jest zarezerwowane. Plik na Drive ma prywatną
właściwość `medalcraftJob` z id zadania; zanim ponowna próba zacznie od nowa, szuka po niej gotowego pliku.
Klip jest niezmienny od enqueue; worker sprawdza rozmiar pliku przed wysłaniem,
a zmiana nazwy klipu z aktywnym uploadem jest odrzucana.
Anulowanie i usuwanie lokalnych danych są osobnymi działaniami. Chmura domyślnie
wyłączona, brak automatycznego publicznego udostępniania plików.

## Interfejs i edycja klipów

GUI działa w wątku głównym, a engine w Tokio; łączą je komendy i zdarzenia. Odtwarzacz
i miniatury dekoduje proces FFmpeg: klatki trafiają potokiem do `slint::Image`, dźwięk przez cpal.
Edycja jest zapisem parametrów obok klipu i nie zmienia oryginału. Gotowy plik powstaje
w kolejce zadań engine przy kopiowaniu, wysyłaniu albo zapisie nowego klipu; wynik leży
w `.medalcraft/renders` w folderze klipów. Zmiana w edytorze, po której sekundę nic się nie dzieje, zapisuje się jako szkic,
więc przeżywa też nagły koniec programu.

Znaczniki długiego nagrania to milisekundy od początku pliku w metadanych (`marks`; brak pola oznacza brak znaczników). W trakcie nagrania trafiają też
do notatki obok pliku roboczego, więc przeżywają awarię. Gdy nagranie dzieli się na pliki, znacznik należy do tego, który wtedy powstawał.

Klatka z klipu (`ClipEditor::frame`) przechodzi przez te same filtry co podgląd, ale w pełnym rozmiarze, i trafia do biblioteki jak zrzut ekranu.

Klip z dwoma obrazami otwiera się po identyfikatorze pliku, nie karty: `Gui::clip` znajduje plik, `Gui::card` cały klip. O tym, co kopiuje przycisk, decyduje `gui/pair.rs`.
Wycinek monitora rysuje się w osobnym oknie na zdjęciu tego monitora (`gui/region.rs`), w jego pikselach, więc skala Windows nie ma znaczenia. Zdjęcia monitorów w ustawieniach są tylko w pamięci i znikają po wyjściu z nich;
przy `test-pattern` zastępuje je wzorzec.

GIF (`capture/src/edit/gif.rs`) ma własną paletę kolorów. Jego rozmiaru nie da się przewidzieć, więc program go mierzy i w razie potrzeby zmniejsza najpierw
liczbę klatek, potem obraz. Poniżej 192×108 plik nie powstaje.

Prędkość (`ClipEdit::speed`) zmienia `setpts` i `atempo` na końcu łańcucha filtrów. Wszystkie inne czasy w edycji są czasami oryginału; długość gotowego pliku
podaje `output_ms`. Podgląd używa tych samych filtrów.

Plik z limitem rozmiaru robi `capture/src/edit/fit.rs`: z długości wychodzi bitrate, z bitrate’u rozmiar obrazu i liczba klatek. x264 koduje w dwóch
przebiegach, a za duży wynik powstaje jeszcze raz z mniejszym bitrate’em. MB to milion bajtów, bo część serwisów tak liczy. Poniżej 640×360 plik nie powstaje.
Film z dwóch obrazów liczy się tak samo. Klip bez edycji, który mieści się w limicie, jest kopiowany bez ponownego kodowania obrazu. O rozmiar pyta i zapamiętuje go `gui/fit.rs`.

**Zmniejszanie nowych klipów** (`engine/src/shrink.rs`, `capture/src/edit/shrink.rs`). Dotyczy klipów zapisanych z bufora, także obu plików pary. Nie dotyczy długich nagrań (zwykle są za długie na taki rozmiar
i służą do dalszej pracy), zrzutów, importów i klipów z edytora, dla których rozmiar wybiera się w oknie.

- Zapisany klip dostaje w metadanych `shrink: true`, więc lista oczekujących przeżywa restart. Liczy się rozmiar z ustawień w chwili pracy; wyłączenie opcji usuwa klipy z listy.
- Jeden plik naraz, od najstarszego, FFmpeg z priorytetem Idle i kodowaniem na procesorze. Praca nie zaczyna się podczas gry, długiego nagrania i innego kodowania ani przy pełnym dysku. Start gry ją przerywa, a potem zaczyna się od nowa.
- Nowy plik powstaje w `.medalcraft/smaller`, na tym samym dysku. Program dekoduje go całego i porównuje długość, liczbę i rodzaj ścieżek oraz rozmiar z limitem.
- `ClipLibrary::replace` podmienia plik jedną zmianą nazwy i tylko wtedy, gdy klip ma tę samą datę i rozmiar co przed pracą, a nowy plik jest mniejszy. Nazwa, data, znaczniki, albumy i powiązanie pary zostają.
- Klip otwarty w odtwarzaczu lub edytorze, ze szkicem, kopiowany albo wysyłany nie jest podmieniany; gotowy plik czeka. Kosz, zmiana nazwy i zapis edycji przerywają pracę. Klip z zapisaną edycją schodzi z listy, bo potrzebuje pełnej jakości.
- Błąd zostawia oryginał. Praca jest powtarzana do 3 razy co 10 minut, potem klip schodzi z listy z komunikatem. Za długi klip schodzi od razu.

**Nadpisywanie oryginału z edytora** (`engine/src/overwrite.rs`, `capture/src/edit/remake.rs`, `capture/src/library/overwrite.rs`, `gui/overwrite.rs`).

- Nowa wersja powstaje w `.medalcraft/smaller`, na tym samym dysku, z osobnymi ścieżkami dźwięku. Program dekoduje ją całą i porównuje długość i liczbę ścieżek. Do tej chwili oryginał jest nietknięty, więc błąd, brak miejsca, „Anuluj” i zamknięcie programu niczego nie zmieniają.
- `ClipLibrary::overwrite` przenosi oryginał do kosza jedną zmianą nazwy, a potem stawia nowy plik na jego miejscu. Błąd w dowolnym kroku cofa wszystko, także pierwszy plik pary, gdy nie udał się drugi. Po zaniku zasilania między tymi krokami oryginał jest w koszu.
- Windows odmawia zmiany nazwy pliku otwartego w odtwarzaczu; silnik próbuje przez 15 s, potem zgłasza błąd. Własny podgląd GUI zamyka przed poleceniem i nie otwiera klipu do końca pracy.
- Nazwa, data, gra, ulubione, albumy i para zostają. Znaczniki przesuwają się razem z obrazem. Edycja, szkic, link i plik w chmurze są zapominane. Plik innego rodzaju niż MP4 dostaje nową nazwę i nowy identyfikator.
- Zmiana początku lub prędkości jednego pliku pary przelicza `Pair::offset_ms` (`offset_after`). Gdy obrazy nie dałyby się już zestawić, praca nie zaczyna się.
- Klip w trakcie wysyłania albo przygotowywania jest odrzucany.

Kosz to przeniesienie w obrębie folderu klipów. Klip w koszu ma własny klucz `<czas w ms>~<gra>~<plik>` z własnym opisem
i miniaturą, bo jego dawną nazwę może w tym czasie dostać inny klip. Pliki `.json` są zapisywane przez plik tymczasowy.
Uszkodzony zostaje obok jako `.bad`, a opis, którego nie da się odczytać z powodu błędu dysku, nigdy nie jest nadpisywany pustym.

Polecenia do silnika nie mają limitu kolejki. Działanie na wielu klipach to jedno polecenie z listą: błąd jednego klipu nie
zatrzymuje reszty, a biblioteka jest czytana ponownie raz. Zmiany z zewnątrz silnik zauważa w ciągu 20 s (`engine/src/library.rs`),
czytając folder poza swoim zadaniem. Tak samo czyta go pierwszy raz, więc nagrywanie nie czeka na dużą bibliotekę. Gdy folder zniknie, zostaje ostatnia lista i jeden komunikat. Gdy brakuje go już przy starcie,
GUI próbuje uruchomić silnik co 10 s.
Odrzucony plik ustawień (nieznany klucz, zła wartość, błąd odczytu) wstrzymuje start: engine nie powstaje,
więc nic się nie nagrywa i nie tworzy w folderze klipów. GUI pyta, co dalej, a CLI kończy się błędem.
Tylko brak pliku oznacza ustawienia domyślne.
Na jeden plik ustawień działa jedna aplikacja okienkowa; kolejne uruchomienie pokazuje okno pierwszej i się kończy.
Zamknięte okno znika, a w zasobniku zostaje ikona. Schowane okno nie ma odtwarzacza ani tickera
i nie odświeża widoków; ostatni status engine czeka na jego powrót. Bez zasobnika zamknięcie okna kończy program.
Przy końcu pracy engine czeka na zapisywane klipy, nowe klipy z edytora i importy, najwyżej 5 minut. Bufor po nagrywaniu żyje jeszcze minutę, potem jest czyszczony.
Link do pliku w Google Drive powstaje tylko na wyraźne polecenie „Prześlij i kopiuj link”.

**Wygląd.** Model jest w `core`: `look.rs` (skórka, zapisane skórki, motywy), `color.rs` (kontrast i kolory pochodne), `season.rs` (daty i warunki ruchu). Zła wartość w `[look]` daje tylko swój domyślny odpowiednik
i komunikat; reszta pliku działa. Gdy nic nie zmieniono, sekcji `[look]` nie ma w pliku, a `gui/look.rs` niczego nie ustawia: domyślne wartości są wkompilowane w `theme.slint`, czego pilnuje test.
W ustawieniach okno pokazuje szkic (`Gui::looks`), w innych widokach to, co zapisane. Jasny tryb systemu jest czytany co 2 s i tylko przy „Jak w systemie”. Font trafia do Slinta dopiero po wybraniu.
Pliki skórek czyta `engine/src/skins.rs`. Raport ma wartości wyglądu bez nazw skórek i fontów z systemu.

Dekoracje porusza jeden `slint::Timer` w `gui/season.rs`. Warunki sprawdza ticker okna co 250 ms i od razu po wykryciu gry; zatrzymanie usuwa zegar, więc nic się nie rysuje.

## Logi i raport

Crate `logs` zbiera wpisy `tracing`. Wołający tylko wkłada wpis do ograniczonej kolejki (4096 miejsc i 256 zapasowych dla błędów);
filtr, wyciszanie powtórzeń i zapis robi osobny wątek. Wpis, który się nie zmieścił, jest policzony, a liczba trafia do pliku.
Error i panika są od razu utrwalane na dysku. Gdy folder odmawia zapisu, wpisy czekają w pamięci (do 2000 wierszy), a próba powtarza się co 20 s.

- Każde uruchomienie ma własny plik `medalcraft-<data>-<godzina>-<numer>-<część>.log`: do 4 MiB na część, 50 MiB i 40 plików razem. Najstarsze znikają pierwsze.
- Folder: `%LOCALAPPDATA%\MedalCraft\MedalCraft\data\logs` albo `~/.local/share/medalcraft/logs`. Przy innym pliku ustawień to folder `<nazwa pliku>.logs` obok niego.
- Pliki otwiera dopiero kopia, która zostaje: drugie uruchomienie, `--save-clip` i `--quit` nic nie zapisują. CLI pisze tylko na terminal, przez ten sam filtr.
- Plik `running` obok logów znika przy zwykłym końcu. Gdy został, następne uruchomienie wie, że poprzednie skończyło się paniką, wyjątkiem systemu
  albo nagle. Inna sesja logowania Windows oznacza wylogowanie lub wyłączenie komputera, a nie awarię.
- Awaria natywna w Windows zostawia kod wyjątku i moduł z przesunięciem. Program przerwany bez obsługi wyjątku (`abort`, uszkodzona sterta)
  i sygnały na Linuksie widać tylko jako nagły koniec.

**Prywatność ma dwie warstwy.** Kod nie zapisuje nazw: `medalcraft_core::label` daje klipom, grom i programom numery ważne w jednym uruchomieniu (`clip #3`).
Filtr (`logs/src/filter.rs`) czyści to, co przyszło w treści błędu: ścieżki, nazwy plików, wszystko w cudzysłowach, adresy, tokeny, konto i komputer.
Ustawienia przechodzą przez listę dozwolonych pól (`engine/src/disclosure.rs`). Nowe pole nie trafia do raportu, a test wymaga decyzji o nim.

Raport składa `runtime/src/report.rs`: opis użytkownika, `system.txt`, `ustawienia.txt`, `stan.txt` i najnowsze logi, razem do 8 MB.
Logi przechodzą przez filtr drugi raz, bo mogła je zapisać inna wersja. GUI pokazuje dokładnie to, co zapisze. „Kopiuj” daje do schowka ten sam ZIP jako plik, a gdy schowek nie przyjmuje plików, tekst bez starszych logów (`as_text`). Program nie ma kodu, który by raport wysyłał.

## Zakres testów

Testy obejmują m.in. granice GOP, potok z syntetycznym źródłem, kolejkę/lease, OAuth
state mismatch, anulowanie, resume 308 i wygaśnięcie sesji (atrapa HTTP).
Docelowy zakres: deterministyczny zegar i granice GOP, backpressure, drift audio,
restart kolejki/lease, OAuth state mismatch, timeout/anulowanie, resume 308,
wygaśnięcie sesji, utrata urządzenia i odmowa portalu. Testy sprzętowe muszą
obejmować X11, GNOME/KDE Wayland, Wine/Proton, Windows oraz GPU różnych producentów.
CI nie potwierdza działania na sprzęcie.
