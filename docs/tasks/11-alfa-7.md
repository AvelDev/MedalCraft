# Etap 11: alfa 7

Zlecone przez użytkownika 26.12.2026 po uwagach testera. Od tego etapu nowe teksty są tylko po angielsku i polsku.
Pole `[ ]` oznacza, że czeka próba na żywo.

| | Funkcja | Stan |
| --- | --- | --- |
| 11.1 | Skróty jak w Medal.tv | [ ] Kilka skrótów na czynność, własna długość klipu, naciśnięcie i przytrzymanie na jednym klawiszu |
| 11.2 | Klipy głosem | [ ] VOSK na komputerze użytkownika, domyślnie wyłączone |
| 11.3 | Windows 10: żółta obramówka | [ ] Drugi ekran nagrywany bez niej |
| 11.4 | Windows 10: dźwięk programów | [ ] Osobne ścieżki od wersji 2004 |
| 11.5 | Turkusowy motyw | [x] Paleta i kolor akcentu |

Jak to działa: [architecture.md](../architecture.md).

**Decyzje w trakcie**

- Na Windows 10 okno gry lub programu nadal ma żółtą obramówkę: bez niej da się tam nagrać tylko cały monitor, a po Alt+Tab byłoby na nim wszystko.
- Klipy głosem rozumieją frazy angielskie i polskie, inaczej niż Medal.tv. VOSK z angielskim modelem (56 MB) pobiera się przy włączeniu, polski model (53 MB) przy pierwszej polskiej frazie.
- Klawisz z naciśnięciem i przytrzymaniem zapisuje krótki klip dopiero po puszczeniu.

**Próby, które czekają**

- [ ] Prawdziwe skróty w grze: kilka długości, naciśnięcie i przytrzymanie na jednym klawiszu.
- [ ] Klipy głosem z prawdziwym mikrofonem i dźwiękiem gry w tle.
- [ ] Windows 10: drugi monitor bez obramówki i osobne ścieżki dźwięku. Tu sprawdzone tylko na Windows 11 z `MEDALCRAFT_TEST_WINDOWS_BUILD=19045`.
- [ ] Linux: skróty i klipy głosem nie były kompilowane.
