# Etap 6: społeczność

Strona główna i profil pokazują dziś przykładowe dane z `apps/desktop/src/gui/demo.rs`. Ten etap zastępuje je
prawdziwymi. Projekt i decyzje są w [server.md](../server.md).

Stałe zasady: aplikacja lokalna działa bez konta i bez sieci, nic nie wysyła się samo, wszystko jest darmowe.

**Kolejność (23.12.2026).** Użytkownik odłożył Google Drive. 6.3 i 6.4 czekają na próbę z filmem na Drive; to nie jest rezygnacja z hybrydy.
Część 6.5, która zależy tylko od 6.2, jest zrobiona wcześniej.

## 6.1 Projekt serwera i zasady

**Zakres**
- Porównanie wariantów: własny serwer, serwer do samodzielnego postawienia, same linki z Google Drive.
- Szacunek kosztów miejsca i transferu dla 100, 1000 i 10 000 osób; limity na klip i konto.
- Model danych, API, wybór technologii, osobne repo czy ten sam workspace.
- Prywatność: jakie dane, jak długo, eksport i usunięcie konta, wiek użytkowników, regulamin.

**Wynik:** dokument [docs/server.md](../server.md) do akceptacji użytkownika. Bez kodu.

**Stan (23.12.2026):** użytkownik zaakceptował dokument. Jego [decyzje](../server.md#decyzje): hybryda, 0 zł bez karty, do 150 kont, zaproszenia,
logowanie Discordem, 16+. Otwarte zostają cotygodniowa wizyta w konsoli i kontakt do zgłoszeń; oba są potrzebne przed przejściem na Cloud, nie wcześniej.

**Gotowe, gdy**
- [x] Wybrany jest wariant i miesięczny limit kosztów.
- [x] Taski 6.2–6.6 są poprawione pod ten wybór. Wybrany wariant jest tym, pod który je zapisano.

## 6.2 Konta i logowanie

**Zakres**
- Lokalny Appwrite według [planu testów](../server.md#6-testy-na-lokalnym-appwrite): osobny projekt Compose, tylko `127.0.0.1`, 20 GB miejsca.
- Folder `server/`: schemat tabel, funkcje `api` i `jobs`, uprawnienia.
- Logowanie Discordem w przeglądarce, powrót na `localhost` ze sprawdzeniem `state`, sesja w magazynie systemowym. Między aplikacją a Appwrite
  nie ma PKCE; powód jest w [server.md](../server.md#logowanie).
- Zaproszenia, limit kont, pytanie o wiek, zgoda na regulamin, nick i awatar, wylogowanie, eksport danych, usunięcie konta.
- Adres serwera i projekt w ustawieniach, żeby przełączać wersję lokalną i Cloud.

**Potrzebne od użytkownika:** aplikacja w panelu Discorda. Przed przejściem na Cloud także konto Appwrite i [ustalony sposób cotygodniowej wizyty w konsoli](../server.md#otwarte-przed-przejściem-na-cloud).

**Pliki:** `server/`, nowy port w `crates/core/`, adapter w `crates/cloud/`, `apps/desktop/ui/{settings,community}.slint`

**Gotowe, gdy**
- [x] Brak sieci, wygasła sesja i wyczerpany limit serwera nie wpływają na bibliotekę i nagrywanie.
- [x] Bez logowania aplikacja nie wysyła niczego do serwera społeczności.
- [x] Zapytanie wprost do tabel i plików, z sesją i bez, kończy się odmową.
- [x] Usunięcie konta usuwa dane z serwera najpóźniej w 24 godziny.
- [x] Zmiana adresu serwera nie wysyła sesji na nowy adres.
- [x] Logowanie działa z prawdziwym Discordem. 23.12.2026, lokalny Appwrite 2.8.1, próbę zrobił użytkownik.

**Wyniki (23.12.2026).** Windows 11, Appwrite 2.8.1 w Dockerze ([server-local.md](../server-local.md)), aplikacja na ukrytym pulpicie w oknie 960×620,
logowanie przez atrapę OpenID Connect.

- Powrót na losowy port i sesja poza przeglądarką działają; szczegóły i zmiany w projekcie są w [server.md](../server.md#logowanie).
- Zły `state`, odmowa w przeglądarce i anulowanie nie dają sesji i mają własne komunikaty.
- Przy zatrzymanym serwerze i przy odpowiedzi 402 z atrapy długie nagranie zapisało się, a biblioteka działała. Prawdziwego przekroczenia limitu Cloud nie da się sprawdzić lokalnie.
- Bez serwera w ustawieniach aplikacja nie miała żadnego połączenia TCP. Z zapisaną sesją łączy się dopiero po otwarciu sekcji „Społeczność”.
- Tabele i pliki: odmowa dla gościa, właściciela i obcego konta, także po włączeniu usług, które normalnie są wyłączone. Podrobione nagłówki tożsamości Appwrite odrzuca.
- Sześć osób naraz po ostatnie zaproszenie i sześć po ostatnie miejsce: za każdym razem weszła jedna, pozostałym nie przepadły zaproszenia.
- Usunięcie konta kasuje profil, zdjęcie, sesje i konto w kilka sekund, a przerwane kończy `jobs` w ciągu godziny. Zostaje sam identyfikator na 35 dni.
  Dziennik wywołań z adresem IP znika lokalnie po około dobie; [na Cloud trzeba to sprawdzić](../server.md#adresy-ip-po-usunięciu-konta). Tego czasu nie odczekano, sprawdzono ustawienie w bazie.
- Komplet sprawdzeń przeszedł na Windows, a clippy i testy także w kontenerze z Ubuntu 24.04. Logowania i magazynu haseł na Linuksie nie sprawdzano w aplikacji.
- Zmiana projektu pokazuje „Zaloguj”, a po powrocie konto jest dalej zalogowane.
- Widok profilu i mini-profil w menu to nadal przykładowe dane; zmienia je 6.4.

**Do zrobienia przez użytkownika:** aplikacja w panelu Discorda i jedno prawdziwe logowanie ([instrukcja](../server-local.md#logowanie-discordem)).
Tekst regulaminu (`apps/desktop/assets/terms.txt`) to projekt dla prawnika.

## 6.3 Publikowanie i link do klipu

**Odłożone** do czasu próby z filmem na Google Drive.

**Zależy też od 1.4** (Google Drive na prawdziwym koncie).

**Najpierw próba, przed resztą prac:** czy film z Drive odtwarza się na obcej stronie bez logowania i czy widać nazwę konta autora.
Jeśli się nie odtwarza, wracamy do wyboru wariantu.

**Zakres**
- Publikacja z edytora i biblioteki: kopia bez metadanych, wysłanie na Drive przez kolejkę z `crates/engine/src/uploads.rs`, udostępnienie pliku,
  potem opis, obraz i miniatura w Appwrite.
- Widoczność: „z linkiem” (domyślna) i publiczny. „Znajomi” dochodzą w 6.5. Przed pierwszą publikacją aplikacja mówi, że plik na Drive otworzy każdy, kto zna jego adres.
- Strona klipu w Appwrite Sites, odtwarzacz Drive po kliknięciu, `noindex` dla niepublicznych.
- Karta na Discordzie z obrazem i tytułem. Film w samym Discordzie daje „Kopiuj plik”.
- Cofnięcie publikacji na serwerze i na Drive.
- Limity na klip i konto oraz licznik miesięczny z progami 80% i 95%.

**Pliki:** `server/`, `crates/cloud/src/google_drive.rs`, `crates/engine/src/uploads.rs`, `apps/desktop/ui/{editor,library,community}.slint`

**Gotowe, gdy**
- [ ] Link wklejony na Discordzie pokazuje obraz i tytuł, a po kliknięciu stronę z działającym odtwarzaczem. Sprawdzone na Cloud, bo Discord nie widzi `localhost`.
- [ ] Domyślna widoczność nie jest publiczna.
- [ ] Cofnięty klip od razu daje 404, a plik na Drive traci uprawnienie „każdy z linkiem”. Gdy to drugie się nie uda, aplikacja to pokazuje i ponawia.
- [ ] W pliku i jego nazwie nie ma ścieżek ani nazwy komputera.
- [ ] Po przekroczeniu limitu aplikacja mówi, co się stało, i nie ponawia publikacji w pętli.

## 6.4 Feed, polubienia, komentarze

**Odłożone** razem z 6.3. Tu wraca też lista znajomych online w panelu głównej: przykładową usunięto w 6.5, a prawdziwa pojawi się z prawdziwą główną.

**Zakres:** „Dla Ciebie” (najnowsze publiczne), „Obserwowani” (najnowsze od obserwowanych), „Popularne teraz” (najwięcej polubień z 7 dni), filtr po grze,
strona klipu z komentarzami w aplikacji, zapisane klipy, listy po 20 pozycji. Obrazy zostają w pamięci podręcznej na dysku. Bez Realtime, algorytmu
i liczenia wyświetleń.

**Gotowe, gdy**
- [ ] `demo.rs` i oznaczenie „Dane przykładowe” znikają z tych widoków.
- [ ] Każdy widok ma stan ładowania, pusty, błąd i „limit serwera”.
- [ ] Kolejność każdej zakładki jest opisana w aplikacji jednym zdaniem.
- [ ] Zmierzone odczyty bazy na osobę nie przekraczają [szacunku](../server.md#założenia): 1662 na miesiąc przy opisanym użyciu.

## 6.5 Znajomi i status „w grze”

**Zakres:** zaproszenia, lista znajomych, widoczność klipu „znajomi”, status online i nazwa gry, blokowanie, powiadomienia o nowych klipach w aplikacji.
Status jest domyślnie wyłączony; włączony wysyła sygnał co 10 minut i wygasa po 15. Lista odświeża się przy otwarciu i na życzenie.
Na sidebarze nie ma ikon znajomych (decyzja użytkownika).

**Gotowe, gdy**
- [x] Wyłączony status nie wysyła nazwy gry na serwer.
- [ ] Zablokowana osoba nie widzi w społeczności profilu, klipów, komentarzy ani statusu.
- [ ] Aplikacja mówi, że klip publiczny każdy otworzy w przeglądarce bez logowania, także osoba zablokowana.
- [ ] Osoba spoza znajomych nie dostaje od serwera klipu „znajomi” ani adresu jego pliku.

**Wyniki (23.12.2026), część bez klipów.** Windows 11, lokalny Appwrite 2.8.1, aplikacja na ukrytym pulpicie w oknie 960×620 przez pośrednika, który zapisywał zapytania.

- Działa: zaproszenie po nicku, przyjęcie, odrzucenie, cofnięcie, usunięcie, blokada i odblokowanie, status z nazwą gry, lista z odświeżaniem przy otwarciu i na życzenie.
- **Wyłączony status:** przy uruchomionej grze i zalogowanym koncie w zapytaniach i w bazie nie było nazwy gry ani żadnego zapytania o status.
- Włączony: znajomy zobaczył grę od razu, a jej koniec po minucie (najkrótszy odstęp między sygnałami). Wyłączenie, schowanie okna do zasobnika bez gry,
  zamknięcie programu i wylogowanie usunęły wiersz z serwera od razu. Bez sieci aplikacja mówi, że status zniknie najpóźniej za 15 minut.
- Sygnał co 10 minut i ponawianie sprawdza test z przyspieszonym zegarem. Wygaśnięcie i sprzątanie przez `jobs` sprawdza test na żywym serwerze z cofniętą datą; 15 minut nie odczekano.
- Serwer na żywo: cudze relacje i podrobiona tożsamość dają odmowę; wzajemne zaproszenia wysłane naraz kończą się jedną znajomością; blokada w trakcie znajomości,
  przy oczekującym zaproszeniu i równocześnie z przyjęciem zawsze wygrywa. Zablokowana osoba dostaje te same odpowiedzi co po usunięciu ze znajomych.
- Usunięcie konta kasuje relacje i status, także zaczęte tuż przed nim; eksport je zawiera.
- Stany w aplikacji: bez serwera, bez logowania, bez nicku, ładowanie, pusto, lista, brak sieci, limit serwera (odpowiedź 402 z atrapy). Bez serwera nie ma żadnego połączenia TCP.
- Zużycie bazy zmierzono; [szacunek](../server.md#założenia) poprawiono.
- Komplet sprawdzeń przeszedł na Windows, a clippy i testy także w kontenerze z Ubuntu 24.04. Widoku znajomych na Linuksie nie oglądano.

**Otwarte w 6.5, bo zależą od klipów (6.3, 6.4):** widoczność „znajomi”, ukrywanie klipów i komentarzy przed zablokowanymi, komunikat o klipach publicznych,
powiadomienia o nowych klipach. Blokada ukrywa dziś nick, status i zaproszenia; reszta kryterium czeka, więc nie jest zaznaczone.
Poza tym: zdjęcia znajomych (lista pokazuje inicjał) i wyłączanie statusu od 95% miesięcznego limitu, które wymaga licznika z 6.3.

## 6.6 Moderacja i usuwanie danych

**Musi być gotowe przed otwarciem publikowania dla obcych osób.** Do tego czasu tylko znajomi z zaproszeniem.

**Zakres:** zgłaszanie klipów, komentarzy i kont, także ze strony klipu bez konta; panel moderacji; uzasadnienia i odwołania; blokady kont; limity zapytań;
procedura zgłoszeń prawnych i kontakt; cotygodniowy zaszyfrowany eksport, bo plan Free nie ma kopii.

**Potrzebne od użytkownika:** adres do zgłoszeń, regulamin i polityka prywatności po rozmowie z prawnikiem ([lista pytań](../server.md#moderacja)).

**Gotowe, gdy**
- [ ] Zgłoszoną treść da się ukryć od razu, a decyzja z uzasadnieniem zostaje w historii.
- [ ] Panel przypomina, że ukrycie klipu nie usuwa filmu z Drive autora, i prowadzi do zgłoszenia w Google.
- [ ] Usunięte obrazy przestają się otwierać pod starym adresem, a dane znikają z kopii do 28 dni.
- [ ] Odtworzenie kopii nie przywraca usuniętych kont.
- [ ] Regulamin, polityka prywatności i kontakt są dostępne bez logowania.
