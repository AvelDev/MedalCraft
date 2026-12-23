# Etap 2: praca w tle

Rejestrator powinien działać podczas gry bez otwartego okna. Dziś zamknięcie okna kończy program i bufor.

## 2.1 Ikona w zasobniku

**Zakres**
- Zamknięcie okna chowa je do zasobnika. Za pierwszym razem aplikacja o tym mówi.
- Menu ikony: Otwórz, Zapisz klip, Zacznij/Zatrzymaj nagrywanie, Zakończ.
- Ikona pokazuje stan: nagrywa, czeka, błąd.
- Ustawienia → Aplikacja: „Zamknięcie okna” z wyborem „Do zasobnika” albo „Zakończ”.
- Schowane okno zwalnia odtwarzacz i nie odświeża widoków.
- „Zakończ” czeka na trwający zapis klipu.

**Do sprawdzenia:** czy przypięta wersja Slint ma własne API zasobnika. Jeśli nie, `tray-icon` albo Win32.

**Pliki:** `apps/desktop/src/gui/mod.rs`, nowy `gui/tray.rs`, `crates/core/src/config.rs`,
`apps/desktop/ui/settings.slint`, `config/default.toml`

**Gotowe, gdy**
- [x] Po zamknięciu okna skrót dalej zapisuje klip.
- [x] Schowana aplikacja bez nagrywania zużywa około 0% CPU.
- [x] Gdy zasobnik jest niedostępny, zamknięcie okna kończy program, a nie zostawia go bez interfejsu.

**Wyniki (22.12.2026).** Aplikacja na niewidocznym pulpicie z zastępczym paskiem zadań, który odpowiada jak Eksplorator.

- Zasobnik: `SystemTrayIcon` ze Slint 1.19 (`gui/tray.rs`, `ui/tray.slint`). Slint nie zgłasza, że ikony nie ma, więc aplikacja
  pyta o nią Windows (`crates/platform/src/windows/tray.rs`). Na Linuksie bez zasobnika Slint sam kończy pętlę po schowaniu okna.
- Skrót przy schowanym oknie: klip na dysku po 0,2 s. Naciśnięcie zastąpiono komunikatem `WM_HOTKEY`, żeby nie wysyłać klawiszy do systemu.
- CPU schowanej aplikacji, w procentach jednego rdzenia: 0,7% bez nagrywania (60 s; niecałe 0,1% całego Ryzena 5 7600),
  z tego 0,6 pkt. zużywa wątek engine, a wątek okna 0,05. Przy nagrywaniu 1,3% (10 s, bez procesów FFmpeg). Pamięć: 31 MB.
- Bez paska zadań zamknięcie okna kończy proces z kodem 0.
- Schowanie w trakcie odtwarzania na pełnym ekranie zamyka procesy odtwarzacza. Po powrocie okno ma poprzedni rozmiar, a klip czeka na pauzie.
- Skrót i zaraz „Zakończ”: klip jest zapisany. Engine czeka na zapis najwyżej 5 minut (`shutdown_waits_for_a_clip_that_is_being_written`).
- Pierwsze zamknięcie pyta: „Schowaj okno” albo „Zakończ program”. Okno zamiast powiadomienia, bo to Windows potrafi ukryć.

## 2.2 Jedna instancja aplikacji

**Stan:** drugie uruchomienie tworzy drugi rejestrator, który walczy o ten sam skrót i folder.

**Zakres:** blokada na użytkownika i plik konfiguracji; drugie uruchomienie pokazuje okno pierwszego i się kończy.

**Pliki:** `apps/desktop/src/main.rs`, `crates/platform/src/windows/`

**Gotowe, gdy**
- [x] Dwa szybkie uruchomienia dają jeden proces i widoczne okno.
- [x] Po awarii procesu blokada nie zostaje.
- [x] Testy z osobnym `MEDALCRAFT_CONFIG` mogą działać obok normalnej aplikacji.

**Wyniki (22.12.2026).** Blokada to nazwany mutex sesji Windows (na Linuksie gniazdo abstrakcyjne), bez pliku na dysku.
Kod: `crates/platform/src/instance.rs`, testy obok niego.

- 5 par uruchomień jednocześnie: za każdym razem jeden proces z widocznym oknem. Między parami proces ubijano, a następny start działał.
- Drugie uruchomienie przy schowanym oknie: kończy się po 0,02 s z kodem 0, a okno pierwszego wraca.
- Start w chwili zamykania pierwszej aplikacji czeka do 30 s, po czym przejmuje blokadę.
- Obok siebie sprawdzono dwie aplikacje z dwoma osobnymi plikami. Domyślnej konfiguracji nie uruchamiano, żeby nie ruszać
  prawdziwych danych; jej osobny klucz i położenie bazy sprawdza test `only_another_settings_file_gets_its_own_state`.
- `uploads.sqlite` domyślnej konfiguracji zostaje na miejscu. Inny plik ustawień ma bazę obok siebie (`test.toml` → `test.uploads.sqlite`)
  i osobny wpis konta w magazynie haseł, więc wylogowanie w teście nie rusza prawdziwego konta.
- Wersji dla Linuksa nie uruchamiano, tylko skompilowano. Jej testy wykona CI.

## 2.3 Start z systemem

**Zakres:** przełącznik w Ustawienia → Aplikacja, domyślnie wyłączony. Windows: wpis `Run` bieżącego użytkownika,
bez uprawnień administratora. Start od razu do zasobnika.

