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

**Wyniki:** pomiary w toku.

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
