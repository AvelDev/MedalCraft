# Projekt interfejsu MedalCraft

Klikalny prototyp: [design/prototype/index.html](../design/prototype/index.html). Otwórz plik w przeglądarce, bez serwera i budowania.
Ten dokument opisuje układ, komponenty i stany siedmiu widoków. Projekt jest przeniesiony do Slint; stan opisuje ostatnia sekcja.

Gry, osoby, liczby i komentarze w prototypie są zmyślone. Z części społecznościowej działają konta (Ustawienia → Społeczność), znajomi i status; reszta nie ma jeszcze serwera.

## Jak oglądać

- Stany puste, ładowania i błędu: przycisk „Dane przykładowe” w górnym pasku. Można też dopisać do adresu `?stan=pusty`, `?stan=ladowanie`, `?stan=blad`, np. `#/biblioteka?stan=pusty`.
- Błąd przesyłania: w tym samym menu włącz „Przerywaj przesyłanie”.
- `F8` zapisuje przykładowy klip z każdego widoku.
- „Importuj wideo” wczytuje prawdziwy plik z dysku. Można go przyciąć w edytorze.
- Pliki `*.mp4` są ignorowane przez Git. Po świeżym klonowaniu odtworzy je `python design/media-src/render.py`.

## Decyzje, które warto znać

| Temat | Decyzja |
| --- | --- |
| Sidebar | Pasek ikon i panel kontekstowy, jak w Medal.tv. Miniprofil jest na dole paska ikon. Znajomi online są tylko w panelu na głównej; do czasu prawdziwej głównej panel ma same klipy z dysku. |
| Akcent | Fiolet `#6D28D9`, chyba że użytkownik wybierze inny. Czerwień jest zarezerwowana dla nagrywania i usuwania i nie zależy od skórki. |
| „Kopiuj link” | Klip, który jest tylko na dysku, ma przycisk „Prześlij i kopiuj link”. Przesyłanie można anulować, a komunikat mówi, kto zobaczy klip. |
| Status „Niezapisane” | Nazwany „Nieprzesłane”. Każdy klip w bibliotece jest już zapisany na dysku. |
| Edycja | Nie zmienia oryginału na dysku. Przycięcie, kadr, teksty, filtr i miks dźwięku są zapisane obok klipu i wracają po ponownym otwarciu edytora. „Zapisz jako kopię” tworzy osobny klip. |
| Wyjście z edytora | Nieopublikowane zmiany trafiają do szkiców. |
| Ustawienia | Działają dopiero po zapisaniu. Wyjście bez zapisu cofa zmiany i pozwala je jednak zapisać. Wygląd widać od razu w całym oknie, ale zostaje też dopiero po zapisaniu. |
| Premium | Nie istnieje. Nie ma kłódek, koron, bannerów ani znaku wodnego. |

## Logo

Odznaka z wcięciem u góry, które czyta się jako literę M, a w środku trójkąt odtwarzania: medal za chwilę zapisaną w klipie.

- Źródło to `apps/desktop/ui/logo.svg` (siatka 32 × 32). Resztę w `assets/icon/` robi `make.py`: `medalcraft.ico`, `medalcraft-512.png`, sam symbol (`symbol-violet`, `-white`, `-dark`) i pliki na stronę w `web/`.
- Kolory: fiolet `#6D28D9`, biały `#FFFFFF`, ciemny `#0F0F12`. Trójkąt jest wycięty, więc widać przez niego tło.
- Pole ochronne: z każdej strony co najmniej 1/4 szerokości znaku.
- Najmniejszy rozmiar: 16 px na kafelku, 20 px dla samego symbolu. Do 24 px `make.py` wyrównuje pionowe krawędzie do pikseli.
- Na zdjęciach i pstrym tle używaj wersji na kafelku. Bez gradientów, cieni, obrysów, obracania i innych kolorów.

## Skórki

Domyślny wygląd jest ciemny. Skórka to wybór trybu, palety, czterech kolorów, fontu, ikon i kilku rozmiarów; reszta jest liczona.

