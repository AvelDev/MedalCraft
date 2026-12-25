# Etap 8: zamknięta alfa

Zlecenie użytkownika z 24.12.2026: dopracować podstawy działające lokalnie (nagrywanie, zarządzanie klipami, edycja, zajęte miejsce)
i przygotować pierwszą zamkniętą alfę z dużą ilością logów, które tester może wysłać autorowi. Logi mówią o aplikacji i trochę o sprzęcie,
nigdy o plikach i danych użytkownika.

Alfa jest dla Windows. Społeczność i Google Drive nie wchodzą do niej, bo nie mają jeszcze publicznego serwera ani klucza.

## 8.1 Logi i raport

Przed tym zadaniem aplikacja pisała logi tylko na standardowe wyjście, więc w wydanej wersji nie zostawało po nich nic.

**Zakres**
- Logi w pliku, z podziałem na uruchomienia i twardym limitem miejsca. Zapis nie spowalnia nagrywania, a pełny dysk nie psuje aplikacji.
- Panika, błąd FFmpeg i nagłe zamknięcie zostawiają ślad. Po awarii następne uruchomienie proponuje raport.
- Wpisy o tym, co ważne przy szukaniu błędu: start, przechwytywanie, koder, dźwięk, bufor, zapis, edycja, biblioteka, skróty, wykrywanie, czasy i liczniki.
- Raport: plik ZIP z logami, wersją, sprzętem i wybranymi ustawieniami. Użytkownik widzi jego treść przed zapisem i sam go wysyła.
- Prywatność: wpis nie zawiera nazw plików, ścieżek, tytułów, nazw gier i programów, nazwy konta i komputera, nazw urządzeń, adresów ani tokenów.
  Chronią przed tym dwie warstwy: kod ich nie zapisuje, a filtr przed zapisem usuwa to, co przyszło w treści błędu.

**Poza zakresem:** samoczynne wysyłanie, telemetria, zrzuty pamięci.

**Gotowe, gdy**
- [x] Wydana wersja zostawia logi po zwykłym uruchomieniu, panice i zabiciu procesu.
- [x] Limit miejsca działa, także przy błędzie powtarzanym w kółko.
- [x] Test przechodzi całą drogę (nagranie, zapis, zmiana nazwy, edycja, usunięcie, błędy) na plikach z charakterystycznymi nazwami i nie znajduje ich w logach ani w raporcie.
- [ ] Raport da się przejrzeć, zapisać, pokazać w folderze i skopiować jako plik. Przeglądanie i zapis sprawdzone; „Pokaż w folderze” i „Kopiuj plik” czekają na próbę na żywo, bo otwierają okno użytkownika i zmieniają jego schowek.
- [x] Nic nie wysyła się samo.
- [x] Nagrywanie nie zużywa zauważalnie więcej procesora niż przed zmianą.

**Decyzje**
- Klip, gra i program mają w logach numer ważny w jednym uruchomieniu. Zmiana nazwy klipu zmienia plik, więc wpis łączy stary numer z nowym.
- Opis wpisany przez użytkownika przechodzi przez filtr, ale zwykłe słowa w nim zostają. Mówi o tym uwaga pod polem.
- Komunikaty bibliotek z nazwą bez cudzysłowu trzeba zamienić w kodzie, bo filtr jej nie pozna. Tak było z odłączonym mikrofonem.
- Awaria natywna zapisuje kod i przesunięcia. Funkcje i linie daje plik PDB z `symbols/`, sprawdzone na panice i na błędzie dostępu do pamięci.

**Wyniki (24.12.2026)**, wydana budowa na ukrytym pulpicie, wzorzec testowy, własna konfiguracja:
- Zwykłe zamknięcie, panika w głównym i innym wątku, błąd dostępu do pamięci, `abort` i zabity proces: log zostaje, a po każdej awarii następne uruchomienie proponuje raport. Po zwykłym zamknięciu nie proponuje.
- Folder logów bez prawa zapisu: aplikacja działa i zamyka się normalnie.
- Nagranie, klip, zrzut, zmiana nazwy, album, edycja, uszkodzony film, zablokowany plik, kosz i raport: w logach i w ZIP-ie nie ma żadnego znacznika, ścieżki, nazwy konta ani komputera.
- 1920×1080, 60 kl./s, NVENC, 4 pomiary po 45 s na przemian (100% to jeden wątek):

