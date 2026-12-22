# Etap 6: społeczność

Strona główna, znajomi i profil pokazują dziś przykładowe dane z `apps/desktop/src/gui/demo.rs`. Ten etap zastępuje je
prawdziwymi. Zaczyna się dopiero po decyzji, kto utrzymuje serwer i płaci za transfer (zob. [README](README.md#decyzje-do-podjęcia)).

Stałe zasady: aplikacja lokalna działa bez konta i bez sieci, nic nie wysyła się samo, wszystko jest darmowe.

## 6.1 Projekt serwera i zasady

**Zakres**
- Porównanie wariantów: własny serwer, serwer do samodzielnego postawienia, same linki z Google Drive.
- Szacunek kosztów miejsca i transferu dla 100, 1000 i 10 000 osób; limity na klip i konto.
- Model danych, API, wybór technologii, osobne repo czy ten sam workspace.
- Prywatność: jakie dane, jak długo, eksport i usunięcie konta, wiek użytkowników, regulamin.

**Wynik:** dokument `docs/server.md` do akceptacji użytkownika. Bez kodu.

**Gotowe, gdy**
- [ ] Wybrany jest wariant i miesięczny limit kosztów.
- [ ] Taski 6.2–6.6 są poprawione pod ten wybór.

## 6.2 Konta i logowanie

**Zakres:** logowanie w przeglądarce (OAuth z PKCE, jak przy Google Drive), tokeny w magazynie systemowym, nazwa i avatar,
wylogowanie, usunięcie konta.

**Pliki:** serwer, nowy port w `crates/core/`, nowy adapter, `apps/desktop/ui/{settings,community}.slint`

**Gotowe, gdy**
- [ ] Brak sieci lub wygasła sesja nie wpływa na bibliotekę i nagrywanie.
- [ ] Usunięcie konta usuwa dane z serwera.

## 6.3 Publikowanie i link do klipu

**Zakres:** publikacja z edytora i biblioteki, widoczność (publiczny, z linkiem, znajomi), kolejka wysyłania z `crates/engine/src/uploads.rs`,
strona WWW klipu z podglądem w Discordzie, cofnięcie publikacji.

**Gotowe, gdy**
- [ ] Link wklejony na Discordzie pokazuje odtwarzacz.
- [ ] Domyślna widoczność nie jest publiczna, a cofnięty klip przestaje się otwierać.
- [ ] Z pliku usunięte są metadane zdradzające ścieżki i nazwę komputera.

## 6.4 Feed, polubienia, komentarze

**Zakres:** „Dla Ciebie”, „Obserwowani”, „Popularne teraz”, filtr po grze, strona klipu z komentarzami, zapisane klipy, stronicowanie.
Kolejność w feedzie ma być opisana w prosty sposób.

**Gotowe, gdy**
- [ ] `demo.rs` i oznaczenie „Dane przykładowe” znikają z tych widoków.
- [ ] Każdy widok ma stan ładowania, pusty i błąd.

## 6.5 Znajomi i status „w grze”

**Zakres:** zaproszenia, lista znajomych, status online i nazwa gry, blokowanie, powiadomienia o nowych klipach.
Status gry jest domyślnie wyłączony. Na sidebarze nie ma ikon znajomych (decyzja użytkownika).

**Gotowe, gdy**
- [ ] Wyłączony status nie wysyła nazwy gry na serwer.
- [ ] Zablokowana osoba nie widzi profilu, klipów ani statusu.

## 6.6 Moderacja i usuwanie danych

**Musi być gotowe przed otwarciem publikowania dla obcych osób.**

**Zakres:** zgłaszanie klipów, komentarzy i kont, panel moderacji, limity zapytań, blokady, procedura zgłoszeń prawnych, kopie zapasowe.

**Gotowe, gdy**
- [ ] Zgłoszoną treść da się ukryć od razu, a decyzja zostaje w historii.
- [ ] Usunięte dane znikają też z CDN i, po ustalonym czasie, z kopii zapasowych.
