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

## 4.2 Ikona, wersja i adres repozytorium

**Zakres:** plik ICO z `apps/desktop/ui/logo.svg`, zasoby exe (ikona, nazwa, wersja), właściwy `repository`
w `Cargo.toml`, `CHANGELOG.md`.

**Pliki:** `apps/desktop/build.rs`, `Cargo.toml`, `assets/`

**Gotowe, gdy**
- [ ] Ikona jest ostra na pasku zadań, w Alt+Tab i w Eksploratorze.
- [ ] Wersja w aplikacji i we właściwościach pliku jest ta sama.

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