**Pliki:** `crates/platform/`, `crates/core/src/config.rs`, `apps/desktop/ui/settings.slint`

**Gotowe, gdy**
- [ ] Po zalogowaniu aplikacja czeka na grę bez pokazywania okna.
- [ ] Wyłączenie i odinstalowanie usuwają wpis.
- [ ] Przełącznik pokazuje stan z systemu, także po zmianie w Menedżerze zadań.

**Wyniki (22.12.2026).** Kod jest gotowy (`crates/platform/src/windows/autostart.rs`), a kryteria czekają na próby, których agent nie robił:
wylogowania, Menedżera zadań i instalatora. Sprawdzono osobny wpis testowy w prawdziwym kluczu `Run`; po próbie rejestr był taki jak przed nią.

- Aplikacja uruchomiona dokładnie poleceniem z wpisu nie pokazała okna, wykryła program udający grę, nagrywała go i zapisała klip ze skrótu.
- Przełącznik dodaje i usuwa wpis. Usuwa go też `medalcraft-desktop --remove-autostart`; ma to wywołać deinstalator z 4.3.
- Wartość blokady w `StartupApproved` w takim formacie, jaki zapisuje Windows (pierwszy bajt `03`), wyłącza przełącznik w otwartych
  ustawieniach w ciągu 1,6 s, a `02` włącza go z powrotem.
- Stan zna tylko system, więc nie ma go w pliku ustawień. Wpis wskazujący na inną kopię programu liczy się jako wyłączony.
- Gdy pasek zadań nie pojawi się przez minutę od startu, aplikacja pokazuje okno. Na Linuksie przełącznika nie ma.

**Zostało dla człowieka:**
1. Włącz „Start z systemem”, wyloguj się i zaloguj: ma być ikona bez okna, a po starcie gry nagrywanie.
2. Przy otwartych ustawieniach wyłącz i włącz MedalCraft w Menedżerze zadań → Aplikacje autostartu: przełącznik ma się zmienić.
3. W tasku 4.3: po odinstalowaniu w kluczu `Run` nie ma wpisu `MedalCraft`.

## 2.4 Sygnał zapisu klipu w grze

**Stan:** potwierdzenie widać tylko w oknie aplikacji, więc podczas gry nie wiadomo, czy skrót zadziałał.

**Zakres:** krótki dźwięk po zapisie i inny po błędzie, z głośnością i wyłącznikiem; powiadomienie systemowe,
gdy okno jest schowane.

**Uwaga:** przy źródle „Cały system” dźwięk sygnału może trafić do następnego klipu. Sprawdź i opisz to w ustawieniach.

**Pliki:** `apps/desktop/src/gui/`, `crates/core/src/config.rs`, `assets/`

**Gotowe, gdy**
- [ ] W grze na pełnym ekranie sygnał potwierdza zapis i nie zabiera fokusu.
- [x] Naciśnięcie skrótu bez aktywnego nagrywania daje sygnał błędu.

**Wyniki (22.12.2026).** Dźwięki leżą w `assets/sounds/` i powstają ze skryptu `make.py`, więc nie mają obcej licencji.
Odtwarza je `gui/sound.rs`. Ustawienia: Dźwięk → Sygnał zapisu (włączony, głośność 60%, przycisk „Posłuchaj”).

- Sygnał zmierzono nagrywaniem dźwięku systemu przy głośności 20%. Największa głośność nut (pełna skala = 1), dwie próby;
  w tle grał inny dźwięk z komputera:

| Próba | 880 Hz (zapis) | 262 Hz (błąd) |
|---|---|---|
| tło | 0,0005 / 0,0011 | 0,0032 / 0,0026 |
| zapis klipu | 0,0032 / 0,0058 | 0,0038 / 0,0027 |
| skrót bez nagrywania | 0,0005 / 0,0014 | 0,0110 / 0,0077 |
| sygnał wyłączony, skrót bez nagrywania | 0,0007 / 0,0010 | 0,0021 / 0,0037 |

- „Cały system” nagrywa sygnał, więc może on trafić do następnego klipu. „Tylko gra” go nie nagrywa (0,0000 w tej samej chwili).
  Ustawienia mówią o tym przy przełączniku.
- Przez minutę po końcu nagrywania skrót nadal zapisuje końcówkę gry i gra sygnał zapisu. Potem bufor jest czyszczony i skrót daje
  sygnał błędu. Wcześniej stary obraz zostawał w buforze do następnego nagrywania. Sprawdza to `games_trigger_records_saves_and_stops`.
- Przy schowanym oknie zapis i błąd dają też ciche powiadomienie systemowe. Kliknięcie otwiera klip. Sprawdzono je na zastępczym
  pasku zadań, nie w Eksploratorze.

**Wyniki (23.12.2026).** Sygnały nagrane z wirtualnego głośnika, bez innych dźwięków w tle, głośność 50%. Skrót bez nagrywania
zagrał `failed.wav` po ok. 0,1 s, zapis klipu `saved.wav` po ok. 0,2 s. Oba zgadzają się z plikami co do próbki
(podobieństwo 1,000, wzmocnienie 0,25). Koniec długiego nagrania też gra sygnał zapisu.

**Zostało dla człowieka:** w grze na pełnym ekranie naciśnij skrót: ma zabrzmieć sygnał, a gra ma zostać na wierzchu.
Potem schowaj okno i sprawdź, jak powiadomienie wygląda w Windows.
