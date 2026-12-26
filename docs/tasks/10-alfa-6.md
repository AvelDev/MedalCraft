# Etap 10: alfa 6

Zlecone przez użytkownika 26.12.2026. Jedenaście funkcji pisanych równolegle, każda grupa na osobnym branchu, potem scalone w `task/10-alpha.6`.
Zasady wspólne są te same co w [etapie 9](09-drugi-ekran-i-wygoda.md#zasady-wspólne). Kod wszystkich funkcji jest gotowy; pole `[ ]` oznacza, że czeka próba na żywo.

| | Funkcja | Stan |
| --- | --- | --- |
| 10.1 | Przytrzymanie skrótu | [ ] Każdy skrót osobno: „Naciśnij” (domyślnie) albo „Przytrzymaj”, wspólny czas 0,3–2 s. Polecenia dla skrótów systemu na Linuksie działają od razu |
| 10.2 | Nakładka | [ ] Nowy wygląd komunikatów. Szybkie ustawienia nad grą pod własnym skrótem, domyślnie pustym |
| 10.3 | Język instalatora | [ ] Instalator pyta o język i podpowiada ten z systemu, a program przy pierwszym uruchomieniu bierze wybrany. Bez filipińskiego w instalatorze, bo Inno Setup go nie ma |
| 10.4 | Długość klipu | [x] Ten sam wybór w „Nagrywanie” i „Skróty i długość”: gotowe długości, suwak, minuty i sekundy |
| 10.5 | Raport ZIP | [ ] Jeden plik: zapis w wybranym miejscu albo kopiowanie do schowka |
| 10.6 | Automatyczne aktualizacje | [ ] Tylko przygotowane i wyłączone: żadna paczka ich nie zawiera. Co zostało: [aktualizacje.md](../aktualizacje.md) |
| 10.7 | Natychmiastowe powiadomienie | [ ] Dźwięk i komunikat zaraz po wycięciu klipu z bufora; gdy plik się nie zapisze, przychodzi drugi komunikat |
| 10.8 | AV1 | [ ] Dla kart, które go obsługują. Gdy nic dozwolonego go nie koduje, nagrywa się H.264 i program o tym mówi |
| 10.9 | KDE Wayland i Flatpak | [ ] Napisane, nieuruchomione w prawdziwej sesji. Stan: [linux-zgodnosc.md](../linux-zgodnosc.md) |
| 10.10 | Nadpisanie oryginału | [ ] Wybór przy przycisku zapisu w edytorze. Stara wersja trafia do kosza dopiero po sprawdzeniu nowej |
| 10.11 | Nagrywanie ekranu lub fragmentu | [ ] Z menu nagrywania i zasobnika, bez gry, albo jako stałe źródło obrazu |

Jak to działa: [architecture.md](../architecture.md).

**Decyzje w trakcie** (łatwe do zmiany)

- Lista „Co nowego” nie wspomina o aktualizacjach automatycznych ani Linuksie, bo nie są wydane.
- Nagranie samego ekranu zaczyna bufor od nowa i na ten czas wyłącza drugi obraz.
- Drugi obraz i klipy po zmianie obrazu w edytorze zostają w H.264.

**Próby, które czekają** (za zgodą osoby przy komputerze, nigdy podczas gry):

- [ ] AV1 na karcie graficznej: `cargo test -p medalcraft-capture --test av1 -- --ignored --nocapture`, potem klip z prawdziwej gry.
- [ ] Prawdziwa gra: skróty z naciśnięciem i przytrzymaniem, dźwięk i komunikat zaraz po skrócie, szybkie ustawienia nad grą w oknie bez ramki i na wyłącznym pełnym ekranie, powrót klawiatury i myszy do gry.
- [ ] Nagranie prawdziwego ekranu i jego fragmentu, także na drugim monitorze i przy innym skalowaniu.
- [ ] Nadpisanie klipu w działającym oknie: klip otwarty w odtwarzaczu, para z drugim ekranem, przywrócenie z kosza.
- [ ] Raport: okno wyboru miejsca i wklejenie ZIP-a na czacie.
- [ ] Instalator w innym języku niż angielski i pierwsze uruchomienie po nim.
- [ ] Linux: lista prób na końcu [linux-zgodnosc.md](../linux-zgodnosc.md).
