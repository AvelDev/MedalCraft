# Instalacja w Windows

Potrzebny jest Windows 10 w wersji 2004 lub nowszej albo Windows 11, 64-bitowy. Nic więcej nie trzeba instalować:
FFmpeg jest w paczce. Pliki są na stronie [wydań](https://github.com/AvelDev/MedalCraft/releases):

| Plik | Dla kogo |
| --- | --- |
| `MedalCraft-<wersja>-setup.exe` | Zwykła instalacja, bez uprawnień administratora |
| `MedalCraft-<wersja>-portable.zip` | Bez instalacji: rozpakuj i uruchom `medalcraft-desktop.exe` |
| `SHA256SUMS.txt` | Sumy do sprawdzenia obu plików |

## Ostrzeżenie „System Windows ochronił ten komputer”

MedalCraft jest darmowy i nie ma płatnego podpisu cyfrowego. Windows nie zna więc wydawcy i przy pierwszym
uruchomieniu pokazuje niebieskie okno SmartScreen. Przeglądarka też może ostrzec, że plik jest rzadko pobierany.

1. Pobierz plik tylko ze strony wydań podanej wyżej.
2. Sprawdź jego sumę (niżej).
3. Jeśli się zgadza, wybierz w oknie „Więcej informacji”, a potem „Uruchom mimo to”.

Jeśli suma się nie zgadza, nie uruchamiaj pliku. Usuń go i pobierz jeszcze raz.
W Windows 11 z włączoną Inteligentną kontrolą aplikacji niepodpisany program może zostać zablokowany bez możliwości
zgody. Nie wyłączaj jej tylko dla MedalCraft: ponowne włączenie może wymagać resetu systemu.

## Język

Instalator najpierw pyta o język i podpowiada ten z Windows. Wybrany język dostanie też program przy pierwszym uruchomieniu; zmienisz go w ustawieniach.
Aktualizacja nie zmienia języka programu. Wersja przenośna zaczyna w języku Windows, a gdy go nie zna, po angielsku.

## Sprawdzanie sumy SHA-256

Suma potwierdza, że plik na dysku jest taki sam jak na stronie wydania. W folderze z pobranym plikiem kliknij
prawym przyciskiem puste miejsce, wybierz „Otwórz w terminalu” i wpisz (z właściwą nazwą pliku):

```powershell
Get-FileHash .\MedalCraft-0.1.0-alpha.5-setup.exe
```

Porównaj wynik z wierszem tego pliku w `SHA256SUMS.txt`. Wielkość liter nie ma znaczenia.

## Aktualizacja

Uruchom nowszy instalator. Sam zamknie działający MedalCraft i poczeka, aż zapisze on trwający klip lub nagranie.
Jeśli program nie skończy w kilka minut, instalator przerwie pracę i nic nie zmieni. Ustawienia
i biblioteka zostają. Powrót do starszej wersji jest możliwy, ale może ona odrzucić plik ustawień z nowszej i zapytać, co dalej.

W wersji przenośnej zakończ program (ikona obok zegara → „Zakończ”) i podmień cały folder.
Obie wersje używają tych samych ustawień.

## Odinstalowanie

Ustawienia Windows → Aplikacje → MedalCraft → Odinstaluj. Znika program, skrót w menu Start i start z systemem.
Deinstalator pyta, czy usunąć też ustawienia i logi; domyślnie zostają.
**Klipy, nagrania i zrzuty ekranu nigdy nie są usuwane.** Leżą w folderze z Ustawienia → Magazyn, zwykle `Wideo\MedalCraft`.

Po wersji przenośnej wyłącz start z systemem w ustawieniach i usuń folder. Ustawienia są w `%APPDATA%\MedalCraft`,
a logi w `%LOCALAPPDATA%\MedalCraft`.

## Gdy coś nie działa

Ustawienia → Zgłoś problem → „Przygotuj raport”. Powstaje plik ZIP, który możesz w całości przejrzeć przed zapisem.
Wyślij go osobie, od której masz program, na przykład na czacie. MedalCraft sam niczego nie wysyła.

W raporcie są dzienniki ostatnich uruchomień, wersja programu, dane o sprzęcie (Windows, procesor, pamięć, karta graficzna, monitory, rodzaj dysku),
część ustawień i liczba klipów. Nie ma nazw klipów, gier, programów i urządzeń, folderów, kont ani adresów. Opis problemu trafia do niego tylko, gdy go wpiszesz.

Dzienniki zajmują najwyżej 50 MB, a najstarsze znikają same.

## Instalacja bez okien

`MedalCraft-<wersja>-setup.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART` instaluje albo aktualizuje bez pytań.
Język wybierzesz dopiskiem, np. `/LANG=pl` (nazwy są w `installer/languages.iss`); bez niego jest język Windows.
Program, który działał, wraca potem do zasobnika. Odinstalowanie: `unins000.exe /VERYSILENT /SUPPRESSMSGBOXES`; ustawienia zostają.