- **Tokeny.** Widok nie ma własnych kolorów, rozmiarów tekstu ani fontów: bierze je z `T` w `theme.slint`. Pilnuje tego test w `gui/look.rs`. Rozmiar tekstu to `13 * T.pt`, wysokość kontrolki `36 * T.u`, rogi `T.r` albo `T.pill(…)`.
  Wyjątki: kolory nakładane na film i miniatury (stałe, bo obraz pod nimi się nie zmienia), kolory tekstów wstawianych do klipu, okrągłe kształty.
- **Kolory.** Użytkownik wybiera tło, panele, tekst i akcent. Pozostałe (najechanie, linie, fokus, przygaszony tekst, tekst na akcencie) liczy `core/src/color.rs`. Dla domyślnych palet są ręcznie dobrane.
  Jasny motyw ma własne wartości, nie odwrócone: szara powłoka, białe karty, ciemniejszy akcent na tekst i ciemniejsze czerwienie.
- **Kontrast.** Tekst musi mieć co najmniej 4,5:1 (WCAG AA) na tle i na panelach. Poniżej jest ostrzeżenie i „Popraw”, które przesuwa sam tekst, a gdy to nie wystarcza, także tło.
- **Ikony.** Wszystkie zestawy to ten sam Lucide: zwykły, linia 1,25, linia 2,75 i dwutonowy z lekkim wypełnieniem zamkniętych kształtów (`gui/icons.rs`). Rosną razem z tekstem.
- **Font.** Inter, Atkinson Hyperlegible Next, Nunito, JetBrains Mono albo dowolny z systemu. Znaki, których font nie ma, bierze się z Inter, a potem z fontów systemu, więc działa każdy z 22 języków.
- **Plakietki gier.** Ikona zlewająca się z tłem dostaje podkład; w jasnym wyglądzie dostają go ikony jasne, w ciemnym ciemne.
- **Poza skórką:** karta nad grą jest zawsze ciemna, bo leży na dowolnym obrazie i musi być czytelna, a menu ikony przy zegarze rysuje system. Okno naprawy uszkodzonych ustawień ma zawsze domyślny wygląd.

**Plik skórki** (`.medalcraft-skin`) to TOML z nazwą i wartościami, najwyżej 16 KB. Nieznany klucz, zła wartość albo nowsza wersja oznacza odmowę całego pliku z wyjaśnieniem. Nie ma w nim ścieżek, obrazów ani kodu.

**Powrót** z nieczytelnego wyglądu: `Ctrl+Shift+F12` w każdym widoku, „Przywróć domyślny wygląd” w menu ikony przy zegarze (gdy skórka jest zmieniona) i start z `--default-look`. Zapisane skórki zostają.

## Motywy okolicznościowe

Warstwa na wierzchu skórki: kilkadziesiąt małych kształtów w tle, lampki na górnej krawędzi i znaczek na pasku bocznym (`ui/season.slint`). Nie zmienia kolorów ani układu, nie łapie kliknięć i nie pojawia się przy odtwarzaczu i w edytorze.

| Motyw | Północ | Południe |
| --- | --- | --- |
| Zima | 1 grudnia – 28/29 lutego, bez Nowego Roku | 1 czerwca – 31 sierpnia |
| Nowy Rok | 30 grudnia – 2 stycznia | tak samo |
| Wiosna | marzec – maj | wrzesień – listopad, bez Halloween |
| (jesień) | nic oprócz Halloween | nic |
| Lato | czerwiec – sierpień | grudzień – luty, bez Nowego Roku |
| Halloween | 24 października – 1 listopada | tak samo |

- Program proponuje motyw raz na sezon, w spokojnej chwili, małą kartą w rogu. „Włącz” działa do końca sezonu. Włączanie bez pytania jest osobną opcją, domyślnie wyłączoną.
- Półkulę podaje kraj ustawiony w systemie, a gdy go nie znamy, przesunięcie czasu letniego. W krajach przy równiku program proponuje tylko Nowy Rok i Halloween; można wybrać półkulę ręcznie.
- Ruch to jeden zegar, 12,5 klatki na sekundę. Nie istnieje, gdy: wyłączono ruch w programie albo animacje w Windows, trwa gra, nagrywanie (także bufor w trybie „Zawsze”), odtwarzanie lub edycja, okno jest schowane, zminimalizowane albo nie na wierzchu.
- Nowy motyw: wpis w `Event` (`core/src/season.rs`) z datami, kształt w `ui/season/`, gałąź w `Motes` i `Emblem`, kolory w `SeasonTones` i nazwa w `gui/look.rs`.

