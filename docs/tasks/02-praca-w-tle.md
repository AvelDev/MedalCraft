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
- [ ] Dwa szybkie uruchomienia dają jeden proces i widoczne okno.
- [ ] Po awarii procesu blokada nie zostaje.
- [ ] Testy z osobnym `MEDALCRAFT_CONFIG` mogą działać obok normalnej aplikacji.

## 2.3 Start z systemem

**Zakres:** przełącznik w Ustawienia → Aplikacja, domyślnie wyłączony. Windows: wpis `Run` bieżącego użytkownika,
bez uprawnień administratora. Start od razu do zasobnika.

**Pliki:** `crates/platform/`, `crates/core/src/config.rs`, `apps/desktop/ui/settings.slint`

**Gotowe, gdy**
- [ ] Po zalogowaniu aplikacja czeka na grę bez pokazywania okna.
- [ ] Wyłączenie i odinstalowanie usuwają wpis.
- [ ] Przełącznik pokazuje stan z systemu, także po zmianie w Menedżerze zadań.

## 2.4 Sygnał zapisu klipu w grze

**Stan:** potwierdzenie widać tylko w oknie aplikacji, więc podczas gry nie wiadomo, czy skrót zadziałał.

**Zakres:** krótki dźwięk po zapisie i inny po błędzie, z głośnością i wyłącznikiem; powiadomienie systemowe,
gdy okno jest schowane.

**Uwaga:** przy źródle „Cały system” dźwięk sygnału może trafić do następnego klipu. Sprawdź i opisz to w ustawieniach.

**Pliki:** `apps/desktop/src/gui/`, `crates/core/src/config.rs`, `assets/`

**Gotowe, gdy**
- [ ] W grze na pełnym ekranie sygnał potwierdza zapis i nie zabiera fokusu.
- [ ] Naciśnięcie skrótu bez aktywnego nagrywania daje sygnał błędu.
