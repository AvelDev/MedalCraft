# MedalCraft, zamknięta alfa: instrukcja dla testera

MedalCraft trzyma w pamięci ostatnie minuty gry. Naciskasz F8, a ostatnie 30 sekund zapisuje się jako klip na Twoim dysku.
Program startuje po angielsku. Polski wybierzesz w pierwszym kroku albo w Settings → App → Language; nazwy przycisków w tej instrukcji są po polsku.
To wczesna wersja dla kilku osób. Nie przekazuj jej dalej i nie licz na nią przy czymś, czego nie da się powtórzyć.

## Czego potrzebujesz

- 64-bitowy Windows 11 albo Windows 10 w wersji 2004 lub nowszej. FFmpeg jest w paczce.
- Karta graficzna z koderem wideo (NVIDIA, AMD lub Intel). Bez niej działa zapis procesorem, ale gra może chodzić wolniej.
- Około 170 MB na program i miejsce na klipy: minuta to mniej więcej 120 MB.

## Instalacja

1. Uruchom plik `MedalCraft-…-setup.exe`. Nie trzeba uprawnień administratora.
2. Windows pokaże niebieskie okno „System Windows ochronił ten komputer”, bo program nie ma płatnego podpisu cyfrowego.
   Jeśli masz plik bezpośrednio od osoby, która zaprosiła Cię do testów, wybierz „Więcej informacji”, a potem „Uruchom mimo to”.
   Możesz przedtem poprosić ją o sumę SHA-256 i porównać z wynikiem polecenia `Get-FileHash <plik>` w PowerShellu.
3. Gdy Windows blokuje plik bez takiego wyboru, działa Inteligentna kontrola aplikacji. Nie wyłączaj jej, tylko daj nam znać.

Wersja bez instalacji: rozpakuj cały plik `…-portable.zip` i uruchom `medalcraft-desktop.exe`.
Nowszą wersję zainstaluj na obecną. Ustawienia i klipy zostają.

## Pierwszy klip

1. Przejdź kroki startowe: folder, skrót, mikrofon, koder i próbny klip.
2. Uruchom grę. Nagrywanie zaczyna się samo. Gdy program zapyta „Czy to gra?”, odpowiedz.
3. Po dobrej akcji naciśnij F8. Usłyszysz krótki sygnał, a w rogu pojawi się potwierdzenie.
4. Klip jest w Bibliotece. Możesz go obejrzeć, przyciąć, skopiować i wkleić na czacie (Ctrl+V).

Shift+F8 zaczyna i kończy długie nagranie, Ctrl+F8 robi zrzut ekranu. Zamknięte okno chowa się obok zegara i nagrywa dalej.
Program kończysz tam prawym przyciskiem, „Zakończ”.

## Co warto sprawdzić

Tych rzeczy nie sprawdziliśmy jeszcze na żywo, więc najbardziej pomogą nam tutaj Twoje uwagi:

- Prawdziwe gry: czy zostały wykryte, czy klip ma obraz i dźwięk i czy gra nie zwolniła.
- Gra na wyłącznym pełnym ekranie, w oknie bez ramek i w zwykłym oknie.
- Rozmowa na Discordzie: czy w klipie słychać ją na osobnej ścieżce, a nie w dźwięku gry.
- Mikrofon włączony w ustawieniach w trakcie gry.
- Słuchawki odłączone i podłączone podczas nagrywania.
- Uśpienie i obudzenie komputera podczas nagrywania.
- Zmiana rozdzielczości, odłączenie monitora lub przeniesienie gry na drugi.

Poza tym używaj programu zwyczajnie: albumy, wyszukiwarka, edytor, kosz, zajęte miejsce (Ustawienia → Magazyn).

## Gdy coś nie działa

1. Otwórz Ustawienia → Zgłoś problem, napisz, co się stało, i wybierz „Przygotuj raport”. Najlepiej od razu po błędzie.
   Po awarii program sam to zaproponuje przy następnym uruchomieniu.
2. Przejrzyj treść i wybierz „Zapisz ZIP…” albo „Kopiuj” i wklej plik na czacie.
   Wyślij ZIP do osoby, od której masz program. Dopisz godzinę błędu i nazwę gry, bo w raporcie jej nie ma.

W raporcie są: dzienniki ostatnich uruchomień, wersja programu, dane o sprzęcie (Windows, procesor, pamięć, karta graficzna, monitory,
rodzaj dysku), część ustawień, liczba klipów i Twój opis.
Nie ma w nim: filmów, obrazów i dźwięku, nazw klipów, gier, programów i urządzeń, folderów, kont ani adresów.
Program niczego nie wysyła sam.

## Znane ograniczenia

- Wszystko działa tylko na Twoim komputerze. Nie ma kont ani wysyłania klipów do sieci.
  Klipy na głos (domyślnie wyłączone) raz pobierają z internetu VOSK; głos nie opuszcza komputera.
- Obraz chroniony przed nagrywaniem (np. filmy z serwisów) jest czarny. Nakładki może nie być widać w grze na wyłącznym pełnym ekranie.
- Rozdzielanie dźwięku gry i rozmowy wymaga Windows 11 albo Windows 10 z aktualizacjami.
- Zmiana folderu klipów działa po ponownym uruchomieniu programu.
- Filmy dodane do folderu poza programem nie mają miniatury.

## Jak odinstalować

Ustawienia Windows → Aplikacje → MedalCraft → Odinstaluj. Program zapyta, czy usunąć też ustawienia i logi.
Klipy, nagrania i zrzuty zostają zawsze, zwykle w `Wideo\MedalCraft`. Usuniesz je ręcznie.
Po wersji bez instalacji wyłącz najpierw „Start z systemem” (Ustawienia → Aplikacja), a potem usuń jej folder.
Ustawienia są w `%APPDATA%\MedalCraft`, a logi w `%LOCALAPPDATA%\MedalCraft`.
