# Zgodność z Linuksem

Cel: CachyOS z KDE Plasma 6 w sesji Wayland, z pakietu Flatpak. Tabela powstała z kodu (`crates/platform/src/linux`, `capture`, `runtime`, `apps/desktop`).

**Czego nie sprawdzono.** Wszystko, co przyszło razem z tym plikiem, kompiluje się na Linuksie i ma testy jednostkowe, ale
**nikt nie uruchomił tego jeszcze w prawdziwej sesji Plasmy**. Pakiet Flatpak nie był budowany. Lista prób jest na końcu.
Wcześniejsze próby na KWin 6.8 i GNOME (obraz z portalu, dźwięk, skróty) opisuje [docs/tasks/05-linux.md](tasks/05-linux.md).

## Funkcje

„Nowe” oznacza: napisane teraz, niesprawdzone w prawdziwej sesji.

| Funkcja | Windows | KDE Wayland, AppImage | KDE Wayland, Flatpak | X11 |
| --- | --- | --- | --- | --- |
| Obraz gry | okno lub monitor bez pytania | portal ScreenCast; system pyta raz i pamięta | tak samo | `x11grab` bez pytania |
| Przebieg obrazu | bez wychodzenia z karty | przez pamięć komputera, więc większe obciążenie procesora | tak samo | przez pamięć |
| Koder sprzętowy | NVENC, AMF, QuickSync | NVENC, VAAPI (AMD i Intel), QuickSync | NVENC, VAAPI | jak AppImage |
| Wykrywanie gier | procesy i okna | `/proc` i okna od KWin (nowe) | tylko okna od KWin (nowe) | `/proc` i okna |
| Gry ze Steam (także Proton), Heroic, Lutris | tak | tak | tak, z ograniczeniami niżej | tak |
| Gra na wierzchu i jej okno | tak | tak, od KWin (nowe) | tak, od KWin (nowe) | tak |
| Dźwięk gry, rozmowy i mikrofonu osobno | tak | tak, PipeWire | tak, PipeWire | tak |
| Każdy program na osobnej ścieżce | tak | tak (nowe) | tak (nowe) | tak (nowe) |
| Drugi ekran: monitor, program, fragment | tak | tak, z drugą zgodą (nowe) | tak samo (nowe) | tak |
| Miniatury monitorów w ustawieniach | tak | nie: system pytałby o każdy monitor | nie | tak |
| Komunikat nad grą | tak | tak, layer-shell (nowe) | tak samo (nowe) | tak, osobne okno (nowe) |
| Komunikat poza nagraniem | tak | Plasma 6.6 lub nowsza (nowe) | tak samo | przy nagrywaniu okna gry tak, monitora nie |
| Skróty globalne | program | portal GlobalShortcuts; klawisze nadaje system | tak samo | program |
| Zasobnik | tak | tak, StatusNotifierItem | tak samo | tak, jeśli pulpit go ma |
| Start z systemem | tak | plik w `~/.config/autostart` (nowe) | portal Background (nowe) | plik (nowe) |
| Kopiowanie pliku, obrazu, tekstu | tak | tak, z okna lub jak dotąd (nowe) | tak, z okna, także przez portal FileTransfer (nowe) | tak |
| Jedna działająca kopia | tak | tak | tak, plik w folderze sesji (nowe) | tak |
| Obciążenie karty graficznej i silnik gry jako wskazówki | tak | tak | nie | tak |
| Instalator, sprawdzanie aktualizacji | instalator | ręczna podmiana pliku | robi to Flatpak | jak AppImage |

GNOME: nie ma layer-shell ani listy okien, więc pod Waylandem nie ma tam komunikatu nad grą, a gry rozpoznaje tylko wersja AppImage, po procesach.

## Jak Flatpak widzi gry

Flatpak daje programowi własną przestrzeń procesów. W `/proc` nie ma gier, a numery procesów z zewnątrz nic tam nie znaczą.
Są trzy drogi na zewnątrz:

