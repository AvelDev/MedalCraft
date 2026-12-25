# Etap 9: drugi ekran, kopiowanie, osobny dźwięk programów

Zlecone przez użytkownika 25.12.2026. Taski idą po kolei, każdy przez osobnego agenta, na branchu od poprzedniego.

## Zasady wspólne

- Nowe teksty w interfejsie mają tłumaczenia według [tlumaczenia.md](../tlumaczenia.md); angielski jest domyślny.
- Nowe pola w ustawieniach i metadanych mają wartości domyślne: stare pliki ustawień i stare klipy działają bez zmian.
- Każdy task dopisuje swoje zmiany do sekcji „Niewydane” w `CHANGELOG.md`.
- Bez drugiego obrazu i bez nowych opcji aplikacja nie zużywa więcej niż dotąd.

## 9.1 Drugi ekran

Jeden skrót zapisuje grę i drugi obraz z tej samej chwili.

**Decyzje użytkownika**

- Oba obrazy są zapisywane osobno i zsynchronizowane.
- Drugim obrazem może być cały monitor, okno jednego programu albo wycinek monitora. Każda gra może mieć własny wybór.
- Domyślnie to dwa oddzielne klipy. W bibliotece jest jedna karta, a w niej dwa klipy, między którymi się przełącza.
- „Kopiuj klip” wkleja dwa pliki naraz. Usunięcie karty usuwa oba.
- Klip z drugiego ekranu ma te same ścieżki dźwięku co klip z gry.
- F8 zapisuje to, co ustawiono jako domyślne. Skróty „tylko gra” i „tylko drugi ekran” są dodatkowe i na początku puste.

**Do zrobienia**

- [ ] Ustawienia: źródło drugiego obrazu (wyłączony, monitor, okno programu, wycinek), monitor wybierany z podglądem, jakość i FPS osobne od gry (domyślnie do 1080p, 30 FPS), co zapisuje główny skrót. Domyślnie wyłączone.
- [ ] Wyjątki dla gier: własne źródło drugiego obrazu albo jego brak.
- [ ] Drugi strumień wideo z własnym procesem, własnym buforem i wspólnym zegarem sesji. Awaria drugiego obrazu nie przerywa nagrywania gry.
- [ ] Zapis pary: te same granice czasu, dźwięk w obu plikach, powiązanie w metadanych. Gdy drugi plik się nie zapisze, klip z gry zostaje, a aplikacja o tym mówi.
- [ ] Długie nagranie i znaczniki działają dla obu obrazów.
- [ ] Biblioteka: jedna karta, przełącznik „Gra / Drugi ekran” w odtwarzaczu i edytorze z zachowaniem chwili. Kosz, przywracanie, ulubione, albumy i limit miejsca traktują parę jako całość.
- [ ] Kopiowanie: oba pliki (domyślnie), tylko gra, tylko drugi ekran albo jeden film z układem: mały obraz w rogu, obok siebie, jeden nad drugim.
- [ ] Przypadki brzegowe: odłączony monitor, zamknięte lub zminimalizowane okno programu, gra na tym samym monitorze co drugi obraz, inny DPI, ujemne współrzędne, brak drugiego monitora, klip krótszy, bo drugi obraz zaczął się później.
- [ ] Prywatność: ustawienia mówią wprost, że nagrywa się wszystko, co widać na wybranym ekranie.
- [ ] Linux: to, czego nie da się tam zrobić, jest ukryte albo opisane; nic nie udaje, że działa.

**Gotowe, gdy** próba na wzorcu testowym i na dwóch prawdziwych monitorach daje dwa pliki tej samej długości, których obrazy nie różnią się w czasie o więcej niż jedną klatkę drugiego obrazu.

## 9.2 Kopiowanie z limitem

- [ ] Limit 20 MB obok 10, 25 i 50 oraz własna wartość.
- [ ] Kliknięcie „Kopiuj klip” od razu pyta o rozmiar. Pole „Zapamiętaj i nie pytaj” zapisuje wybór; następne kopiowanie idzie bez pytania.
- [ ] Zapamiętany wybór można zmienić i cofnąć w ustawieniach. Inny rozmiar da się wybrać jednorazowo z menu klipu.
- [ ] Automatyczne zmniejszanie nowych klipów do rozmiaru z ustawień, domyślnie wyłączone. Działa w tle i nie w trakcie gry, jeśli mogłoby ją spowolnić. Oryginał znika dopiero po sprawdzeniu gotowego pliku; ustawienia mówią, że jakości nie da się odzyskać.
- [ ] Klip z dwóch ekranów: limit dotyczy każdego pliku.

## 9.3 Osobny dźwięk każdego programu

- [ ] Gra, rozmowa, mikrofon, muzyka i każda przeglądarka na osobnej ścieżce; dwie przeglądarki to dwie ścieżki. Pozostałe programy też osobno, z rozsądnym limitem liczby ścieżek i ścieżką „Inne” na resztę.
- [ ] Ten sam dźwięk nie trafia na dwie ścieżki. Program włączony w trakcie gry dostaje ścieżkę bez przerywania nagrania. Ciche ścieżki nie trafiają do klipu.
- [ ] Ikony i nazwy prawdziwych programów w edytorze, odtwarzaczu i ustawieniach, także gdy program jest już odinstalowany.
- [ ] Dwa poziomy widoku (decyzja użytkownika). Domyślnie skrót: krótkie nazwy z ikoną prawdziwego programu, na przykład „Gra”, „Rozmowa” z ikoną Discorda, „Przeglądarka #1” z ikoną Chrome, „Przeglądarka #2” z ikoną Edge, „Muzyka” z ikoną Spotify. Po rozwinięciu widać wszystkie programy, a każdy ma własną głośność, wyciszenie i „tylko ta ścieżka”.
- [ ] Wybór w ustawieniach: co osobno, co razem, co pominąć.
- [ ] Stare klipy ze ścieżkami „Gra”, „Rozmowa” i „Mikrofon” działają jak dotąd.

## 9.4 Ikony gier

- [ ] Widok gier, filtry, karty klipów i lista gier w ustawieniach pokazują ikonę i nazwę gry.
- [ ] Ikona pochodzi z pliku exe albo z lokalnych plików sklepu, bez pobierania z sieci, i jest zapamiętywana. Bez ikony jest czytelny zastępnik.

## 9.5 Własna długość klipu

- [ ] Dowolna długość obok gotowych wartości, z jasnym zakresem i sprawdzaniem wpisu.
- [ ] Bufor sam wystarcza na wybraną długość, a ustawienia pokazują, ile pamięci to zajmie.

## 9.6 Lista zmian w aplikacji

- [ ] Pozycja „Co nowego” w menu bocznym, nad ustawieniami, z oznaczeniem po aktualizacji, które znika po przeczytaniu.
- [ ] Wersje od pierwszej, każda z krótkimi grupami: dodane, zmienione, naprawione. Jedno źródło treści, test pilnuje, że bieżąca wersja ma wpis.
- [ ] Treść krótka i dla gracza, nie dla programisty; tłumaczenia według zasad projektu.
