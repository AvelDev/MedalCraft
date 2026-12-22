---
version: 1
slug: "design-prototype-index-html"
primary_target: "design/prototype/index.html"
related_targets: []
---

# Prototyp aplikacji MedalCraft (7 widoków)

Tryb: Operate. Odbiorca: gracz, który między meczami chce znaleźć klip, przyciąć go i wysłać znajomym. Dane społecznościowe są przykładowe i oznaczone w interfejsie. Prototyp HTML poprzedza przeniesienie do Slint.

## Direction contract

THESIS: Droga „znajdź, przytnij, wyślij” ma być krótsza niż w Medal.tv. Układ świadomie trzyma się wzorca kategorii (pasek ikon, panel kontekstowy, gęsta siatka klipów), bo użytkownik go wskazał. Odrzucone: wszystko, co sprzedaje, czyli bannery, recap, korony i kłódki.

OWN-WORLD: Tło #0F0F12, powłoka #131317, karty #18181D, obrysy #26262D. Fiolet #6D28D9 tylko dla akcji głównej, zaznaczenia i zakresu przycięcia; jaśniejszy #A78BFA dla tekstu i fokusa. Czerwień wyłącznie dla nagrywania i usuwania. Inter, rogi 8 i 12 px, ikony Lucide. Kolor wnoszą same klipy.

STORY: Użytkownik widzi, że gra się nagrywa, znajduje świeży klip po dniu i grze, kopiuje link z karty albo otwiera edytor. Zawsze wie, czy plik jest na dysku, czy w sieci.

FIRST VIEWPORT: Pasek tytułu 56 px ze stanem nagrywania i przyciskiem F8 po lewej. Pasek ikon 72 px z awatarami znajomych online i miniprofilem na dole. Panel biblioteki 272 px z kolekcjami i miejscem na dysku. Reszta to pasek filtrów i siatka 16:9; nagłówki dni stoją nad pierwszą kartą grupy. Akcja główna karty, „Kopiuj link”, leży w stopce każdej karty.

FORM: Wzorzec wskazany przez użytkownika. Sygnatura: F8 działa wszędzie, a zapisany klip wpada do biblioteki z przyciskami „Przytnij” i „Kopiuj link”. seed: none (pinned), „takie mega podobne do medaltv”, „tło #0F0F12, karty #18181D, akcenty fioletowe/indygo #6D28D9”, „Zaprojektuj szczegółowo poniższe 7 widoków”.

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance

## Nierozstrzygnięte

- Skąd bierze się link do klipu bez serwera społeczności (Google Drive albo przyszły serwer).
- Odtwarzacz i edytor w Slint: sposób dekodowania wideo.
