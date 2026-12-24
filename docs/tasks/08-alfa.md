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
- [ ] Każdy znaleziony błąd grożący utratą klipu jest naprawiony i ma test.
- [ ] Obie znane wady są naprawione.
- [ ] Suma miejsca w aplikacji zgadza się z sumą plików na dysku.
- [ ] Próby awarii (brak miejsca, zabity proces, znikający folder) kończą się zrozumiałym komunikatem i działającą aplikacją.
- [ ] Kilka godzin buforowania nie zwiększa stale pamięci, uchwytów ani plików tymczasowych.

## 8.3 Wydanie alfa

**Zakres**
- Wersja `0.1.0-alpha.1` w programie, instalatorze, logach i raporcie.
- Bez makiet społeczności, logowania i Google Drive w interfejsie alfy. Kod zostaje.
- Instalator i paczka przenośna, sumy kontrolne, próba instalacji, aktualizacji i odinstalowania.
- Krótka instrukcja dla testera: instalacja, pierwszy klip, co sprawdzić, jak wysłać raport, co raport zawiera, znane ograniczenia.

**Gotowe, gdy**
- [ ] Paczki powstają jednym poleceniem i przechodzą próbę dymną na czystym profilu.
- [ ] W alfie nie widać funkcji, które nie działają bez serwera.
- [ ] Tester instaluje program i wysyła raport, mając tylko instrukcję.
- [ ] Użytkownik sprawdził alfę na swoim komputerze i zgodził się ją rozdać.
