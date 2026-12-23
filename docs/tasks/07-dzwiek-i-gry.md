# Etap 7: dźwięk i gry

Zlecenie użytkownika z 23.12.2026: oddzielić w filmie głos z Discorda, dźwięk gry i mikrofon, z łatwą edycją, oraz dopracować wykrywanie gier.

## 7.1 Osobne ścieżki dźwięku i ich edycja

**Zakres**
- Trzy ścieżki: gra, rozmowa i mikrofon. Rozmowa to Discord (stabilny, PTB, Canary) i programy dopisane w ustawieniach.
- „Cały system” nagrywa wszystko poza rozmową, „Tylko gra” samą grę. Rozmowa nie przenika do gry ani odwrotnie.
- Discord włączony, zamknięty lub zrestartowany w trakcie: ścieżka zostaje zsynchronizowana, luka to cisza.
- Nazwy ścieżek w pliku, role czytane z nazw. Stare klipy, edycje i ustawienia działają dalej.
- Edytor: pasek każdej ścieżki, głośność, wyciszenie, „tylko ta ścieżka”, inna głośność we fragmencie, wybór ścieżek przy zapisie nowego klipu.
- Plik do wysłania ma jedną ścieżkę z tym, co słychać w edytorze.

**Poza zakresem:** osobny plik z samym dźwiękiem, rozdzielanie osób w rozmowie, rozdzielanie dźwięku w starych klipach.

**Pliki:** `crates/core/src/{media,audio,edit,config}.rs`, `crates/platform/src/windows/{wasapi,voice}.rs`, `crates/platform/src/linux/pipewire.rs`,
`crates/capture/src/{edit,mux,record}.rs`, `apps/desktop/src/gui/{editor,player,limiter,settings}.rs`, `apps/desktop/ui/{editor,settings}.slint`

**Gotowe, gdy**
- [x] Przy „Tylko gra” rozmowa i gra są na osobnych ścieżkach i nie przenikają do siebie, także przy dwóch programach do rozmów (Windows i Linux).
- [x] Przy „Cały system” ścieżka gry ma wszystko poza rozmową (Linux: całe nagranie).
- [ ] To samo na Windows w całym nagraniu. Sprawdzono tylko samo przechwytywanie, bo w czasie testów na komputerze działał prawdziwy Discord.
- [x] Restart programu do rozmów nie przerywa nagrania, luka jest ciszą, a synchronizacja zostaje.
- [x] Bez rozmowy w pliku i w edytorze nie ma pustej ścieżki.
- [x] Klip z dwiema ścieżkami ze starej wersji, z jedną ścieżką i dawne pliki ustawień działają jak dotąd.
- [x] „Kopiuj plik” i udostępnianie dają plik z jedną ścieżką, w której słychać to, co w edytorze.
- [x] Podgląd brzmi jak zapisany plik, a na granicach fragmentów nie ma trzasków.
- [x] Edytor mieści się w oknie 960×620, a zapisany szkic wraca po ponownym otwarciu.
- [ ] Użytkownik potwierdził to w prawdziwej rozmowie na Discordzie.

**Wyniki (23.12.2026)**, okno 1280×720 przy 60 kl./s, NVENC, programy testowe grające stałe tony; tonów z drugiej ścieżki szukano w każdym 0,1 s:

| Próba | Przenikanie (mediana / najgorsze 0,1 s; ton −23 dB) | Dźwięk względem obrazu: początek → koniec | Przerwy |
|---|---|---|---|
| Klip 2 min | rozmowa w grze −125 / −77 dB, gra w rozmowie −121 / −72 dB | gra −23 → −30 ms, rozmowa −15 → −22 ms | brak |
| Nagranie 10 min, rozmowa wyłączona na 150 s | −120 / −69 dB, −124 / −66 dB | gra −15 → −15 ms, rozmowa −16 → −18 ms | tylko cisza po wyłączeniu |
| Klip 40 s, trzy ścieżki z cichym wirtualnym mikrofonem | −125 / −72 dB, −125 / −78 dB | gra −21 → −17 ms, rozmowa −22 → −19 ms | brak |

- Procesor (program i jego FFmpeg): 20–26% jednego rdzenia, z trzema ścieżkami 24,5%.
- „Cały system” na Windows, samo przechwytywanie z pominięciem jednego programu: rozmowa −71 dB przy −26 dB pozostałych dźwięków.
- Linux (PipeWire w kontenerze, dwa programy do rozmów i muzyka): rozmowa w grze poniżej −80 dB, gra w rozmowie poniżej −75 dB przy tonach −15…−18 dB, w obu trybach.
- Podgląd i plik różnią się o −23…−28 dB, czyli o szum ponownego kodowania AAC. Głośność fragmentów zgadza się co do 0,004 pełnej skali.
- Pierwsza próba 10 minut wypadła przy procesorze zajętym w 100% przez inną kompilację: obraz spadał do 6 kl./s, w dźwięku były luki do 0,4 s,
  a ostatnich 7 s nagrania było bez dźwięku. Synchronizacja została. Koniec nagrania nie czeka na spóźniony koder dźwięku; tak było też wcześniej.
- Windows umie pominąć tylko jeden program naraz. Gdy rozmawiają dwa, drugi zostaje w ścieżce gry i program o tym mówi. „Tylko gra” nie ma tego ograniczenia.

## 7.2 Wykrywanie gier

Dziś grę rozpoznaje `catalog.rs`: lista znanych plików, foldery bibliotek (Steam, Epic, GOG i inne) i zmienne Steama na Linuksie. Resztę
dopisuje użytkownik w Ustawienia → Gry.

**Zakres**
- Gry spoza znanych folderów i listy: ustalić, po czym poznać grę (np. pełny ekran, użycie karty graficznej, Tryb gry Windows, wpisy zainstalowanych programów),
  i czego użyć bez wstrzykiwania kodu i bez praw administratora.
- Mniej pomyłek: programy na pełnym ekranie, przeglądarki, odtwarzacze, edytory, launchery i narzędzia nie są grami.
- Pytanie zamiast zgadywania, gdy pewności brak: „Czy to gra?” raz na program, z zapamiętaną odpowiedzią.
- Kilka gier naraz, gra zminimalizowana, launcher uruchamiający właściwy proces, restart gry.
- Właściwa nazwa gry w bibliotece i czytelna informacja, dlaczego program uznano za grę.
- Lista znanych gier działa bez sieci. Sposób jej odświeżania do ustalenia; nic nie wysyła się samo.

**Pliki:** `crates/platform/src/{catalog,detection}.rs`, `crates/platform/src/windows/`, `crates/platform/src/linux/`, `apps/desktop/ui/settings.slint`

**Gotowe, gdy**
- [ ] Gry z co najmniej trzech sklepów i jedna spoza sklepu są wykrywane w ciągu 5 s od pojawienia się okna.
- [ ] Zestaw zwykłych programów, także na pełnym ekranie, nie uruchamia nagrywania.
- [ ] Niepewny program daje jedno pytanie, a odpowiedź działa od razu i po ponownym uruchomieniu.
- [ ] Dodane i pominięte programy z obecnych ustawień działają jak dotąd.
- [ ] Wykrywanie w spoczynku nie zużywa więcej procesora niż dziś.
- [ ] Testy mają przykłady procesów z Windows i z Linuksa, także spod Protona.
- [ ] Użytkownik potwierdził to na swoich grach.