| | Program | FFmpeg | Pamięć programu |
| --- | --- | --- | --- |
| przed | 1,68% | 14,29% | 115 MiB |
| po | 1,70% | 13,56% | 116 MiB |

Różnice mieszczą się w rozrzucie między pomiarami.

**Ograniczenia:** `abort`, uszkodzenie sterty i sygnały na Linuksie widać tylko jako nagły koniec. Gdy folder logów odmawia zapisu, wpisów z tego uruchomienia nie ma w raporcie. Uśpienia komputera i zamknięcia systemu nie sprawdzono na żywo.

## 8.2 Dopracowane podstawy

**Zakres:** przegląd całej lokalnej drogi pod kątem błędów, utraty danych i zacięć, a potem naprawa tego, co znaleziono.
- Nagrywanie i zapis: brak miejsca, odłączony dysk, uśpienie komputera, zmiana monitora i urządzenia dźwięku, koniec FFmpeg, zamknięcie aplikacji w trakcie zapisu.
- Biblioteka: spójność z dyskiem, pliki zmienione poza aplikacją, kosz, albumy, wyszukiwanie, działania na wielu klipach, duża liczba klipów.
- Edycja: szkic nie ginie przy zamknięciu aplikacji, zapis nie niszczy oryginału, przerwany zapis nie zostawia śmieci.
- Miejsce: ile zajmują klipy, nagrania, zrzuty, kosz i pliki pomocnicze, co zajmuje najwięcej, ile zostało na dysku i na ile to wystarczy.
- Znane wady: ostatnie sekundy bez dźwięku przy bardzo obciążonym procesorze, utrata szkicu po zamknięciu programu z otwartym edytorem.

**Gotowe, gdy**
- [x] Każdy znaleziony błąd grożący utratą klipu jest naprawiony i ma test.
- [x] Obie znane wady są naprawione.
- [x] Suma miejsca w aplikacji zgadza się z sumą plików na dysku.
- [x] Próby awarii (brak miejsca, zabity proces, znikający folder) kończą się zrozumiałym komunikatem i działającą aplikacją. Brak miejsca sprawdzony tylko w testach, bez zapełniania dysku.
- [x] Kilka godzin buforowania nie zwiększa stale pamięci, uchwytów ani plików tymczasowych.

**Znalezione i naprawione (24.12.2026)**

Utrata klipu lub danych:
- Dwa klipy z tej samej sekundy dostawały tę samą nazwę. Nazwa jest teraz rezerwowana, zanim powstanie plik.
- Klip w koszu dzielił opis i miniaturę z żywym klipem o tej samej nazwie. Kosz ma własne klucze.
- Zmiana nazwy najpierw ruszała plik, a potem opis; błąd w połowie gubił opis, szkic i album.
- Opis, którego chwilowo nie dało się odczytać, był nadpisywany pustym. Uszkodzony zostaje teraz obok jako `.bad`.
- Klip i opis nie były utrwalane na dysku, a brak podfolderu `.medalcraft` blokował zapis.
- Nieudany zapis przepadał. Teraz można go ponowić przez 10 minut.
- Ostatnie sekundy bez dźwięku przy zajętym procesorze (wada z 7.1), koniec kodera dźwięku wyłączał dźwięk do końca sesji.
- Klip albo nagranie, w którym jedna ścieżka zaczynała się później niż reszta (np. mikrofon włączony w trakcie gry), nie zapisywało się wcale:
  FFmpeg nie znajdował jej na początku pliku. Brak jest teraz wypełniony ciszą.
