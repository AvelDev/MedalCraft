# Zmiany

Ten plik powstaje z `apps/desktop/src/gui/releases.rs`, tak samo jak strona „Co nowego” w programie. Nie zmieniaj go ręcznie;
jak go odświeżyć, mówi [docs/development.md](docs/development.md#wydanie).
Numer wersji jest tylko w `Cargo.toml` (`workspace.package`); stąd bierze go program, plik exe i instalator.

## [0.1.0-alpha.7] - 2026-12-26

### Dodane

- Kilka skrótów do jednej czynności, na przykład jeden na ostatnie 30 sekund, a drugi na 2 minuty.
- Jeden klawisz może robić dwie rzeczy: krótkie naciśnięcie zapisze krótki klip, a przytrzymanie długi.
- Klipy głosem: powiedz „Medal clip that”, a klip się zapisze. Działa na Twoim komputerze i jest domyślnie wyłączone.
- Turkusowa paleta i turkusowy kolor akcentu.

### Zmienione

- Skróty mają nową, prostszą stronę.

### Naprawione

- Windows 10 nie rysuje już żółtej obramówki wokół nagrywanego drugiego ekranu.
- Osobne ścieżki dźwięku programów działają też w Windows 10.

### Podziękowania

- Dziękujemy willowowy za podesłany feedback.

## [0.1.0-alpha.6] - 2026-12-26

### Dodane

- Skrót może działać dopiero po przytrzymaniu klawiszy, więc przypadkowe naciśnięcie nic nie zrobi.
- Szybkie ustawienia nad grą pod własnym skrótem. Są wyłączone, dopóki go nie ustawisz.
- Menu nagrywania na górnym pasku nagrywa ekran albo jego fragment, także bez gry.
- Długość klipu można wybrać też w Nagrywaniu: jednym kliknięciem, suwakiem albo wpisując ją.
- Mniejsze klipy w formacie AV1, jeśli obsługuje go karta graficzna.
- Edytor może nadpisać oryginalny klip. Stara wersja trafia do kosza.

### Zmienione

- Dźwięk i komunikat pojawiają się od razu po użyciu skrótu. Gdy zapis się nie uda, powie o tym kolejny komunikat.
- Komunikaty nad grą mają nowy wygląd i prześwituje przez nie gra.
- Raport o problemie to jeden plik ZIP. Wybierasz, gdzie go zapisać, albo kopiujesz go jednym kliknięciem.
- Instalator podpowiada język systemu, a MedalCraft przy pierwszym uruchomieniu używa wybranego.

## [0.1.0-alpha.5] - 2026-12-26

### Dodane

- Jasny i ciemny wygląd albo taki jak w systemie, z gotowymi paletami i własnymi kolorami.
- Wybór fontu, rozmiaru tekstu, ikon, odstępów i grubości pasków.
- Własne skórki, które można zapisać, wyeksportować do pliku i zaimportować.
- Dekoracje na różne pory roku, dla chętnych. Podczas gry stoją w miejscu.
- Ctrl+Shift+F12 przywraca domyślny wygląd.
- Strona „Co nowego” ze zmianami w każdej wersji.

### Naprawione

- Zapisanie ustawień nie zmienia przepływności i limitu pamięci wpisanych w ich pliku.

## [0.1.0-alpha.4] - 2026-12-26

### Dodane

- Drugi ekran nagrywany obok gry: monitor, okno programu albo fragment ekranu.
- Oba obrazy to jeden klip w bibliotece. Można skopiować oba pliki, jeden z nich albo wspólny film.
- Dodatkowe skróty, które zapisują tylko grę albo tylko drugi ekran.
- Kopiowanie klipu pyta o największy rozmiar pliku i może zapamiętać wybór.
- Nowe klipy mogą być automatycznie zmniejszane.
- W Windows 11 muzyka, przeglądarki i inne programy mają własne ścieżki dźwięku.
- Głośność każdego programu można ustawić w odtwarzaczu i edytorze.
- Dowolna długość klipu od 5 sekund do 20 minut.
- Ikony gier i programów obok ich nazw.
- Ctrl+C kopiuje otwarty lub zaznaczony klip.

### Zmienione

- Opcja „Cały system” nagrywa teraz programy na osobnych ścieżkach.

### Naprawione

- Klipy dłuższe niż około 2 minuty nie są już ucinane.

## [0.1.0-alpha.3] - 2026-12-25

### Dodane

- Interfejs w 22 językach, zmieniany bez ponownego uruchamiania.

### Zmienione

- Domyślnym językiem jest teraz angielski.

### Naprawione

- Uproszczone chińskie znaki są widoczne w nazwach klipów i gier.

## [0.1.0-alpha.2] - 2026-12-25

### Zmienione

- Domyślnie nagrywa się okno gry, a nie cały ekran.
- Nakładka pokazuje nazwę gry, skrót i miniaturę zapisanego klipu.

### Naprawione

- Okno gry o proporcjach innych niż 16:9 nagrywa się bez czarnych pasów.

## [0.1.0-alpha.1] - 2026-12-25

### Dodane

- Zapis ostatnich chwil gry jednym skrótem.
- Długie nagrania ze znacznikami i zrzuty ekranu.
- Osobne ścieżki dla gry, mikrofonu i, w Windows 11, rozmowy.
- Opcjonalna redukcja szumów mikrofonu.
- Biblioteka z albumami, ulubionymi i koszem.
- Edytor z przycinaniem, kadrem, tekstami, filtrami, prędkością i głośnością.
- Kopiowanie klipu z limitem rozmiaru, a do 10 sekund także jako GIF.
- Nakładka i dźwięk potwierdzają zapis klipu.
- Po zamknięciu okna nagrywanie trwa dalej w zasobniku.
- Podgląd zajętego miejsca na dysku i limit na nie.
- Raport o problemie, który można przeczytać przed wysłaniem komukolwiek.