## Powłoka

```text
┌──────┬────────────────────────────────────────────────────────────────┐
│ logo │ ← →  ● Nagrywam: gra ▾  [F8 Zapisz 15 s]  Długie     🔍  Demo 🔔│ 56
├──────┼────────────┬───────────────────────────────────────────────────┤
│ Gł.  │ Panel      │ Treść widoku                                      │
│ Bibl.│ widoku     │                                                   │
│ Edyt.│            │                                                   │
│ Znaj.│            │                                                   │
│      │            │                                                   │
│      │            │                                                   │
│      │            │                                                   │
│ nowe │            │                                                   │
│ ustaw│            │                                                   │
│ profil            │                                                   │
└──────┴────────────┴───────────────────────────────────────────────────┘
  72        272        reszta
```

**Komponenty:** stan nagrywania z menu (zatrzymaj, gra, ustawienia), przycisk klipu z linią zapełnienia bufora i strzałką do zapisu klipu innej długości, długie nagranie z licznikiem, wyszukiwarka klipów, osób i gier (`Ctrl+K`), powiadomienia, powiadomienie o zapisie z akcjami „Przytnij” i „Kopiuj link”.

**Stany:** nagrywa, czeka na grę (przycisk klipu wyłączony), bufor się zapełnia, zapisano. Poniżej 1100 px panel chowa się pod przycisk. Najmniejsze okno: 960×620.

## 1. Główna

```text
Panel: Znajomi online │ [Dla Ciebie] Obserwowani  Popularne teraz  Twoje gry
       (o) nick, gra  │ [Wszystkie][gra][gra][gra]…
       Świeże na dysku│ ┌─────────┐ ┌─────────┐ ┌─────────┐ ┌─────────┐
       ▭ klip     🔗  │ │ 16:9    │ │         │ │         │ │         │
       ▭ klip     🔗  │ │(o) tytuł│ │         │ │         │ │         │
       [Biblioteka]   │ │♥ 💬 ↗ 🔖│ │         │ │         │ │         │
```

**Komponenty:** zakładki, kafle gier, karta klipu (podgląd po najechaniu z paskiem postępu, czas trwania, tytuł, gra, awatar i nick, data, polubienie, komentarze, udostępnianie, zapis na później).

**Stany:**
- Pusty: „Zacznij od kilku znajomych” z wyszukiwaniem i popularnymi.
- Pusty po filtrze: nazwa gry i powrót do wszystkich.
- Ładowanie: szkielety kart.
- Błąd: serwer nie odpowiada, a nagrywanie i biblioteka działają dalej.

## 2. Biblioteka

```text
Panel: Wszystkie   13 │ Gra▾ Data▾ Status▾        13 klipów  Najnowsze▾ [▦|☰] 🔍
       Zrzuty       3 │ ○ Dziś  gra              ○ Wczoraj  gra
       Szkice       2 │ ┌─────────┐ ┌─────────┐  ┌─────────┐
       Kosz           │ │○      ☆ │ │         │  │         │
       Kolekcje       │ │     0:18│ │         │  │         │
       Ulubione …     │ │ tytuł ✎ ⋮ │         │  │         │
       [Importuj]     │ │ dysk MB fps czas    │  │         │
       Dysk ▬▬──      │ │ Kopiuj link    ✂ ☁ │  │         │
```

**Komponenty:** kolekcje i albumy, filtry, sortowanie, siatka i lista, wyszukiwarka, nagłówek dnia i gry nad pierwszą kartą grupy, zaznaczanie pojedyncze i grupami, pasek akcji zbiorczych (prześlij, przenieś, usuń), zmiana tytułu w miejscu, menu karty, pasek dysku, kosz z przywracaniem.