- Dźwięk spóźniony o ponad 3 s ciął długie nagranie na dwusekundowe pliki bez dźwięku.
- Szkic ginął po zabiciu programu. Zapisuje się teraz sekundę po zmianie.
- Po uśpieniu komputera długie nagranie wypełniało całą przerwę ciszą.
- Zbyt długie nazwy gier i ścieżek, folder gry różniący się wielkością liter.
- Opróżnianie kosza stawało na pierwszym zajętym pliku. Zamknięcie programu przerywało zapis nowego klipu i import.

Zacięcia i awarie:
- FFmpeg, który zawisł przy zapisie lub edycji, blokował program bez końca.
- Działanie na wielu klipach gubiło polecenia, gdy było ich więcej niż miejsc w kolejce.
- Błąd kodera zostawał zapamiętany do końca pracy, a koder sprzętowy, który przy zajętym komputerze nie odpowiedział w 15 s, był pomijany.
- Program uruchomiony przed podłączeniem dysku z klipami nie nagrywał aż do ponownego startu.
- Nagrywanie czekało przy starcie na odczyt całej biblioteki (4000 klipów na obciążonym komputerze: 15–24 s).
- Operacje na dysku w wątku okna, powtarzany komunikat o tym samym błędzie, wolne anulowanie edycji.

Błędna informacja:
- „Klip przeniesiony do kosza.” obok błędu, „skrót zajęty” przy innych przyczynach, „brak wideo” dla pliku, którego nie ma.
- Brak folderu klipów wyglądał jak pusta biblioteka. Zmiany spoza programu były widoczne dopiero po innym działaniu.
- Widok miejsca nie pokazywał zrzutów, nagrań, plików pomocniczych, największych plików, gier ani czasu, na jaki wystarczy miejsca.
- Sprawdzanie koderów zalewało log, a zmiana okna zapisywała się dwa razy.

**Zostawione świadomie**
- Filmy dodane do folderu poza programem nie mają miniatury, tylko ikonę.
- Import i nowy klip z edytora mają przy zamykaniu 5 minut, potem są przerywane. Oryginał i szkic zostają.
- Zapis opisu, kosz i zmiana nazwy działają w zadaniu silnika. Bardzo wolny dysk może je opóźnić, ale nagrywany obraz czeka wtedy w kolejce.
- FFmpeg edycji po zabiciu programu kończy pracę sam, a jego plik znika przy następnym starcie.
- Nagranie, którego nie da się naprawić, zostaje w `.medalcraft/recordings` i liczy się do plików pomocniczych.
- W koszu nie ma zaznaczania wielu klipów.
- Zmiana folderu klipów działa po ponownym uruchomieniu.

**Wyniki (24.12.2026)**, wydana budowa na ukrytym pulpicie, wzorzec testowy z dwoma tonami, w tle gra użytkownika i kompilacje:

| Próba | Wynik |
| --- | --- |
| Skrót zaraz po starcie, 5 razy pod rząd, 2 razy tuż przed zamknięciem | Po starcie komunikat, że nie ma jeszcze czego zapisać. Potem 7 z 7 klipów, każdy da się odtworzyć i ma obie ścieżki |
| Program zabity w trakcie zapisu klipu i nagrania | FFmpeg kończy się sam w ciągu sekundy (przy obciążeniu do 25 s). Nagranie (31 s) wraca do biblioteki, a niedokończony klip nie ma docelowej nazwy i znika przy starcie po 2 minutach |
| Folder bez prawa zapisu | Powód i „Spróbuj ponownie”; po oddaniu prawa klip zapisuje się z pamięci |
| Folder znika i wraca | Komunikat, ostatnia lista zostaje, po powrocie nowe klipy się zapisują |
| Brak folderu przy starcie | Komunikat, a nagrywanie rusza samo, gdy folder się pojawi |
| Zabite wszystkie procesy FFmpeg, 2 razy | Obraz wraca od razu, dźwięk po 5 s, następny klip ma obie ścieżki |
| Brak miejsca na dysku | Tylko w testach: podstawiony FFmpeg i podstawiony odczyt wolnego miejsca |
| Edytor zamknięty zaraz po zmianie i program zabity po 2 s | Szkic jest w obu przypadkach |
| Klip zajęty przez inny program, uszkodzony film i lista albumów | Jeden zrozumiały komunikat, reszta działa, uszkodzona lista zostaje obok jako `.bad` |
| 4000 klipów | Nagrywanie rusza po 1,1 s. Podczas przewijania i odświeżania listy okno odpowiada najdłużej po 48 ms |
| Miejsce: klipy, nagranie, zrzut, kosz, plik dodany i usunięty z zewnątrz | Każda pozycja i suma (9,36 MB) zgodne z plikami na dysku |

