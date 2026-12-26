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
  Przeszły na zwykłym komputerze, testową wersją instalatora (niżej). Czysta maszyna: kroki niżej.
- [ ] Aktualizacja zachowuje ustawienia, bibliotekę i logowanie do Google Drive.
  Ustawienia i biblioteka sprawdzone. Logowanie wymaga prawdziwego konta: krok 8.

**Wybór: Inno Setup.**

| | Inno Setup 7 | WiX 7 (MSI) | MSIX |
| --- | --- | --- | --- |
| Bez podpisu | Działa, z ostrzeżeniem SmartScreen | Działa, z ostrzeżeniem | Nie zainstaluje się zwykłym kliknięciem |
| Bez administratora | Tak | Możliwe, ale z ograniczeniami MSI | Tak |
| Zamknięcie programu po zapisie klipu | Własny krok w skrypcie | Osobna akcja (DLL lub exe) | Decyduje Windows |
| Pytanie o ustawienia przy usuwaniu | Tak | Własne okno | Nie; dane w kontenerze znikają same |
| Licencja narzędzia | Darmowa, także komercyjnie | Kod otwarty; pliki binarne objęte opłatą dla firm | Narzędzia Microsoftu |

**Wyniki (23.12.2026).** `installer/medalcraft.iss` i `scripts/package.ps1` tworzą instalator, ZIP i `SHA256SUMS.txt`. Opis dla użytkownika: `docs/instalacja.md`.

- `--quit` kończy działające kopie tego samego pliku exe jak „Zakończ” i czeka do 5,5 minuty. Nic nie jest zabijane.
  Program z innego folderu, np. własna kompilacja, działa dalej.
- Próby szły przez instalator z osobnym identyfikatorem, nazwą i folderem (`/DTest`), na niewidocznym pulpicie, wersje 0.1.0 → 0.2.0 (kod ten sam, inny numer).
- Wersja przenośna z PATH bez FFmpeg nagrała, odtworzyła i przycięła klip.
- Aktualizacja w trakcie długiego nagrania trwała 4,2 s. Nagranie 7,7 s jest w bibliotece i się odczytuje, plik ustawień się nie zmienił,
  a program wrócił do zasobnika.
- Przy zawieszonym programie aktualizacja i odinstalowanie przerwały się same i nie ruszyły plików.
- Odinstalowanie zostawiło klipy; ustawienia usunęło dopiero po „Tak”. Lista programów, autostart i menu Start były potem takie jak przed próbą.
- Wpis startu z systemem i skrót w menu Start nie były sprawdzane, bo zmieniłyby prawdziwe wpisy użytkownika.

**Do sprawdzenia przez człowieka na czystym Windows 11** (maszyna wirtualna bez FFmpeg, Rusta i pakietu Visual C++, ze zrobioną migawką):

1. Pobierz instalator przez przeglądarkę. Porównaj sumę według `docs/instalacja.md` i przejdź przez okno SmartScreen.
2. Zainstaluj. Windows nie powinien pytać o administratora. Skrót jest w menu Start, a ikona jest ostra.
3. Przejdź ekran startowy i zapisz próbny klip (kryteria 4.1 i 4.5).
4. Odtwórz klip z dźwiękiem, przytnij go w edytorze i zapisz jako nowy.
5. Zamknij okno, uruchom dowolną grę w oknie, naciśnij F8 i sprawdź klip w bibliotece.
6. Włącz start z systemem, zaloguj się ponownie do Windows. Program ma być w zasobniku, bez okna.
7. Zacznij długie nagranie i w trakcie uruchom instalator nowszej wersji. Nagranie, ustawienia i klipy mają zostać.
8. Z włączonym Google Drive i zalogowanym kontem powtórz aktualizację. Konto ma być nadal zalogowane, a wysłanie klipu działać.
9. Odinstaluj z odpowiedzią „Nie”: znika program, skrót i start z systemem, zostają klipy i `%APPDATA%\MedalCraft`.
10. Zainstaluj ponownie i odinstaluj z odpowiedzią „Tak”: zostają tylko klipy.
11. Rozpakuj ZIP w innym folderze i uruchom program.

## 4.4 Wydanie z CI

**Stan:** CI sprawdza kod, ale nie tworzy paczek.

**Zakres:** osobny workflow po tagu `v*`: testy, build, instalator, ZIP, sumy SHA-256, szkic wydania na GitHub.
Publikacja szkicu ręcznie. Testy potoku z FFmpeg w CI na przypiętej wersji.

**Pliki:** `.github/workflows/`