**Stany:**
- Pusty: podpowiada skrót i oferuje zapis lub import.
- Pusty po filtrach: „Wyczyść filtry”. Osobne teksty mają też kosz i albumy.
- Ładowanie: szkielety.
- Błąd: folder nie odpowiada, z odnośnikiem do ustawień magazynu.
- Karta: spoczynek, najechanie, zaznaczenie, przesyłanie z postępem i anulowaniem, błąd przesyłania z ponowieniem, przesłany, nowo zapisany.
- Usunięcie: do kosza z „Cofnij”. Trwałe usunięcie wymaga potwierdzenia.

## 3. Edytor

```text
┌ ‹ tytuł                        ↶ ↷  [Zapisz jako kopię] [Kopiuj link] ┐
│Przytnij│ opcje       │                         │ Publikacja           │
│Kadr    │ narzędzia   │      podgląd 16:9       │ tytuł, tagi          │
│Tekst   │             │                         │ kto zobaczy          │
│Filtry  │             │  0:00,0  ◁ ▶ ▷   🔊 ⛶  │ [Opublikuj]          │
├────────┴─────────────┴─────────────────────────┴──────────────────────┤
│ [Początek tutaj] [Koniec tutaj]  zakres                         – +   │
│ Wideo          ▐▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▭▌                                │
│ Tekst          ▐   [napis]           ▌                                │
│ 🔊 Gra  ─●──   ▐▂▃▅▃▂▃▅▃▂▃▅▃▂▃▅▃▂▃▅▃▌                                │
│ 🎤 Mikr ──●─   ▐  ▃▅▃    ▂▅▃     ▃▅ ▌                                │
└───────────────────────────────────────────────────────────────────────┘
```

**Komponenty:** odtwarzacz z krokiem o klatkę, uchwyty przycinania, głowica, miniatury klatek, pasek każdej ścieżki dźwięku (gra, rozmowa, mikrofon) z głośnością, wyciszeniem, „tylko ta ścieżka” i fragmentami o innej głośności, powiększanie osi (`Ctrl` + kółko), kadr 16:9, 9:16, 1:1 i 4:5 z przesuwaniem, teksty przeciągane na obrazie i na osi, filtry z korektą, historia zmian, widoczność klipu, szacowany rozmiar.

**Stany:**
- Bez wybranego klipu: lista ostatnich klipów i import.
- Pusty: podpowiada skrót.
- Błąd: plik uszkodzony lub przeniesiony, oryginał bez zmian.
- Publikowanie: postęp w przycisku, możliwość anulowania, potem przejście do klipu.
- Niskie lub wąskie okno: widoczność klipu to lista tuż nad „Opublikuj”.
- Klawisze: `Spacja`, `←` `→`, `I`, `O`, `Ctrl+Z`, `Ctrl+Y`, `Delete` dla tekstu. Uchwyty działają też ze strzałkami.

## 4. Klip

```text
┌──────────────────────────────────────┐ Komentarze 3
│                                      │ (o) [napisz komentarz      ]
│             odtwarzacz               │     [Wstaw @0:14]   [Wyślij]
│  ▬▬▬●──◆────◆──── (◆ komentarze)     │ (o) nick  @0:06 treść
└──────────────────────────────────────┘
 Tytuł                 ♥  [Udostępnij] [Osadź] ⋮   Podobne klipy
 wyświetlenia, data, jakość                       ▭ tytuł, autor
 (o) autor                       [Obserwuj]       ▭ tytuł, autor
 opis, gra, #tagi
```

**Komponenty:** odtwarzacz (jakość, prędkość 0,25–2×, pętla, pobieranie MP4, pełny ekran), znaczniki komentarzy na pasku, klikalny czas w komentarzu, udostępnianie, kod do osadzenia, zgłoszenie w menu.

**Stany:** klip tylko na dysku (zamiast komentarzy zachęta do przesłania), brak komentarzy, klip usunięty, ładowanie, błąd połączenia, błąd odtwarzania pliku.