**Długie próby** (640×360, 30 kl./s, bufor 30 s; klip co 2 min, 5 minut nagrania co pół godziny, zrzut co kwadrans, przycięcie i nowy klip w edytorze co 10 min):

| | Początek | 30 min | 60 min | 90 min | Koniec |
| --- | --- | --- | --- | --- | --- |
| 1. próba, 139 min: pamięć programu | 34 MB | 95 MB | 130 MB | 137 MB | 126 MB |
| 2. próba, 129 min, po poprawkach: pamięć programu | 35 MB | 91 MB | 105 MB | 105 MB | 101 MB |
| 2. próba: uchwyty | 566 | 541 | 540 | 538 | 546 |
| 2. próba: procesy FFmpeg i ich pamięć | sprawdzanie koderów | 3, 72 MB | 3, 71 MB | 3, 72 MB | 3, 72 MB |

- Pamięć rośnie, dopóki przybywa miniatur w widokach, a po około godzinie stoi. Procesor: 1,6 s na minutę, czyli 2,7% jednego wątku.
- Pliki tymczasowe na końcu: 0. Przybywały tylko klipy z opisem i miniaturą. Obie próby zakończyły się zwykłym zamknięciem w pół sekundy.
- Druga próba jest z budowy sprzed trzech ostatnich poprawek (cisza przed spóźnioną ścieżką, czekanie nagrania na dźwięk, odczyt biblioteki).
- Wzorzec testowy liczy klatki zamiast czasu, więc gdy komputer był przeciążony, jego obraz spóźnił się o kilka minut względem dźwięku i 4 klipy z 1. próby
  nie mają pełnego dźwięku. Prawdziwe źródła biorą czas z zegara.

**Nie sprawdzono na żywo:** uśpienia, zmiany monitora i rozdzielczości, odłączenia urządzenia dźwięku i resetu sterownika. Zmieniają one ustawienia
komputera, więc sprawdzają je testy z podstawionymi zdarzeniami.

## 8.3 Wydanie alfa

**Zakres**
- Wersja `0.1.0-alpha.1` w programie, instalatorze, logach i raporcie.
- Bez makiet społeczności, logowania i Google Drive w interfejsie alfy. Kod zostaje.
- Instalator i paczka przenośna, sumy kontrolne, próba instalacji, aktualizacji i odinstalowania.
- Krótka instrukcja dla testera: instalacja, pierwszy klip, co sprawdzić, jak wysłać raport, co raport zawiera, znane ograniczenia.

**Gotowe, gdy**
- [x] Paczki powstają jednym poleceniem i przechodzą próbę dymną na czystym profilu. Dotyczy Windows, na osobnych ustawieniach i bibliotece, a nie na nowym koncie systemu.
- [x] W alfie nie widać funkcji, które nie działają bez serwera.
- [ ] Tester instaluje program i wysyła raport, mając tylko instrukcję.
- [ ] Użytkownik sprawdził alfę na swoim komputerze i zgodził się ją rozdać.

**Decyzje**
- Paczki powstają bez funkcji `cloud`. Bez niej interfejs nie pokazuje społeczności, kont, znajomych, Google Drive ani linków, także gdy włącza je
  stary plik ustawień. Wartości w pliku zostają, więc późniejsza wersja z serwerem je odczyta.
- Pole numeryczne wersji w Windows to `0.1.0.0`, a tekstowe `0.1.0-alpha.1`. Instalator podmienia pliki zawsze, bez porównywania wersji.
- Każde wydanie ma własny folder w `dist/`, z instrukcją, sumami i `symbols/`.