1. **`flatpak-spawn --host` (`--talk-name=org.freedesktop.Flatpak`)** daje wszystko, ale to pełna ucieczka z piaskownicy: program mógłby
   uruchomić na komputerze dowolne polecenie. Flathub tego nie przyjmuje poza wyjątkami. **Odrzucone.**
2. **Przechwytywanie okien przez protokoły Waylanda** (`plasma_window_management`): KWin ukrywa je przed programami z piaskownicy. **Niemożliwe.**
3. **Skrypt w KWin (`--talk-name=org.kde.KWin`)**, wybrany. MedalCraft ładuje mały skrypt (`crates/platform/src/linux/kwin.js`), a ten mówi,
   jakie są okna: klasa, tytuł, numer procesu, rozmiar, monitor, pełny ekran i które jest na wierzchu. Skrypt znika razem z programem.

**Koszt tej drogi.** Uprawnienie do `org.kde.KWin` jest szersze niż to, czego używamy: kto je ma, może wczytać do KWin własny skrypt,
a więc czytać tytuły okien i nimi sterować. Nie daje dostępu do plików ani uruchamiania poleceń. Bez niego działa wszystko poza wykrywaniem gier,
wyborem okna programu i ukrywaniem komunikatu przed nagraniem. Można je odebrać:
`flatpak override --user --no-talk-name=org.kde.KWin io.github.aveldev.MedalCraft`. Nagrywanie włącza się wtedy ręcznie.

Z klasy okna wynika gra: `steam_app_N` to numer gry w Steam, `coś.exe` to program z Wine, a tytuły porównujemy z listami Heroic i Lutris.

Czego przez to nie wiadomo:

- **Natywne gry ze Steam** nie mają numeru w klasie. Numer bierzemy z `RunningAppID` w `registry.vdf` Steama i przypisujemy oknu na pełnym ekranie. To domysł, niesprawdzony na prawdziwym Steamie. Gra w małym oknie nie zostanie rozpoznana.
- **Gry spoza sklepów** trzeba dodać ręcznie w ustawieniach: nie widać plików gry, więc nie ma po czym jej poznać.
- **Biblioteki Steam na innych dyskach** są niewidoczne, więc gra może mieć nazwę z tytułu okna. Pomaga `flatpak override --user --filesystem=/sciezka/SteamLibrary:ro io.github.aveldev.MedalCraft`.
- **Sesja X11 we Flatpaku** nie ma wykrywania gier. Do X11 używaj AppImage.

## Pozostałe ograniczenia

- **Zgoda na drugi ekran** jest osobna. Portal nie pozwala wskazać monitora za użytkownika, więc system pokazuje własną listę. MedalCraft sprawdza położenie wybranego monitora i odrzuca inny niż w ustawieniach. Przy oknie programu nie może tego sprawdzić. Po odmowie albo po zatrzymaniu udostępniania w systemie nie pyta do następnego nagrania.
- **Rysowanie fragmentu ekranu** pod Waylandem nie chowa okna MedalCraft, bo program nie umie go sam przywrócić. Przenieś je na drugi monitor, zanim zaczniesz.
- **Kopiowanie we Flatpaku** wymaga, żeby okno MedalCraft miało klawiaturę. Dłuższe przygotowanie pliku nie trafi do schowka, jeśli w tym czasie przejdziesz do innego programu; pokaże się komunikat.
- **Komunikat nad grą** wybiera monitor sam KWin (zwykle ten z aktywnym oknem). W GNOME go nie ma. Na Plasmie starszej niż 6.6 i na X11 jest widoczny w nagraniu całego monitora.
- **Start prosto do zasobnika we Flatpaku:** KWin zna nasz numer procesu dopiero, gdy okno pokaże się choć raz. Do tego czasu komunikat może trafić do nagrania monitora.
- **Skróty:** klawisze nadaje system, a zmienia się je w jego ustawieniach. Program nie może ich narzucić.
- **Numery procesów z PipeWire** pochodzą z komputera, a nie z piaskownicy, i tak je łączymy z oknami. Gra z innego Flatpaka (np. Steam) może podać inny numer; wtedy dźwięk szukany jest po nazwie programu.
- **QuickSync** nie wchodzi do Flatpaka. Karty Intel nagrywają przez VAAPI.
- **Kodery AMD i Intel w piaskownicy** są w rozszerzeniu `org.freedesktop.Platform.GL.default` w gałęzi `26.08-extra`. Gdy H.264 przez VAAPI nie działa, zainstaluj je: `flatpak install flathub org.freedesktop.Platform.GL.default//26.08-extra`.
- **VAAPI** używa zawsze `/dev/dri/renderD128`. Przy dwóch kartach może to być ta, na której gra nie działa.