## 5. Profil

```text
┌──────────────────────── baner ────────────────────────┐
└(o)────────────────────────────────────────────────────┘
     Nick                                 [Edytuj profil]
     Gra w …                        albo  [Obserwuj] [Dodaj]
     bio
     klipy  obserwujący  obserwowani  wyświetlenia
 [Wszystkie klipy] Przypięte  Albumy  Gry
 karty klipów
```

**Komponenty:** baner, awatar ze statusem, statystyki, zakładki, album z okładką z trzech klipów, kafle gier, edycja nicku, opisu i banera.

**Stany:** własny i cudzy profil, znajomy (można napisać), wysłane zaproszenie, brak klipów, brak przypiętych, brak albumów, ładowanie, błąd.

## 6. Znajomi

```text
[Wszyscy 6] Online 4  Oczekujące zaproszenia 2  Wyszukaj │ Aktywność
(o) nick, gra       ▭ ostatni klip     [Wiadomość] ⋮     │ (o) lubi klip   ▭
(o) nick, gra       ▭ ostatni klip     [Wiadomość] ⋮     │ (o) komentuje   ▭
```

**Komponenty:** zakładki z licznikami, wiersz znajomego z ostatnim klipem, wiadomość, zaproszenie do gry, zaproszenia otrzymane i wysłane, wyszukiwarka, lista aktywności z oznaczaniem jako przeczytane.

**Stany:** brak znajomych, brak zaproszeń, brak wyników, ładowanie, błąd. Usunięcie znajomego można cofnąć. Teksty powiadomień są w czasie teraźniejszym („lubi”, „komentuje”), więc nie zakładają płci.

## Co nowego

Strona z paska bocznego, tuż nad Ustawieniami. Każda wersja to karta: numer, znaczek „Zainstalowana”, data i grupy Dodane, Zmienione, Naprawione. Pusta grupa nie istnieje.

- Najnowsza wersja jest rozwinięta, a po aktualizacji także wszystkie, które przyszły od ostatniego czytania. Resztę rozwija nagłówek.
- Strzałka przy punkcie prowadzi do właściwej strony ustawień. Tekst przewijają strzałki, Page Up, Page Down, Home i End.
- Po aktualizacji ikona na pasku ma kropkę, aż ktoś otworzy stronę. Poza kropką nic się nie dzieje: bez okien, powiadomień i zabierania fokusu. Nowa instalacja, powrót do starszej wersji i uszkodzony zapis nie dają kropki.
- W niskim oknie z dużym tekstem ikony paska są mniejsze, a znaczek motywu znika, gdy się nie mieści.

