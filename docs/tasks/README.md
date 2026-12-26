# Plan prac

Stan wyjściowy: branch `feat/desktop-ui`. Interfejs, biblioteka, odtwarzacz i edytor działają na Windows.
Tu jest to, co zostało. Szczegóły tasków są w plikach etapów.

| Etap | Plik | Po co |
| --- | --- | --- |
| 1. Sprawdzenie na żywo | [01-sprawdzenie.md](01-sprawdzenie.md) | Upewnić się, że to, co już jest, działa w prawdziwej grze |
| 2. Praca w tle | [02-praca-w-tle.md](02-praca-w-tle.md) | Dziś zamknięcie okna kończy nagrywanie |
| 3. Nagrywanie | [03-nagrywanie.md](03-nagrywanie.md) | Długie nagrania, zrzuty ekranu, limit dysku, redukcja szumów, nakładka |
| 4. Wydanie | [04-wydanie.md](04-wydanie.md) | Instalator, który działa u kogoś bez Rusta i FFmpeg |
| 5. Linux | [05-linux.md](05-linux.md) | Wayland, skróty globalne, dźwięk gry |
| 6. Społeczność | [06-spolecznosc.md](06-spolecznosc.md) | Serwer, konta, feed, znajomi |
| 7. Dźwięk i gry | [07-dzwiek-i-gry.md](07-dzwiek-i-gry.md) | Osobne ścieżki dźwięku i pewniejsze wykrywanie gier |
| 8. Zamknięta alfa | [08-alfa.md](08-alfa.md) | Dopracowane podstawy i pierwsza wersja dla testerów, z logami do wysłania |
| 9. Drugi ekran i wygoda | [09-drugi-ekran-i-wygoda.md](09-drugi-ekran-i-wygoda.md) | Dwa obrazy naraz, kopiowanie z limitem, osobny dźwięk programów, ikony, lista zmian |
| 10. Alfa 6 | [10-alfa-6.md](10-alfa-6.md) | Przytrzymanie skrótu, ustawienia nad grą, nagrywanie ekranu, AV1, nadpisywanie i 6 mniejszych zmian |

## Kolejność