**Znaleziony błąd:** automatyczne sprzątanie nie ruszało, gdy stary plik ustawień włączał Google Drive, a budowa go nie zawiera. Naprawiony, z testem.

**Wyniki (25.12.2026)**, niewidoczny pulpit, wzorzec testowy, dźwięk wyciszony. Próby, w których instalator zastępuje inną wersję, szły na budowie z `-Test`:

| Próba | Wynik |
| --- | --- |
| Instalacja bez okna, gotowy instalator wydania | Kod 0, program sam się nie uruchamia, pliki takie same jak w ZIP-ie |
| Klip, przycięcie, zapis jako nowy klip | Pliki da się odtworzyć, dźwięk jest w obu ścieżkach i w miksie |
| Raport | Wersja `0.1.0-alpha.1`, bez nazwy konta, komputera, klipów, folderów, serwera i programów |
| Ustawienia ze społecznością i Google Drive włączonymi w starej wersji | Program startuje, nic z tego nie widać, wartości w pliku zostają po zapisie |
| alpha.1 → alpha.2 w trakcie długiego nagrania | 5 s, nagranie zapisane, program wraca do zasobnika, ustawienia i klipy bez zmian |
| alpha.2 → 0.1.0 przy działającym programie | Ustawienia i klipy bez zmian |
| 0.1.0 z 23.12 → alpha.1 | Pliki podmienione, ustawienia i klipy bez zmian. Starego programu nie uruchamiano, bo nie znał jeszcze wyciszenia prób |
| Odinstalowanie przy działającym programie | Program kończy się sam; znika folder, wpis i skrót, zostają klipy i ustawienia |
| Wersja przenośna, okno 960×620 | Działa, nic nie zostawia w systemie |
| Ekrany | Główna, biblioteka z menu, odtwarzacz, edytor, wszystkie ustawienia, zasobnik i pierwszy krok startowy bez śladu serwera i zmyślonych danych |

Pierwszy krok startowy obejrzano w budowie deweloperskiej z innym folderem domyślnym.

**Nie sprawdzono**
- Linuksa: Docker był wyłączony, więc nie ma AppImage alfy, a kod z nowych funkcji (skrót znacznika) nie był tam kompilowany.
- Okna SmartScreen, instalacji klikanej w oknie, nowego konta Windows, komputera bez karty z koderem.
- „Kopiuj plik” i „Pokaż w folderze”, bo zmieniają schowek i otwierają okno użytkownika.
- Rzeczy z listy dla testera w [instrukcji](../alfa.md): prawdziwe gry, Discord, mikrofon włączany w trakcie gry, słuchawki, uśpienie, monitory.

## 8.4 Nagrywanie gry i nakładka

**Stan:** w alpha.1 użytkownik zobaczył „wykryto grę”, a w klipie był cały monitor. Domyślnym źródłem był monitor, więc taki był zapis w pliku ustawień.

**Gotowe, gdy**
- [x] Bez zmiany ustawień nagrywa się okno wykrytej gry, także z plikiem ustawień z alpha.1.
- [x] Obraz ma kształt okna gry, bez czarnych pasów.
- [x] Nakładka podaje nazwę gry i skrót, nie zabiera fokusu i jest wyłączona z przechwytywania.
- [ ] Użytkownik sprawdził to w prawdziwej grze.

**Decyzje**
- `target = "display"` z alpha.1 czyta się jako okno gry, a świadomy wybór monitora zapisuje się jako `"monitor"`.
- Nowy rozmiar okna zaczyna bufor od nowa, gdy zmienia się format obrazu. W trakcie długiego nagrania czeka na jego koniec.
- Bez wchodzenia do procesu gry nakładki może nie być widać na wyłącznym pełnym ekranie.

**Wyniki (25.12.2026)**, `scripts/trial-game.ps1`, budowa debug, Windows 11, NVENC, ekran 3440×1440 ze skalą 125%, bez dźwięku:

| Próba | Wynik |
| --- | --- |
| Wykrycie programu udającego grę i karta na ekranie | 2,6 s od startu |
| Start nagrywania | 3,4 s, `gfxcapture(window)`, choć plik ustawień miał `display` |
| Klip | 640×480 jak okno, na początku i na końcu sam kolor gry |
| Zrzut | 640×480, sam kolor gry |
| Okno nakładki | `WDA_EXCLUDEFROMCAPTURE`, nie jest oknem na wierzchu z fokusem |
| Koniec gry | Nagrywanie się skończyło |

## 8.5 Języki

**Stan:** cały interfejs był po polsku, z tekstami wpisanymi w kod.

**Gotowe, gdy**
- [x] Angielski jest źródłem i językiem domyślnym, także ze starym plikiem ustawień. Polski jest pełny.
- [x] 22 języki do wyboru w Ustawienia → Aplikacja i w pierwszym kroku po instalacji.
- [x] Zmiana działa od razu w oknie, zasobniku i następnych powiadomieniach.
- [ ] Karta nakładki w nowym języku zobaczona na ekranie po zmianie w trakcie pracy (kod czyta język przy każdej karcie).
- [x] Brak tłumaczenia i nieznany kod języka dają angielski.
- [x] Arabski, tajski, chiński, japoński, koreański, grecki, cyrylica i wietnamski mają wszystkie znaki w oknie i na karcie nakładki.
- [ ] Tłumaczenia przeczytały osoby, dla których to język ojczysty.
- [ ] Pozostałe języki są pełne: mają 426 z 990 tekstów.

**Decyzje**
- Pliki gettext `.po` w `apps/desktop/lang`, wspólne dla Slinta i Rusta, wbudowane w exe. Slint nie ma liczby mnogiej w tłumaczeniach wbudowanych, więc odmienia ją kod w Ruście.
- Logi, CLI, nazwy plików i raport zostają bez zmian.
- Terminy i źródła: [tlumaczenia.md](../tlumaczenia.md).
- Slint daje dla wszystkich znaków chińskich jedną czcionkę systemu i nie wie, jaki to język. Kolejność czcionek ustawia więc program (`unstable-fontique-012`, dlatego Slint jest przypięty do 1.19).

**Ograniczenia**
- Slint nie odwraca układu okna. Po arabsku litery łączą się, a kolejność słów jest dobra, też z nazwą gry w środku, ale tekst stoi przy lewej krawędzi, a menu jest po lewej.
- Powiadomienia już pokazane zostają w poprzednim języku. Jednostki (MB, GB) i nazwy klawiszy są wszędzie takie same.

**Wyniki (25.12.2026)**, budowa debug, Windows 11, obraz testowy, bez dźwięku:

| Próba | Wynik |
| --- | --- |
| Wybór kolejno 22 języków w jednym uruchomieniu | Okno zmienia się od razu, kod trafia do pliku ustawień |
| Menu zasobnika po zmianie: niemiecki, polski, arabski, w trakcie nagrywania | Od razu w nowym języku |
| Nagranie, zapis klipu i biblioteka po niemiecku, polsku i arabsku | Działa; daty, liczba klipów i przecinek według języka |
| Dwa klipy zapisane po zmianie języka w trakcie nagrywania: polski, rosyjski | Powiadomienie w nowym języku |
| Ustawienia po niemiecku, rosyjsku, japońsku, arabsku, koreańsku i grecku | Nic nie jest obcięte |
| Pierwsze kroki po niemiecku i rosyjsku w najmniejszym oknie | Mieszczą się |
| 80 kart nakładki w 20 językach | Wszystkie znaki są, najdłuższa ma 418 px przy skali 100% |
| `scripts/trial-game.ps1` na wydaniu z paczki alpha.3, po angielsku | Karta po 2,1 s, nagrywanie po 3,1 s, klip i zrzut 640×480 tylko z grą, koniec razem z grą |

Nie sprawdzono: karty nakładki na ekranie w trakcie prawdziwej gry po zmianie języka, Linuksa, widoków konta, znajomych i społeczności w innych językach.