**Gotowe, gdy**
- [ ] Tag testowy daje paczkę, która instaluje się i uruchamia.
  Nic nie zostało wysłane na GitHub, więc workflow jeszcze nie działał. Kroki niżej.
- [x] Workflow ma najmniejsze potrzebne uprawnienia, a akcje są przypięte.

**Wyniki (23.12.2026).** `.github/workflows/release.yml`: zadanie `package` (tylko odczyt repozytorium) sprawdza kod i tworzy paczki,
osobne `draft` (jedyne z prawem zapisu, nie uruchamia kodu projektu) robi szkic wydania. Akcje w obu plikach workflow są przypięte pełnym SHA,
a FFmpeg i Inno Setup wersją i sumą.

- `actionlint` 1.7.12 nie ma uwag do `release.yml` i `ci.yml`.
- Skrypty uruchomione lokalnie: `fetch-ffmpeg.ps1` (także kod źródłowy), `fetch-inno.ps1`, `package.ps1`, `release-notes.ps1`
  oraz `smoke-test.ps1`. Ten ostatni zainstalował testową paczkę, sprawdził nagrywanie dołączonym FFmpeg, zaktualizował ją i odinstalował w 13 s.
- Tag niezgodny z `Cargo.toml` albo wydanie bez wpisu w `CHANGELOG.md` zatrzymuje potok.
- `ci.yml` w Windows uruchamia teraz testy nagrywania z przypiętym FFmpeg.

**Do zrobienia przez właściciela repozytorium**

1. Wyślij branche. Bez tagu paczki można zbudować w zakładce Actions: Release → „Run workflow” (gdy workflow jest już na głównym branchu).
2. Tag testowy: `git tag v0.1.0-test1`, potem `git push origin v0.1.0-test1`. Powstanie szkic oznaczony jako wydanie wstępne.
3. Pobierz instalator ze szkicu i przejdź listę z 4.3. Szkic i tag testowy potem usuń.
4. Wydanie: podbij wersję razem z listą zmian ([jak](../development.md#lista-zmian)), wyślij tag `v0.1.0`, sprawdź szkic i opublikuj go ręcznie.

## 4.5 Pierwsze uruchomienie

**Zakres:** krótki ekran startowy: folder klipów, skrót, mikrofon (domyślnie wyłączony), sprawdzenie enkodera i próbny klip.
Każdy krok można pominąć. Bez konta i bez zgód marketingowych.

**Pliki:** nowy `apps/desktop/ui/welcome.slint`, `apps/desktop/src/gui/`

**Gotowe, gdy**
- [ ] Osoba bez wiedzy o aplikacji zapisuje pierwszy klip bez czytania dokumentacji.
  Musi to sprawdzić człowiek: daj komuś paczkę bez wyjaśnień i patrz, gdzie się zatrzyma.
- [x] Brak enkodera sprzętowego kończy się zrozumiałym wyborem, a nie błędem.
  Sprawdzone z FFmpeg, który odmawiał kodowania na karcie, a nie na komputerze bez takiej karty.
- [x] Ekran nie wraca przy kolejnym starcie.

**Wyniki (23.12.2026).** Pięć kroków: folder, skrót, mikrofon, koder i próbny klip. Każdy można pominąć, także wszystkie naraz.

- Ekran widzi tylko ktoś, kto nie ma ani pliku ustawień, ani biblioteki `.medalcraft` w domyślnym folderze. Nie ma go przy `--background`,
  a okno o odrzuconych ustawieniach go zastępuje.
- Każde „Dalej” zapisuje ustawienia. Zamknięcie okna w pierwszym kroku niczego nie zapisuje, więc ekran wróci; po dalszym kroku już nie.
- Start z `--background` przed pierwszym otwarciem okna tworzy bibliotekę, więc kroki też się potem nie pokażą.
- Bez kodera sprzętowego są trzy wyjścia: procesor, praca bez nagrywania i ponowne sprawdzenie. Kto pominie krok, przy próbie dostanie wyjaśnienie po polsku.
- Silnik rusza po kroku z mikrofonem, więc folder można zmienić tylko przed nim.
- Przeszły próby na niewidocznym pulpicie, z obrazem testowym i bez dźwięku: klip skrótem i przyciskiem, zajęty skrót, zły folder, brak FFmpeg,
  „Pomiń wszystko” i obsługa klawiaturą pierwszego kroku.
- Nie sprawdzono próby z prawdziwym ekranem, dźwiękiem i mikrofonem ani wyboru folderu w oknie systemowym z tego ekranu.
