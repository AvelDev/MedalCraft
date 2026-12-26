# Zmiany

Format: [Keep a Changelog](https://keepachangelog.com/pl/1.1.0/), wersje: [SemVer](https://semver.org/lang/pl/).
Numer wersji jest tylko w `Cargo.toml` (`workspace.package`); stąd bierze go program, plik exe i instalator.

## [Niewydane]

### Dodane

- Ustawienia → Wygląd: tryb ciemny, jasny albo jak w systemie, 8 palet, własny kolor akcentu i rozmiar tekstu. W zaawansowanych osobno tło, panele i tekst, font (4 wbudowane albo dowolny z systemu),
  4 zestawy ikon, odstępy, szerokość paska bocznego, grubość paska odtwarzania, wysokość osi czasu i zaokrąglenie rogów. Zmiany widać od razu, a program ostrzega, gdy tekst jest nieczytelny, i sam to poprawia.
- Własne skórki: zapis pod nazwą, powielanie, zmiana nazwy, usuwanie, eksport do pliku i import.
- Motywy okolicznościowe: zima, Nowy Rok, wiosna, lato i Halloween, rysowane na Twoim wyglądzie. Program proponuje je raz na sezon i nigdy nie włącza ich sam, chyba że tak ustawisz.
  Ruch można wyłączyć; stoi też podczas gry, nagrywania, odtwarzania i edycji oraz gdy okno nie jest na wierzchu.
- Powrót do domyślnego wyglądu z każdego miejsca: `Ctrl+Shift+F12`, menu ikony przy zegarze albo start z `--default-look`.

### Zmienione

- Dawna strona ustawień z ikoną palety nazywa się nadal „Aplikacja” i ma nową ikonę, a „Wygląd” jest osobną stroną.

### Naprawione

- Zapisanie ustawień nie zaokrągla przepływności wpisanej ręcznie w pliku i nie zdejmuje przez to wpisanego limitu pamięci.

## [0.1.0-alpha.4]

### Dodane

- Drugi ekran: obok gry nagrywa się cały monitor, okno jednego programu albo zaznaczony kawałek ekranu. Włącza się go w Ustawienia → Drugi ekran, domyślnie jest wyłączony.
  Każda gra może mieć własny wybór albo żaden. Nagrywa się wszystko, co widać na wybranym ekranie, także prywatne wiadomości i powiadomienia.
- Klip z drugim ekranem to dwa pliki tej samej długości z tym samym dźwiękiem i jedna karta w bibliotece. W odtwarzaczu i edytorze przełącznik „Gra / Drugi ekran” (klawisz `V`) zachowuje chwilę.
- „Kopiuj” na karcie bierze oba pliki, a w odtwarzaczu i edytorze tylko ten, który widać. Z menu można też skopiować samą grę, sam drugi ekran albo jeden film: z małym obrazem w rogu, obok siebie lub jeden nad drugim.
- Kopiowanie klipu pyta o największy rozmiar pliku: bez limitu, 10, 20, 25, 50 MB albo własna liczba. Enter potwierdza ostatni wybór.
  „Zapamiętaj i nie pytaj więcej” wyłącza pytanie; zmienia się to w Ustawienia → Magazyn. W menu klipu można jednorazowo wybrać inny rozmiar. Komunikat po skopiowaniu mówi, jaki był limit.
- Przy klipie z drugim ekranem limit dotyczy każdego z dwóch plików, a także jednego filmu z obu obrazów. Gdy któryś jest za długi, program mówi który.
- Automatyczne zmniejszanie nowych klipów do wybranego rozmiaru: Ustawienia → Magazyn, domyślnie wyłączone. Działa w tle, gdy nie jest włączona żadna gra. Utraconej jakości nie da się odzyskać.
  Długie nagrania, zrzuty ekranu i zaimportowane filmy zostają bez zmian. Karta pokazuje, że klip czeka albo jest zmniejszany; krzyżyk obok zostawia pełny rozmiar.
- `Ctrl+C` kopiuje klip w odtwarzaczu, edytorze i na zaznaczonej karcie.
- Skróty „tylko gra” i „tylko drugi ekran”, na początku puste.
- Osobny dźwięk każdego programu (Windows 11): gra, rozmowa, muzyka, każda przeglądarka i inne programy mają własne ścieżki, najwyżej 12 razem ze wspólną ścieżką „Inne”.
  Program włączony w trakcie gry dostaje ścieżkę bez przerywania nagrania, a ścieżek, na których była sama cisza, w klipie nie ma.
- Edytor i odtwarzacz pokazują krótką listę z ikonami programów: „Gra”, „Rozmowa”, „Przeglądarka #1”, „Muzyka”. Po rozwinięciu każdy program ma własną głośność, wyciszenie i „tylko ta ścieżka”.
  Ikony są brane z plików programów na tym komputerze i zostają z klipami także po odinstalowaniu programu.
- Ikony gier obok ich nazw: w filtrze, na kartach klipów, przy nagrywaniu i w ustawieniach. Pochodzą z plików gier i sklepów na tym komputerze i zostają z klipami także po odinstalowaniu gry.
  Gry ze starszych klipów program odszukuje raz w tle. Gra bez ikony ma kolorowy kafelek z pierwszą literą.
- Ustawienia → Gry i wybór dla gry w Drugim ekranie pokazują nazwę gry, a nie tylko nazwę pliku.
- Własna długość klipu obok gotowych wartości. Pamięć na ostatnie minuty dopasowuje się sama, a ustawienia pokazują, ile zajmie. Z menu można zapisać jeden klip innej długości.
- Ustawienia → Dźwięk: muzyka, przeglądarki i inne programy osobno, razem albo wcale, z wyjątkami dla wybranych programów.

### Zmienione

- Karta klipu ma osobny wiersz z grą, więc jest odrobinę wyższa.
- Przy „Cały system” programy trafiają teraz na osobne ścieżki, także z ustawieniami z poprzednich wersji. Tak jak dotąd nagrywa się dźwięk wszystkich programów, ale bez sygnałów samego Windows. „Tylko gra” dalej nagrywa tylko grę.
  Wyłącza się to w Ustawienia → Dźwięk → „Programy na osobnych ścieżkach”.

### Naprawione

- Nagrania z dźwiękiem zapisują się też wtedy, gdy program użyje starszego sposobu zapisu z nowym FFmpeg.

## [0.1.0-alpha.3]

### Dodane

- Interfejs w 22 językach, z wyborem w Ustawienia → Aplikacja i w pierwszym kroku po instalacji. Zmiana działa od razu, także w zasobniku i nakładce.
  Polski jest pełny, pozostałe mają najważniejsze teksty, a reszta jest po angielsku. Tłumaczenia nie były jeszcze czytane przez osoby, dla których to język ojczysty.

### Zmienione

- Domyślnym językiem jest angielski, także z ustawieniami z poprzednich wersji. Polski wybiera się w Settings → App → Language.

### Naprawione

- Uproszczone chińskie znaki w nazwach klipów i gier nie znikają.
- Komunikaty przy uruchamianiu z parametrami są po angielsku, a prędkości w edytorze mają kropkę albo przecinek według języka.

## [0.1.0-alpha.2]

### Zmienione

- Domyślnie nagrywa się okno gry, a nie cały monitor. Dotyczy to też ustawień zapisanych przez alpha.1: tam „Pełny ekran” był wartością domyślną.
  Kto chce monitor, wybiera go jeszcze raz w Ustawienia → Nagrywanie. Bez gry nagrywa się cały ekran, jak dotąd.
- Nakładka to teraz karta: nazwa wykrytej gry i skrót zapisu, a po zapisie miniatura i długość klipu.
- Gdy zamiast okna gry nagrywa się cały ekran, nakładka o tym mówi.

### Naprawione

- Nagranie okna gry ma kształt okna. Wcześniej gra w innych proporcjach niż 16:9 miała czarny pas z boku lub na dole.

## [0.1.0-alpha.1]

Pierwsza wersja dla kilku testerów, bez kont, społeczności i Google Drive: nie mają jeszcze publicznego serwera.
Instrukcja: [docs/alfa.md](docs/alfa.md).

### Dodane

- Bufor ostatnich minut gry i klip po naciśnięciu skrótu, enkoder sprzętowy (NVENC, AMF, QSV, Media Foundation).
- Długie nagrania, zrzuty ekranu, limit miejsca i sprzątanie na życzenie.
- Dźwięk systemu, samej gry i mikrofonu, z opcjonalną redukcją szumów.
- Rozmowa z Discorda na osobnej ścieżce, bez przenikania do dźwięku gry. Listę programów do rozmów można zmienić.
- W edytorze pasek każdej ścieżki: głośność, wyciszenie, „tylko ta ścieżka” i głośność wybranego fragmentu.
- Biblioteka, odtwarzacz i edytor z przycinaniem, kadrem, tekstami i filtrami.
- Ikona w zasobniku, start z systemem, sygnały zapisu i nakładka w grze.
- Instalator bez uprawnień administratora i wersja przenośna.
- Linux z X11: nagrywanie okna gry lub monitora, biblioteka, odtwarzacz i edytor.
- Linux z Waylandem: nagrywanie okna lub monitora za zgodą udzieloną w oknie systemu.
- Skróty globalne na Linuksie (X11, KDE, GNOME) oraz polecenia `--save-clip`, `--toggle-recording`, `--screenshot` i `--add-mark`.
- Dźwięk samej gry na Linuksie z PipeWire. Gdy gry nie słychać, aplikacja to mówi i podaje, co teraz gra.
- Paczka AppImage dla Linuksa, z FFmpeg w środku.
- FFmpeg 9.0.2 w paczce dla Windows; można wskazać własny.
- Dzienniki pracy programu na dysku (do 50 MB) i raport o problemie do samodzielnego wysłania, bez nazw klipów, gier, folderów i kont.
- Po awarii program raz proponuje przygotowanie raportu.
- Widok miejsca na dysku: klipy, nagrania, zrzuty, kosz i pliki pomocnicze, największe pliki, podział na gry i czas nagrywania, na jaki wystarczy.
- Klip, którego nie udało się zapisać, można zapisać jeszcze raz.
- Szkic w edytorze zapisuje się sam, więc nie ginie po zamknięciu ani awarii programu.
- Kopiowanie i nowy klip z limitem rozmiaru 10, 25 lub 50 MB. Program sam dobiera jakość, a gdy klip jest za długi, mówi, do ilu go przyciąć.
- Znaczniki w długim nagraniu: przycisk na górnym pasku lub skrót (domyślnie nieustawiony). Widać je na osi czasu, można do nich przechodzić (klawisze N i P) i zrobić z nich klip.
- Prędkość klipu w edytorze: 0,25×, 0,5×, 1×, 1,5× i 2×. Wysokość dźwięku się nie zmienia, a podgląd gra tak samo jak gotowy plik.
- Klatka z odtwarzacza lub edytora jako zrzut w pełnej rozdzielczości, z kadrem i filtrami klipu (przycisk albo klawisz S).
- Kopiowanie do 10 sekund klipu jako GIF z limitem rozmiaru.
- Kroki przy pierwszym uruchomieniu: folder klipów, skrót, mikrofon, koder i próbny klip.