## Uprawnienia pakietu Flatpak

Pakiet **nie ma dostępu do sieci**: paczki powstają bez społeczności i Google Drive.

| Uprawnienie | Po co | Bez niego |
| --- | --- | --- |
| `--socket=wayland` | okno, schowek i komunikat nad grą | program się nie otworzy |
| `--socket=fallback-x11`, `--share=ipc` | sesja X11 i szybkie rysowanie w niej; pod Waylandem nieaktywne | brak działania w X11 |
| `--device=dri` | VAAPI i NVENC | koduje procesor, co widać w grze |
| `--socket=pulseaudio` | dźwięk odtwarzacza i sygnały | cisza w programie |
| `--filesystem=xdg-run/pipewire-0` | osobny dźwięk każdego programu i mikrofon; portal nie udostępnia dźwięku | tylko cały dźwięk systemu |
| `--filesystem=xdg-videos` | klipy w folderze Wideo | klipy zamknięte w `~/.var/app` |
| `--talk-name=org.kde.KWin` | okna gier, opis wyżej | brak wykrywania gier |
| `--talk-name=org.kde.StatusNotifierWatcher` | ikona w zasobniku | brak ikony |
| `--talk-name=org.freedesktop.secrets` | tokeny zgód na nagrywanie ekranu | pytanie po każdym starcie |
| `~/.steam`, `xdg-data/Steam` i ich odpowiedniki z Flatpaka Steam, `:ro` | nazwy, numery i okładki gier | gry bez nazw i ikon |
| Heroic i Lutris (`xdg-config/heroic`, `xdg-data/lutris/games`, `xdg-config/lutris/games` i ich Flatpaki), `:ro` | lista ich gier | te gry nie zostaną rozpoznane |

Folder Steam i Heroic zawiera też dane logowania. Dostęp jest tylko do odczytu, a program czyta z nich listy gier i obrazki, ale samo uprawnienie
obejmuje cały folder. Węższe nie wystarcza: Steam trzyma listę bibliotek, gry i okładki w różnych podfolderach. Kto nie chce tego dać, odbierze je przez `flatpak override`.

Portale (ScreenCast, GlobalShortcuts, Background, FileTransfer, wybór plików) nie potrzebują wpisów w pakiecie.
Celowo nie ma: `org.freedesktop.Flatpak`, `--filesystem=home` ani `host`, `--device=all`, `--share=network`.

## Co sprawdzić na CachyOS

1. `scripts/package-flatpak.sh dist` buduje pakiet, a `ffmpeg -encoders` w środku ma `h264_vaapi`, `h264_nvenc`, `libx264` i `aac`, a `ffmpeg -decoders` ma `libdav1d` (bez niego nie da się obejrzeć ani edytować klipów AV1).
2. Gra z Protona, gra natywna ze Steam, gra z Heroic i z Lutris: nazwa, start nagrania, koniec z grą.
3. Komunikat nad grą na pełnym ekranie: widać go, nie zabiera kliknięć i nie ma go w klipie z całego monitora.
4. Zgoda na ekran pyta raz, także po ponownym uruchomieniu programu.
5. Drugi monitor, okno Discorda i fragment ekranu; wybór innego monitora niż w ustawieniach daje zrozumiały komunikat. Skala 125% i 150%.
6. Ścieżki: gra, Discord, muzyka, przeglądarka, mikrofon.
7. „Kopiuj plik” i Ctrl+V w Dolphinie, w Discordzie z paczki i z Flatpaka, w przeglądarce.
8. Zasobnik, start z systemem, drugie uruchomienie otwierające działające okno, skróty.
9. Procesor podczas nagrywania 1440p i 4K.
