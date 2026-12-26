# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

Produkt jest aplikacją desktopową (Windows, Linux). Prototyp HTML został zaakceptowany i przeniesiony do Slint.

## Stack

- Aplikacja: Rust, Slint (bez WebView, renderer software), FFmpeg. Decyzja użytkownika, pozostaje w mocy.
- Prototyp: statyczne HTML/CSS/JS bez kroku budowania. Służy do oceny wyglądu i zachowania, nie jest dystrybuowany z aplikacją.

## Users

Główny użytkownik: gracz na PC, który po meczu chce szybko znaleźć świeży klip, przyciąć go i wysłać znajomym, np. na Discorda. Aplikacja działa w tle podczas gry; okno jest otwierane na krótko, między meczami albo po sesji.

## Product Purpose

Otwarty rejestrator klipów z gier. Trzyma w pamięci ostatnie minuty rozgrywki i zapisuje klip po naciśnięciu skrótu (domyślnie F8). Sukces: od zakończenia akcji do wysłania klipu znajomemu mija jak najmniej czasu i kliknięć.

## Positioning

Całość jest darmowa i otwarta (GPL-3.0-or-later): bez reklam, płatności, telemetrii, znaków wodnych i zablokowanych funkcji. Klipy są plikami na dysku użytkownika, a chmura jest opcjonalna i domyślnie wyłączona.

## Operating Context

- Nagrywanie startuje przy wykryciu gry, zawsze albo ręcznie.
- Biblioteka to folder na dysku z klipami MP4 i miniaturami.
- Użytkownik zna Medal.tv i oczekuje podobnego układu oraz podobnych nawyków obsługi.

## Capabilities and Constraints

Działa dziś:
- bufor powtórek, zapis klipu skrótem lub przyciskiem, wykrywanie gier;
- wybór monitora lub okna gry, FPS 10–240, rozdzielczość do 2160p, H.264, HEVC i AV1, enkodery sprzętowe;
- osobne ścieżki dźwięku gry, rozmowy (Discord i inne programy z listy) i mikrofonu, dźwięk per aplikacja;
- biblioteka: filtry, wyszukiwarka, albumy, ulubione, szkice, kosz, import wideo;
- odtwarzacz i edytor w aplikacji (przycinanie, kadr, teksty, filtry, głośność ścieżek i ich fragmentów);
- długie nagranie obok klipów, zrzuty ekranu, limit miejsca ze sprzątaniem na życzenie;
- redukcja szumów mikrofonu i nakładka w grze (Windows);
- kopiowanie gotowego pliku do schowka;
- wysyłanie do Google Drive i link do pliku w opcjonalnym buildzie.

Zaprojektowane, bez implementacji:
- cała część społecznościowa: konta, feed, profile, znajomi, komentarze, publikowanie, linki publiczne. Zbudowane są konta, znajomi i status „w grze”, na lokalnym serwerze testowym; reszta to projekt na przyszłość ([docs/server.md](docs/server.md)).

Nierozstrzygnięte: kto co tydzień zagląda do konsoli Appwrite i kto jest kontaktem do zgłoszeń ([docs/server.md](docs/server.md#decyzje)).

## Brand Commitments

- Nazwa: MedalCraft. Język interfejsu: polski.
- Użytkownik wiążąco wskazał: układ i odczucie bardzo podobne do Medal.tv; ciemny motyw, tło #0F0F12, karty #18181D, akcent fiolet/indygo #6D28D9 lub neonowy żółty/pomarańczowy, rogi 8–12 px, czysta sans-serif np. Inter.
- Znak graficzny, nazwa i materiały Medal.tv nie są używane.
- Żadnych elementów Premium: przycisków „Upgrade”, koron, bannerów, kłódek przy funkcjach.

## Evidence on Hand

Brak prawdziwych użytkowników, klipów społeczności i statystyk. Dane w prototypie są przykładowe i muszą być tak oznaczone.

## Product Principles

1. Droga „znajdź, przytnij, wyślij” jest zawsze najkrótsza.
2. Biblioteka lokalna działa w pełni bez konta i bez sieci.
3. Stan nagrywania jest widoczny z każdego ekranu.
4. Interfejs mówi wprost, gdzie jest plik: na dysku czy w sieci.
5. Funkcja jest dostępna dla wszystkich albo jej nie ma.