Skąd są teksty i jak dopisać zmianę: [development.md](development.md#lista-zmian).

## 7. Ustawienia

```text
Panel: Nagrywanie     │ Nagrywanie
       Audio          │ Tryb                 [Gdy działa gra|Zawsze|Ręcznie]
       Skróty         │ Rozdzielczość        [720p|1080p|1440p|4K]
       Magazyn        │ Klatki na sekundę    [30|60|120]
       Wygląd         │ Długość klipu        [30 s        ▾]
       Konto          │ …
       Google Drive   │ ┌ Masz niezapisane zmiany   [Cofnij] [Zapisz] ┐
       Diagnostyka    │ └─────────────────────────────────────────────┘
```

**Komponenty:** przełącznik segmentowy, lista, suwak z wartością, włącznik, pole skrótu nasłuchujące klawiszy, test mikrofonu, wybór pozycji nakładki na podglądzie ekranu, pasek zapisu.

**Stany:** zmiany niezapisane, zapisane, nasłuchiwanie skrótu, konflikt skrótów, brak skrótu, uszkodzony plik konfiguracji. Pod długością klipu widać, ile pamięci zajmą ostatnie chwile; żółty tekst ostrzega, że to dużo jak na ten komputer. Zły wpis długości jest wyjaśniony od razu pod polami i nie da się go zapisać.

**Skróty:** karta z wierszem na każdą akcję: pole klawiszy, długość (tylko klip), „Naciśnięcie” albo „Przytrzymanie” i menu z wyczyszczeniem lub usunięciem. „Dodaj skrót” dokłada kolejny wiersz tej samej akcji.

Google Drive i Diagnostyka nie były w briefie. Zostały, bo aplikacja ma te funkcje dzisiaj.

## Stan w aplikacji

| Element | Stan |
| --- | --- |
| Powłoka, biblioteka, ustawienia | Działa: `apps/desktop/ui` |
| Kosz, albumy, ulubione, szkice, import | Działa |
| Odtwarzacz | Działa: klatki z FFmpeg w `slint::Image`, dźwięk przez cpal |
| Edytor | Działa: przycinanie, kadr, teksty, filtry, głośność, zapis nowego klipu |
| Znaczniki | Działa: przycisk przy liczniku długiego nagrania i skrót, chorągiewki na osi czasu odtwarzacza i edytora, „Klip ze znacznika”, „Wokół znacznika” |
| Prędkość | Działa: edytor → Przytnij, 0,25× do 2× dla całego klipu; oś czasu pokazuje czas oryginału, a napis obok długość po zmianie |
| Klatka z klipu | Działa: ikona aparatu w odtwarzaczu i edytorze, klawisz S; plik PNG trafia do „Zrzuty ekranu” |
| GIF | Działa: przycisk „GIF” w odtwarzaczu i edytorze, klawisz G; 3, 5 lub 10 s od głowicy, limit 10, 20, 25, 50 MB albo własny, plik trafia do schowka |
| Drugi ekran | Działa: Ustawienia → Drugi ekran (kafle monitorów z podglądem, lista otwartych programów, rysowanie wycinka na ekranie, wybór dla każdej gry). Karta ma napis „Dwa ekrany”, a odtwarzacz i edytor przełącznik u góry (klawisz V). Główny przycisk kopiuje na karcie oba pliki, a w odtwarzaczu i edytorze ten, który widać; reszta jest w menu |
| Limit rozmiaru | Działa: bez limitu, 10, 20, 25, 50 MB albo własna liczba od 1 do 4000. „Kopiuj” od razu pyta (strzałki zmieniają, Enter potwierdza ostatni wybór) i może zapamiętać odpowiedź; „Kopiuj z limitem” w menu karty, przy klipie i w edytorze pyta zawsze i zmienia rozmiar tylko na ten raz. Za długi klip: wyjaśnienie i „Przytnij klip”. Ten sam wybór jest w oknach „Nowy klip” i „Kopiuj jako GIF” (GIF zawsze ma limit) |
| Zmniejszanie nowych klipów | Działa: Ustawienia → Magazyn, domyślnie wyłączone. Karta i lista mają stan „Do zmniejszenia” albo „Zmniejszam 45%”, a krzyżyk obok zostawia pełny rozmiar; w odtwarzaczu robi to przycisk |
| Link do klipu | Przez Google Drive, na polecenie użytkownika |
| Wygląd | Działa: Ustawienia → Wygląd, zapisane skórki, motywy okolicznościowe i propozycja raz na sezon |
| Co nowego | Działa: pozycja na pasku bocznym nad Ustawieniami, z kropką po aktualizacji |
| Zasobnik | Działa: ikona ze stanem (nagrywa, czeka, błąd) i menu. Zamknięcie okna chowa je tam albo kończy program. Start z systemem od razu do zasobnika |
| Sygnał zapisu | Działa: dźwięk po zapisie i inny po błędzie, z głośnością; powiadomienie przy schowanym oknie |
| Długie nagranie | Działa: przycisk z licznikiem na górnym pasku, osobny skrót, filtr „Długie nagrania” |
| Nagranie ekranu | Działa: strzałka obok przycisku długiego nagrania i podmenu w zasobniku. „Nagraj ekran” (osobno dla każdego monitora), „Nagraj fragment ekranu” i ostatni fragment jeszcze raz; nagranie rusza od razu, także bez gry, a kończy je ten sam przycisk lub skrót. Stałe źródło: Ustawienia → Nagrywanie → Źródło obrazu |
| Zrzuty ekranu | Działa: skrót, menu nagrywania i zasobnika, widok „Zrzuty ekranu”, podgląd, „Kopiuj obraz” |
| Konto | Ustawienia → Społeczność: logowanie, zaproszenie, nick, zdjęcie, eksport i usunięcie |
| Znajomi | Działa z serwerem społeczności: zaproszenia po nicku, lista, blokady, status i nazwa gry (domyślnie wyłączone). Bez wiadomości, aktywności i ostatniego klipu |
| Zgłoś problem | Działa: Ustawienia → Zgłoś problem, przycisk w komunikacie o błędzie i jedna propozycja po awarii. Opis, lista plików, podgląd całej treści, „Zapisz ZIP…” z wyborem miejsca, „Pokaż w folderze”, „Kopiuj” |
| Zapis w edytorze | Działa: jeden przycisk z wyborem „Zapisz jako nowy klip” albo „Nadpisz oryginał”, zapamiętanym. Przed nadpisaniem pytanie (można wyłączyć), stara wersja w koszu |
| Długość klipu | Działa: Ustawienia → Nagrywanie: gotowe długości, suwak z − i +, minuty i sekundy; „Trzymaj w pamięci” w Zaawansowanych |
| Główna, profil | Podgląd z przykładowymi danymi; potrzebny osobny serwer |
| Ikony gier | Działa: ikona i nazwa gry w filtrze, na kartach i liście, przy klipie, w pasku nagrywania, w Ustawienia → Gry, Drugi ekran i Magazyn oraz przy dźwięku gry. Bez ikony kafelek z literą; klip bez gry ma symbol monitora |
| Limit dysku i sprzątanie | Działa: Ustawienia → Magazyn, domyślnie bez limitu i bez usuwania |
| Miejsce na dysku | Działa: Ustawienia → Magazyn. Klipy, długie nagrania, zrzuty, kosz i pliki pomocnicze na jednym pasku, wolne miejsce i czas nagrywania, na jaki wystarczy, 5 największych plików i 5 gier |
| Nieudany zapis klipu | Komunikat z przyczyną i „Spróbuj ponownie” (przez 10 minut); po schowanym oknie czeka na jego powrót |
| Brak folderu klipów | Biblioteka mówi, że folder jest niedostępny, i wraca sama razem z nim |
| Redukcja szumów | Działa: Ustawienia → Dźwięk, z testem mikrofonu; domyślnie wyłączona |
| Nakładka | Działa w Windows: Ustawienia → Aplikacja; karta z logo lub miniaturą, nazwą gry i skrótem, na 3 s (wykrycie gry 6 s), poza nagraniem |
| Ścieżki dźwięku | Działa: Ustawienia → Dźwięk → Rozmowa („Osobno”, „Razem z grą”, „Wyłączona”) i „Programy do rozmów”; w edytorze paski i narzędzie „Dźwięk”. „Kopiuj plik” i wysyłanie dają jedną ścieżkę z tym, co słychać w edytorze; „Zapisz jako nowy klip” pyta o ścieżki |
| Dźwięk programów | Działa w Windows 11 i w aktualnym Windows 10: krótka lista z ikonami (gra, rozmowa, przeglądarka #1, muzyka, mikrofon, inne) i „Pokaż każdy program” w edytorze i odtwarzaczu. Pasek grupy ustawia wszystkie jej programy naraz. Klip z linkiem zmienia się tylko w edytorze. Ustawienia → Dźwięk: osobno, razem, wyłączone |
| Lista gier | Działa: Ustawienia → Gry, zmiany od razu; „To nie jest gra” w menu nagrywania; obok gry powód rozpoznania |
| Pytanie „Czy to gra?” | Działa: karta w oknie, krótka informacja na nakładce lub powiadomienie, lista w Ustawienia → Gry |
| Pierwsze uruchomienie | Działa: folder, skrót, mikrofon, koder i próbny klip; każdy krok można pominąć |
| Brak FFmpeg | Działa: pełny ekran z „Wskaż plik”, „Sprawdź ponownie” i „Na razie bez nagrywania”; własny plik także w Diagnostyce |
