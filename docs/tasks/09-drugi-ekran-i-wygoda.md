# Etap 9: drugi ekran, kopiowanie, osobny dźwięk programów

Zlecone przez użytkownika 25.12.2026. Taski idą po kolei, każdy przez osobnego agenta, na branchu od poprzedniego.

## Zasady wspólne

- Nowe teksty w interfejsie mają tłumaczenia według [tlumaczenia.md](../tlumaczenia.md); angielski jest domyślny.
- Nowe pola w ustawieniach i metadanych mają wartości domyślne: stare pliki ustawień i stare klipy działają bez zmian.
- Każdy task dopisuje swoje zmiany do niewydanego wpisu [listy zmian](../development.md#lista-zmian).
- Bez drugiego obrazu i bez nowych opcji aplikacja nie zużywa więcej niż dotąd.

## 9.1 Drugi ekran

Jeden skrót zapisuje grę i drugi obraz z tej samej chwili.

**Decyzje użytkownika**

- Oba obrazy są zapisywane osobno i zsynchronizowane.
- Drugim obrazem może być cały monitor, okno jednego programu albo wycinek monitora. Każda gra może mieć własny wybór.
- Domyślnie to dwa oddzielne klipy. W bibliotece jest jedna karta, a w niej dwa klipy, między którymi się przełącza.
- „Kopiuj klip” na karcie w bibliotece wkleja dwa pliki naraz. W widoku klipu i w edytorze kopiuje tylko obraz, który właśnie widać; przełącznik „Gra / Drugi ekran” jest tam u góry. To samo robi `Ctrl+C`.
- Komunikat mówi, co trafiło do schowka. „Oba pliki”, „tylko gra”, „tylko drugi ekran” i film z dwóch obrazów są osobnymi pozycjami w menu.
- Usunięcie karty usuwa oba pliki.
- Klip z drugiego ekranu ma te same ścieżki dźwięku co klip z gry.
- F8 zapisuje to, co ustawiono jako domyślne. Skróty „tylko gra” i „tylko drugi ekran” są dodatkowe i na początku puste.

**Do zrobienia**

- [x] Ustawienia: źródło drugiego obrazu (wyłączony, monitor, okno programu, wycinek), monitor wybierany z podglądem, jakość i FPS osobne od gry (domyślnie do 1080p, 30 FPS), co zapisuje główny skrót. Domyślnie wyłączone.
- [x] Wyjątki dla gier: własne źródło drugiego obrazu albo jego brak.
- [x] Drugi strumień wideo z własnym procesem, własnym buforem i wspólnym zegarem sesji. Awaria drugiego obrazu nie przerywa nagrywania gry.
- [x] Zapis pary: te same granice czasu, dźwięk w obu plikach, powiązanie w metadanych. Gdy drugi plik się nie zapisze, klip z gry zostaje, a aplikacja o tym mówi.
- [x] Długie nagranie i znaczniki działają dla obu obrazów.
- [x] Biblioteka: jedna karta, przełącznik „Gra / Drugi ekran” w odtwarzaczu i edytorze z zachowaniem chwili. Kosz, przywracanie, ulubione, albumy i limit miejsca traktują parę jako całość.
- [ ] Kopiowanie: z karty oba pliki (domyślnie), z odtwarzacza i edytora ten, który widać; do tego jawny wybór: oba, tylko gra, tylko drugi ekran albo jeden film z układem: mały obraz w rogu, obok siebie, jeden nad drugim.
- [ ] Przypadki brzegowe: odłączony monitor, zamknięte lub zminimalizowane okno programu, gra na tym samym monitorze co drugi obraz, inny DPI, ujemne współrzędne, brak drugiego monitora, klip krótszy, bo drugi obraz zaczął się później.
- [x] Prywatność: ustawienia mówią wprost, że nagrywa się wszystko, co widać na wybranym ekranie.
- [ ] Linux: to, czego nie da się tam zrobić, jest ukryte albo opisane; nic nie udaje, że działa.

**Próby, które czekają** (pokazują okna i używają karty graficznej, więc tylko za zgodą osoby przy komputerze):

- [ ] `python scripts/trial-second-screen.py --yes`, około 5 minut: czas i długość plików z dwóch prawdziwych monitorów dla wycinka, całego monitora i okna, zamknięcie i powrót okna, kopiowanie z karty, odtwarzacza i edytora, film z dwóch obrazów, wygląd po polsku, rosyjsku i niemiecku.
- [ ] Ręcznie: odłączony monitor, gra na całym wybranym monitorze, monitory o różnym skalowaniu, podgląd prawdziwych monitorów w ustawieniach, karty AMD i Intel, Linux.

**Gotowe, gdy** próba na wzorcu testowym i na dwóch prawdziwych monitorach daje dwa pliki tej samej długości, których obrazy nie różnią się w czasie o więcej niż jedną klatkę drugiego obrazu.

**Wyniki (25.12.2026)**

| Próba | Długość gry i drugiego ekranu | Różnica czasu obrazów |
| --- | --- | --- |
| Wzorzec testowy, klip | po 4,01 s | od 16 do 32 ms w kolejnych przebiegach, średnia 9–16 ms |
| Wzorzec testowy, długie nagranie | po 5,90 s | od 16 do 32 ms, średnia 9–17 ms |
| Prawdziwe monitory, wycinek | po 6,62 s | 6 ms |
| Prawdziwe monitory, cały monitor | po 6,57 s | 15 ms |
| Prawdziwe monitory, okno programu | po 6,52 s | 7 ms |

Jedna klatka drugiego obrazu to 33 ms. Prawdziwe monitory mierzyła wcześniejsza wersja próby (3440×1440 i 1920×1080 z ujemnym położeniem, NVENC); skrypt z listy powyżej ją powtarza i nie był jeszcze uruchomiony w całości.

- Zamknięcie okna drugiego programu daje komunikat, gra nagrywa się dalej, a po powrocie okna drugi obraz wraca sam.
- W oknie programu na wzorcu testowym: jedna karta „Dwa ekrany”, przełącznik i klawisz V, wspólne przycięcie, rysowanie wycinka, z karty kopiują się dwa pliki, a z odtwarzacza ten, który widać. Film z dwóch obrazów i kopiowanie z edytora są sprawdzone testami, ale nie do końca w oknie.
- Drugi ekran bez zmian w edytorze ma zmienną liczbę klatek; po edycji, zmniejszeniu i w filmie jest stała.

## 9.2 Kopiowanie z limitem

- [x] Limit 20 MB obok 10, 25 i 50 oraz własna wartość.
- [x] Kliknięcie „Kopiuj klip” od razu pyta o rozmiar. Pole „Zapamiętaj i nie pytaj” zapisuje wybór; następne kopiowanie idzie bez pytania.
- [x] Zapamiętany wybór można zmienić i cofnąć w ustawieniach. Inny rozmiar da się wybrać jednorazowo z menu klipu.
- [x] Automatyczne zmniejszanie nowych klipów do rozmiaru z ustawień, domyślnie wyłączone. Działa w tle i nie w trakcie gry, jeśli mogłoby ją spowolnić. Oryginał znika dopiero po sprawdzeniu gotowego pliku; ustawienia mówią, że jakości nie da się odzyskać.
- [x] Klip z dwóch ekranów: limit dotyczy każdego pliku.

**Decyzje w trakcie** (łatwe do zmiany)

- Zmniejszane są tylko klipy zapisane z bufora, oba pliki pary. Długie nagrania, importy, zrzuty i klipy z edytora nie.
- Domyślnie praca czeka także na koniec długiego nagrania. Włączenie jej podczas gry jest osobnym przełącznikiem.
- GIF ma te same rozmiary, ale bez „Bez limitu”: jego obraz dobiera się do limitu.
- Link z Google Drive działa jak dotąd i nie pyta o rozmiar.

**Próby, które czekają** (za zgodą osoby przy komputerze, nigdy podczas gry):

- [ ] `python scripts/trial-second-screen.py --yes --part sizes`, około 2 minut: pytanie o rozmiar, zapamiętany limit i zmniejszanie w uruchomionym programie.
- [ ] Ręcznie: wklejenie dwóch plików z limitem na Discordzie, czytnik ekranu w oknie z rozmiarem, zmniejszanie podczas prawdziwej gry i jego wpływ na FPS.

**Wyniki (25.12.2026)**

Prawdziwe pliki z FFmpeg, kodowanie na procesorze, bez otwierania okien. Rozmiary w bajtach.

- Zmniejszanie klipu 1280×720, 14 s, 3 ścieżki: 120 966 906 → 2 690 801 (limit 3 MB), 9 045 319 (10 MB), 18 985 238 (20 MB). Za każdym razem 14 000 ms i 3 ścieżki. Limit 1 MB: odmowa jako za długi, oryginał bez zmian.
- Zmniejszanie pary przez silnik, limit 1 MB: oba pliki 31 432 935 → 951 103, 6000 ms i 2 ścieżki w każdym, nadal jeden klip w bibliotece.
- Film z dwóch obrazów, 8 s, limit 1 MB: mały obraz w rogu 918 305, obok siebie 935 867, jeden nad drugim 916 787.
- Uszkodzony gotowy plik, krótszy, bez ścieżki, za duży albo nie mniejszy od oryginału nie zajmuje jego miejsca. Sprawdzone też: błąd zapisu, pełny dysk, zmiana klipu w trakcie, otwarty, wysyłany i wyrzucony klip, start gry i restart.
- Okno z rozmiarem, jego klawisze, ustawienia i karty narysowane tylko w pamięci, po angielsku, polsku i niemiecku.

Nie sprawdzono w uruchomionym programie; czekają na to próby wyżej.

## 9.3 Osobny dźwięk każdego programu

- [x] Gra, rozmowa, mikrofon, muzyka i każda przeglądarka na osobnej ścieżce; dwie przeglądarki to dwie ścieżki. Pozostałe programy też osobno, z rozsądnym limitem liczby ścieżek i ścieżką „Inne” na resztę.
- [x] Ten sam dźwięk nie trafia na dwie ścieżki. Program włączony w trakcie gry dostaje ścieżkę bez przerywania nagrania. Ciche ścieżki nie trafiają do klipu.
- [x] Ikony i nazwy prawdziwych programów w edytorze, odtwarzaczu i ustawieniach, także gdy program jest już odinstalowany.
- [x] Dwa poziomy widoku (decyzja użytkownika). Domyślnie skrót: krótkie nazwy z ikoną prawdziwego programu, na przykład „Gra”, „Rozmowa” z ikoną Discorda, „Przeglądarka #1” z ikoną Chrome, „Przeglądarka #2” z ikoną Edge, „Muzyka” z ikoną Spotify. Po rozwinięciu widać wszystkie programy, a każdy ma własną głośność, wyciszenie i „tylko ta ścieżka”.
- [x] Wybór w ustawieniach: co osobno, co razem, co pominąć.
- [x] Stare klipy ze ścieżkami „Gra”, „Rozmowa” i „Mikrofon” działają jak dotąd.

**Decyzje w trakcie** (łatwe do zmiany)

- Domyślnie włączone przy „Cały system”, także ze starymi ustawieniami, bo ta opcja i tak nagrywa wszystkie programy. „Tylko gra”, „Wyłączony” i rozmowa „Razem z grą” działają bez zmian.
- 11 ścieżek własnych i jedna wspólna „Inne”. Windows nie umie rozdzielić dwóch grających programów, z których jeden uruchomił drugi: mają wspólną ścieżkę, a aplikacja je wymienia.
- Z klipu ze ścieżkami programów znika też mikrofon, który milczał przez cały klip.
- Zmiana dźwięku w odtwarzaczu zapisuje się przy klipie jak edycja, więc taki klip nie jest już zmniejszany w tle. Klip z linkiem zmienia się tylko w edytorze.
- „Zapisz jako nowy klip” z więcej niż 8 ścieżek pyta o grupy, a nie o każdy program.
- Po wyłączeniu osobnych ścieżek nagrywają się w jednej ścieżce także programy z wyborem „Wyłączone”.
- Na Linuksie i starszym Windows zostaje podział na grę i rozmowę, a ustawienia mówią dlaczego.

**Próby, które czekają** (za zgodą osoby przy komputerze, nigdy podczas gry):

- [ ] `target\debug\examples\trial_programs.exe --yes`, około 30 sekund, bez okien: trzy bardzo ciche tony z trzech programów i sprawdzenie, czy każdy jest o czasie na jednej ścieżce. Budowanie: [development.md](../development.md).
- [ ] Ręcznie: prawdziwa gra z Discordem, Spotify, Chrome i Edge naraz; klip, w którym żaden dźwięk nie jest podwójny ani zgubiony; ikony i nazwy tych programów; program włączony w trakcie; wpływ na FPS i pamięć.
- [ ] Ręcznie: czytnik ekranu na obu listach, starszy Windows, Linux.

**Wyniki (25.12.2026)**

Bez nagrywania prawdziwego dźwięku i bez otwierania okien: zmyślone programy i procesy, prawdziwe pliki z FFmpeg, okno rysowane w pamięci.

- Programy pojawiają się, kończą i wracają w dokładnie znanych próbkach, a suma ścieżek równa się całości z błędem poniżej 0,00001.
- Sprawdzone drzewa procesów: przeglądarka otwarta z Discorda, gra z programu startowego, wiele procesów jednego programu, numer PID użyty ponownie, okno Edge w obcym programie.
- Podgląd 13 ścieżek brzmi jak gotowy plik: różnica jest o ponad 20 dB cichsza od dźwięku, z głośnościami, wyciszeniem, fragmentami i dwiema ścieżkami z całości.
- Nazwa i rodzaj programu wracają z prawdziwych plików po edycji, kopii i imporcie; stare klipy z „Gra”, „Rozmowa”, „Mikrofon” działają jak dotąd.
- Obciążenie: 60 s dźwięku na 12 ścieżkach (8 głośnych) to 7,8 s pracy procesora w jednym procesie FFmpeg, około 13% jednego rdzenia. Osiem osobnych procesów potrzebowałoby około 6,8 s, ale osiem razy tyle pamięci. Pamięci nie zmierzono.

## 9.4 Ikony gier

- [x] Widok gier, filtry, karty klipów i lista gier w ustawieniach pokazują ikonę i nazwę gry.
- [x] Ikona pochodzi z pliku exe albo z lokalnych plików sklepu, bez pobierania z sieci, i jest zapamiętywana. Bez ikony jest czytelny zastępnik.

**Decyzje w trakcie** (łatwe do zmiany)

- Ikona należy do nazwy gry, nie do pliku. Gra, której sklep zmieni nazwę, jest nową grą z własną ikoną; zmiana tytułu klipu niczego nie zmienia.
- Ikona ze sklepu ma pierwszeństwo przed ikoną z exe, bo exe często ma obrazek silnika. Pierwsza dobra (od 48 px) zostaje na zawsze.
- Java, Electron, Python i podobne nie dają swojej ikony: gra ma wtedy ikonę ze sklepu, Minecraft własną, a reszta kafelek z literą.
- Gry ze starszych klipów są szukane raz. Nieznaleziona dostaje ikonę, gdy znów zostanie uruchomiona.
- Karta klipu ma osobny wiersz z grą i jest o 22 px wyższa.
- Listy programów do wyboru i programów głosowych oraz nakładka w grze są bez ikon gier.

**Próby, które czekają** (za zgodą osoby przy komputerze):

- [ ] Ręcznie: prawdziwe gry ze Steam, Epic, GOG, Xbox, Ubisoft, EA, Battle.net i Riot, Minecraft Java, gra bez sklepu; ikony gier ze starszych klipów po pierwszym uruchomieniu.
- [ ] Ręcznie: czytnik ekranu na kartach, liście i w filtrze; przewijanie dużej biblioteki na prawdziwym ekranie.
- [ ] Linux: Steam z ikonami w `hicolor`, gry przez Wine i Proton.

**Wyniki (26.12.2026)**

Bez uruchamiania aplikacji i gier: zmyślone sklepy, pliki i ikony, okno rysowane w pamięci.

- Sprawdzone: kolejność źródeł, stały klucz mimo innej ścieżki, dwie gry z takim samym exe, przeniesiony folder biblioteki, jednorazowe szukanie dla starszych klipów, uszkodzone i za duże pliki ICO, PNG, JPG i PE.
- Obejrzane: karty, lista, filtr, menu nagrywania, klip, Gry, Magazyn i Drugi ekran po angielsku, polsku i japońsku w skali 100, 150 i 200%, z ikonami i bez.
- 6000 klipów z sześcioma grami: 4 obrazy w pamięci, odczyt ikon około 8 ms, w programie poza wątkiem okna, 6000 pytań o ikonę około 45 ms. Klatka trwa tyle samo co przy 12 klipach (103 i 102 ms). To wersja debug rysowana procesorem, więc liczy się porównanie, a nie sama wartość.

## 9.5 Własna długość klipu

- [x] Dowolna długość obok gotowych wartości, z jasnym zakresem i sprawdzaniem wpisu.
- [x] Bufor sam wystarcza na wybraną długość, a ustawienia pokazują, ile pamięci to zajmie.

**Decyzje w trakcie** (łatwe do zmiany)

- Własna długość to minuty i sekundy, od 5 s do 20 min. Klip czeka w pamięci, więc na więcej jest długie nagranie, które idzie prosto na dysk. Plik ustawień przyjmuje od 1 s do 60 min.
- Dawny „Bufor” to teraz „Trzymaj w pamięci”: najmniej tyle zostaje w pamięci, a dłuższy klip sam to wydłuża. Można wybrać „Tyle, ile klip”.
- Ostatnie chwile dostają najwyżej 1/3 pamięci komputera. Ostrzeżenie jest od 1/8, a zmiany, która się nie mieści, nie da się zapisać.
- Domyślne `max_bytes` (256 i 128 MiB) znaczy „tyle, ile trzeba”. Dotąd ucinało po cichu klipy dłuższe niż około 2 minuty. Własny limit z pliku zostaje, dopóki ktoś nie wybierze więcej, niż się w nim mieści.
- Jeden klip innej długości zapisuje strzałka obok „Zapisz klip”. W zasobniku tego wyboru nie ma.
- Plik ustawień z klipem dłuższym niż `replay.duration_seconds` nie wczyta się w wersjach do 0.1.0-alpha.3.

**Próby, które czekają** (za zgodą osoby przy komputerze):

- [ ] Ręcznie: zmiana długości podczas prawdziwej gry, z drugim ekranem i osobnym dźwiękiem programów; klip kilkunastominutowy.
- [ ] Ręcznie: pamięć programu w Menedżerze zadań przy klipie 5 i 10 min, porównana z podaną w ustawieniach.
- [ ] Ręcznie: czytnik ekranu na polach minut i sekund i na menu obok „Zapisz klip”; napis nakładki z długością w grze.

**Wyniki (26.12.2026)**

Bez uruchamiania aplikacji, skrótów, ekranu, dźwięku i karty graficznej: obraz testowy, koder na procesorze, okno rysowane w pamięci.

- Prawdziwy FFmpeg, dwa obrazy, długość zmieniona z 6 s w trakcie nagrywania: przy 12 s oba pliki mają 12,01 s, przy 245 s oba mają 245,5 s. Czekanie było krótsze o to, co już było w pamięci (6,0 i 239,5 s), nagranie się nie przerwało.
- Bufor z limitem policzonym dla 20 minut trzyma całe 20 minut także wtedy, gdy koder stale daje półtora raza więcej, niż mu kazano.
- Domyślne ustawienia (2 min, 16 Mb/s, do 12 ścieżek) to około 268 MB. To wynik obliczeń, nie pomiar pamięci programu.
- Obejrzane: ustawienia z własną długością, błędem i ostrzeżeniem po angielsku, polsku, niemiecku, japońsku i arabsku oraz menu przy najmniejszym oknie. W najwęższym oknie z długą nazwą gry, długim skrótem i trwającym nagraniem nazwa i skrót kurczą się do wielokropka.

## 9.6 Wygląd

- [x] Tryb jasny, ciemny albo jak w systemie; gotowe palety, własny kolor akcentu, a w zaawansowanych osobno tło, panele i tekst. Nieczytelne zestawienie daje ostrzeżenie.
- [x] Font wbudowany albo z systemu i jego rozmiar, bez utraty znaków żadnego z 22 języków.
- [x] Szerokość paska bocznego, grubość pasków odtwarzania i osi czasu, zaokrąglenie rogów, gęstość układu, zestaw ikon.
- [x] Podgląd od razu i bez restartu. Własne skórki: zapis, eksport, import z pliku sprawdzany jak obce dane, powrót do domyślnych.
- [x] Motywy okolicznościowe, na przykład zimowy. Aplikacja je proponuje, a włącza sama dopiero, gdy użytkownik na to pozwoli. Animacje da się wyłączyć; stoją podczas gry i gdy okna nie widać.

**Decyzje w trakcie** (łatwe do zmiany)

- „Grubość paska” to osobno: szerokość paska bocznego, grubość paska odtwarzania i innych suwaków oraz wysokość osi czasu.
- Karta nad grą zostaje ciemna przy każdej skórce, bo leży na dowolnym obrazie. Menu ikony przy zegarze rysuje Windows.
- Zapisane skórki trafiają do pliku od razu, a „Użyj” zmienia tylko szkic do zapisania, jak reszta ustawień.
- Fonty dodane do pakietu: Atkinson Hyperlegible Next, Nunito i JetBrains Mono (razem 579 KB, OFL). Wszystkie zestawy ikon powstają z tych samych plików Lucide.
- Motyw przyjęty z propozycji znika z końcem sezonu, wybrany ręcznie zostaje do zmiany. Jesienią program proponuje tylko Halloween.
- Dekoracje stoją też podczas nagrywania w tle, więc w trybie „Zawsze” nigdy się nie ruszają.
- W edytorze zniknęło słowo „fioletowe” przy uchwytach, bo mogą mieć inny kolor. Dawna strona „Aplikacja” ma nową ikonę.

**Próby, które czekają** (za zgodą osoby przy komputerze):

- [ ] Ręcznie w uruchomionym programie: zmiana trybu Windows na jasny i z powrotem przy „Jak w systemie”, wyłączenie „Efektów animacji”, `Ctrl+Shift+F12`, „Przywróć domyślny wygląd” w menu ikony, `--default-look`, okna eksportu i importu.
- [ ] Ręcznie: motyw zimowy przed startem gry i w trakcie; dekoracje mają stanąć od razu, a użycie procesora przez okno spaść do zera.
- [ ] Ręcznie: czytnik ekranu na stronie „Wygląd”, fonty z systemu z nietypowymi odmianami, Linux (tam dekoracje na razie stoją, bo program nie wie, czy okno jest na wierzchu).

**Wyniki (26.12.2026)**

Bez uruchamiania programu i bez otwierania okien: widoki rysowane w pamięci, zmyślone dane.

- Domyślny wygląd: ze 159 obrazów (53 widoki po angielsku, polsku i japońsku) 119 jest takich samych co do piksela. Pozostałe 40 różni się tylko nowym wierszem „Wygląd” w menu ustawień, skróconym zdaniem w edytorze i słowem „Background”, które ma teraz tłumaczenie także po japońsku.
- Obejrzane: ciemny i jasny, 6 z 8 palet (bez Różu i Północy), 5 motywów, największy i najmniejszy tekst, najgrubsze i najcieńsze paski, także po polsku, niemiecku, arabsku i japońsku.
- Każda gotowa paleta ma w obu trybach kontrast tekstu co najmniej 12:1.
- Ruch: z ruszającą się dekoracją okno rysowało się w próbie od 3 do 14 razy na sekundę (zegar tyka co 80 ms). Po zatrzymaniu z każdego z 8 powodów nie ma zegara i nie powstaje ani jeden obraz. Jeden obraz motywu to 34–37 ms procesora w wersji roboczej (bez optymalizacji), bez motywu 0,2 ms; wersji wydaniowej nie zmierzono.
- Testy: 105 programu z oknem, 421 całego projektu i 22 chmury, bez błędów; `fmt` i `clippy` bez uwag. Pominięte: karta nad grą, rejestracja skrótów, zamykanie innych kopii, WASAPI, rozmowy głosowe, próba mikrofonu, pojedyncza instancja i autostart. Uwaga: `engine_e2e` i `second_e2e` z `crates/runtime/tests` na kilkanaście sekund rejestrują w systemie prawdziwe skróty, a `--skip e2e` ich nie pomija, bo sprawdza nazwy testów, nie plików.

## 9.7 Lista zmian w aplikacji

- [x] Pozycja „Co nowego” w menu bocznym, nad ustawieniami, z oznaczeniem po aktualizacji, które znika po przeczytaniu.
- [x] Wersje od pierwszej, każda z krótkimi grupami: dodane, zmienione, naprawione. Jedno źródło treści, test pilnuje, że bieżąca wersja ma wpis.
- [x] Treść krótka i dla gracza, nie dla programisty; tłumaczenia według zasad projektu.

**Decyzje w trakcie** (łatwe do zmiany)

- Źródłem jest lista w `releases.rs`, a `CHANGELOG.md` powstaje z niej po polsku. Dawny, dłuższy opis zmian jest w historii git.
- Zmiany jeszcze niewydane nie pokazują się w programie. Trafiają na stronę dopiero razem z podbiciem wersji.
- Ślad przeczytania to osobny plik, a nie pole ustawień, żeby dało się wrócić do starszej wersji.
- Osoba z ustawieniami lub biblioteką, ale bez tego śladu, aktualizuje z alpha.4 lub starszej i widzi kropkę. Bez obu jest nowa i kropki nie ma.
- Na liście nie ma Linuksa, bo żadna wersja alfa nie miała dla niego paczki.

**Próby, które czekają** (za zgodą osoby przy komputerze):

- [ ] Ręcznie: aktualizacja prawdziwej instalacji z alpha.4, kropka po starcie, otwarcie strony i ponowne uruchomienie.
- [ ] Ręcznie: czytnik ekranu na pasku i na nagłówkach wersji.

**Wyniki (26.12.2026)**

Bez uruchamiania programu: widoki rysowane w pamięci, pliki w folderach tymczasowych.

- Sprawdzone testami: aktualizacja z wersji bez śladu, ponowny start, nowa instalacja, kilka wersji naraz, powrót do starszej wersji, uszkodzony, za duży i niezapisywalny plik.
- Pasek mieści się w oknie 960×620 z największym tekstem, najluźniejszym układem i najszerszym paskiem, także z pozycjami społeczności i motywem zimowym.
- Strona obejrzana na obrazach: jasny, ciemny i Wysoki kontrast, tekst 90% i 140%, najwęższy i najszerszy pasek, najmniejsze okno, języki pl, en, de, ru, el, ja, fil, th i ar.
- Górny pasek przy tekście 140% w oknie szerokości 960 mieści teraz dzwonek i wyszukiwarkę, także podczas długiego nagrania (obrazy pl, de, el, ru, fil, th).
