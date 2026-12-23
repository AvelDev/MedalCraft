# Etap 4: wydanie

Dziś aplikację trzeba zbudować samodzielnie i mieć FFmpeg. Publikacja czegokolwiek na zewnątrz wymaga zgody użytkownika.

## 4.1 FFmpeg razem z aplikacją

**Stan:** `ffmpeg` musi być w PATH, w `MEDALCRAFT_FFMPEG` albo w konfiguracji.

**Zakres**
- Wybierz build z enkoderami sprzętowymi, `ddagrab` i `gfxcapture`; przypnij wersję i sumę SHA-256.
- Szukanie także obok pliku exe. Kolejność: konfiguracja, zmienna środowiskowa, folder aplikacji, PATH.
- Dołącz licencję i informację o źródłach FFmpeg.
- Gdy FFmpeg nie ma, GUI mówi, co zrobić, i pozwala wskazać plik.

**Pliki:** `crates/capture/src/ffmpeg.rs`, `apps/desktop/ui/settings.slint`, `scripts/`

**Gotowe, gdy**
- [ ] Na czystym Windows bez FFmpeg w PATH nagrywanie, odtwarzacz i edytor działają.
  Sprawdzone w przybliżeniu (niżej). Czysty system: kroki 1–5 z listy przy 4.3.

**Wyniki (23.12.2026).** FFmpeg 9.0.2 „essentials” od gyan.dev, GPL v3, z GitHuba, ze stałego adresu. Pobiera go i sprawdza `scripts/fetch-ffmpeg.ps1`.
Wersja 9.0.2, a nie nowsza 9.1, bo na 9.0.2 szły próby przechwytywania z etapu 1. W paczce jest sam `ffmpeg.exe`; `ffprobe` służy tylko testom.

- Przybliżenie czystego systemu: proces z `PATH` tylko z folderami Windows i czystą konfiguracją, `ffmpeg.exe` obok programu, obraz testowy
  bez dźwięku, niewidoczny pulpit. Klip 6,5 s zapisał się, odtworzył i otworzył w edytorze, a edytor zapisał nowy plik.
- Diagnostyka z tym FFmpeg pokazała działające NVENC (H.264, HEVC, bez kopiowania przez procesor) i Media Foundation.
- Bez FFmpeg okno pokazuje, co zrobić. „Sprawdź ponownie” po dołożeniu pliku i „Wskaż plik” uruchamiają nagrywanie od razu.
  Inny program jest odrzucany i nie jest uruchamiany. Przy `--background` przychodzi powiadomienie.
- Biblioteka C jest w pliku exe (`.cargo/config.toml`), bo czysty Windows nie ma `vcruntime140.dll`.
- Przy okazji: tłumaczenia błędów mikrofonu i zrzutu ekranu nie działały przez inny początek angielskiego tekstu. Pilnuje tego test.

## 4.2 Ikona, wersja i adres repozytorium

**Zakres:** plik ICO z `apps/desktop/ui/logo.svg`, zasoby exe (ikona, nazwa, wersja), właściwy `repository`
w `Cargo.toml`, `CHANGELOG.md`.

**Pliki:** `apps/desktop/build.rs`, `Cargo.toml`, `assets/`

**Gotowe, gdy**
- [ ] Ikona jest ostra na pasku zadań, w Alt+Tab i w Eksploratorze.
  Zostaje jedno spojrzenie człowieka na te trzy miejsca, najlepiej przy skali 100% i 125–150%.
- [x] Wersja w aplikacji i we właściwościach pliku jest ta sama.

**Wyniki (23.12.2026).** `assets/icon/make.py` rysuje z logo osiem rozmiarów (16–256), każdy osobno. Do 24 pikseli kreski są wyrównane do siatki,
a do 20 nie ma kropki, bo zlewałaby się z literą. Ikonę, nazwę i wersję wkłada do exe `winresource` (MIT) w `build.rs`.

- Slint daje Windows jeden obrazek na wszystko, a system go pomniejsza. Program podmienia go na ikony z exe w rozmiarach dla danej skali.
  Przy 125% okno miało ikony 20 i 40 pikseli, zgodne piksel w piksel z plikiem ICO, także po powrocie z zasobnika i w oknie odrzuconych ustawień.
- Właściwości pliku: 0.1.0; Ustawienia pokazują „MedalCraft 0.1.0”. Obie liczby pochodzą z `Cargo.toml`.

## 4.3 Instalator Windows

**Zakres**
- Porównaj Inno Setup, WiX i MSIX; instalacja dla bieżącego użytkownika, bez administratora.
- Skrót w menu Start, aktualizacja na starszej wersji, zamknięcie działającej aplikacji.
- Odinstalowanie zostawia klipy. O usunięcie ustawień pyta.
- Wersja przenośna ZIP.

**Gotowe, gdy**
- [ ] Instalacja, aktualizacja i odinstalowanie przechodzą na czystej maszynie wirtualnej.
- [ ] Aktualizacja zachowuje ustawienia, bibliotekę i logowanie do Google Drive.

## 4.4 Wydanie z CI

**Stan:** CI sprawdza kod, ale nie tworzy paczek.

**Zakres:** osobny workflow po tagu `v*`: testy, build, instalator, ZIP, sumy SHA-256, szkic wydania na GitHub.
Publikacja szkicu ręcznie. Testy potoku z FFmpeg w CI na przypiętej wersji.

**Pliki:** `.github/workflows/`

**Gotowe, gdy**
- [ ] Tag testowy daje paczkę, która instaluje się i uruchamia.
- [ ] Workflow ma najmniejsze potrzebne uprawnienia, a akcje są przypięte.

## 4.5 Pierwsze uruchomienie

**Zakres:** krótki ekran startowy: folder klipów, skrót, mikrofon (domyślnie wyłączony), sprawdzenie enkodera i próbny klip.
Każdy krok można pominąć. Bez konta i bez zgód marketingowych.

**Pliki:** nowy `apps/desktop/ui/welcome.slint`, `apps/desktop/src/gui/`

**Gotowe, gdy**
- [ ] Osoba bez wiedzy o aplikacji zapisuje pierwszy klip bez czytania dokumentacji.
- [ ] Brak enkodera sprzętowego kończy się zrozumiałym wyborem, a nie błędem.
- [ ] Ekran nie wraca przy kolejnym starcie.