Numery w tabeli to zalecana kolejność. Etapy 5 i 6 nie zależą od siebie.
6.3 i 6.4 czekają na próbę z Google Drive; część 6.5 bez klipów jest zrobiona wcześniej ([wyniki](06-spolecznosc.md#65-znajomi-i-status-w-grze)).

Najkrótsza droga do wersji, którą można dać znajomym: **1.1 → 1.2 → 2.1 → 2.2 → 4.1 → 4.2 → 4.3**.

## Lista tasków

Rozmiar: S = jedno miejsce w kodzie, M = kilka modułów, L = nowy podsystem.

| Task | Rozmiar | Zależy od | Stan |
| --- | --- | --- | --- |
| 1.1 Nagranie prawdziwej gry | S | – | [ ] |
| 1.2 Dźwięk w klipie, odtwarzaczu i edytorze | S | 1.1 | [x] |
| 1.3 Import wideo przez okno systemowe | S | – | [x] |
| 1.4 Google Drive na prawdziwym koncie | S | konto testowe | [ ] |
| 1.5 Samoistna zmiana rozmiaru okna | S | – | [x] |
| 1.6 Klawiatura i czytnik ekranu | M | – | [x] |
| 1.7 Duża biblioteka | M | – | [x] |
| 2.1 Ikona w zasobniku | M | – | [x] |
| 2.2 Jedna instancja aplikacji | S | 2.1 | [x] |
| 2.3 Start z systemem | S | 2.1, 2.2 | [ ] |
| 2.4 Sygnał zapisu klipu w grze | M | 2.1 | [ ] |
| 3.1 Długie nagranie | L | 1.1 | [x] |
| 3.2 Zrzuty ekranu | M | 1.1 | [ ] |
| 3.3 Limit dysku i sprzątanie | M | – | [x] |
| 3.4 Redukcja szumów mikrofonu | M | 1.2 | [x] |
| 3.5 Nakładka w grze | L | 2.4 | [x] |
| 3.6 Lista gier w ustawieniach | S | – | [x] |
| 3.7 Odrzucony plik ustawień | S | – | [x] |
| 4.1 FFmpeg razem z aplikacją | M | – | [ ] |
| 4.2 Ikona, wersja i adres repozytorium | S | – | [ ] |
| 4.3 Instalator Windows | M | 4.1, 4.2 | [ ] |
| 4.4 Wydanie z CI | M | 4.3 | [ ] |
| 4.5 Pierwsze uruchomienie | M | 1.1 | [ ] |
| 5.1 Uruchomienie GUI na Linuksie | M | – | [ ] |
| 5.2 Wayland przez PipeWire | L | 5.1 | [ ] |
| 5.3 Skróty globalne | M | 5.1 | [ ] |
| 5.4 Dźwięk samej gry | M | 5.1 | [ ] |
| 5.5 Paczka dla Linuksa | M | 5.1 | [ ] |
| 6.1 Projekt serwera i zasady | M | decyzje | [x] |
| 6.2 Konta i logowanie | L | 6.1 | [x] |
| 6.3 Publikowanie i link do klipu | L | 1.4, 6.2 | [ ] |
| 6.4 Feed, polubienia, komentarze | L | 6.3 | [ ] |
| 6.5 Znajomi i status „w grze” | L | 6.2 | [ ] |
| 6.6 Moderacja i usuwanie danych | L | 6.3 | [ ] |
| 7.1 Osobne ścieżki dźwięku i ich edycja | L | 1.2 | [ ] |
| 7.2 Wykrywanie gier | M | 3.6 | [ ] |
| 8.1 Logi i raport | L | – | [ ] |
| 8.2 Dopracowane podstawy | L | 8.1 | [x] |
| 8.3 Wydanie alfa | M | 8.1, 8.2 | [ ] |
| 8.4 Nagrywanie gry i nakładka | M | 8.3 | [ ] |
| 8.5 Języki | L | 8.4 | [ ] |
| 9.1 Drugi ekran | L | 8.5 | [ ] |
| 9.2 Kopiowanie z limitem | M | 9.1 | [ ] |
| 9.3 Osobny dźwięk każdego programu | L | 9.2 | [ ] |
| 9.4 Ikony gier | M | 9.3 | [ ] |
| 9.5 Własna długość klipu | S | 9.4 | [ ] |
| 9.6 Wygląd | L | 9.5 | [ ] |
| 9.7 Lista zmian w aplikacji | M | 9.6 | [x] |
| 10.1 Przytrzymanie skrótu | M | – | [ ] |
| 10.2 Nakładka i szybkie ustawienia nad grą | L | 10.1 | [ ] |
| 10.3 Język instalatora | S | – | [ ] |
| 10.4 Długość klipu w Nagrywaniu | S | – | [x] |
| 10.5 Raport jako ZIP | S | – | [ ] |
| 10.6 Przygotowanie automatycznych aktualizacji | M | – | [ ] |
| 10.7 Natychmiastowe powiadomienie | M | 10.1 | [ ] |
| 10.8 AV1 | M | – | [ ] |
| 10.9 KDE Wayland i Flatpak | L | – | [ ] |
| 10.10 Nadpisanie oryginału | M | – | [ ] |
| 10.11 Nagrywanie ekranu lub fragmentu | L | – | [ ] |

## Decyzje do podjęcia

Wszystkie trzy rozstrzygnął użytkownik 22.12.2026.

1. [x] **Adres repozytorium.** https://github.com/AvelDev/MedalCraft
2. [x] **Podpis instalatora.** Bez podpisu, bo certyfikat jest płatny. Ostrzeżenie SmartScreen i sprawdzanie sumy
   SHA-256 opisuje `docs/instalacja.md`.
3. [x] **Serwer społeczności.** Docelowo darmowy plan Appwrite, na razie testy na wersji self-hosted. Szczegóły w etapie 6.

## Zasady dla każdego taska

- Przeczytaj [PRODUCT.md](../../PRODUCT.md), [ui-design.md](../ui-design.md) i [architecture.md](../architecture.md).
- Bez elementów Premium, reklam, telemetrii i znaków wodnych. Interfejs po polsku.
- Funkcja, której engine nie obsługuje, nie pojawia się w interfejsie.
- API bibliotek sprawdzaj w aktualnej dokumentacji.
- Zmianę w GUI obejrzyj w uruchomionej aplikacji, na osobnym `MEDALCRAFT_CONFIG`
  ([jak](../development.md#interfejs)), także w oknie 960×620.
- Jeden task to jeden branch. Po ukończeniu zaznacz `[x]` w tabeli.

Komplet sprawdzeń:

```sh
F="--features medalcraft-desktop/gui,medalcraft-desktop/cloud,medalcraft-cli/cloud"
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy --workspace --all-targets --locked $F -- -D warnings
cargo test --workspace --locked $F
```
