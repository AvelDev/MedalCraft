//! Polish texts built from engine data. Pure code.
use chrono::{DateTime, Datelike, Local, NaiveDate, TimeZone};
use medalcraft_core::{
    audio::{NO_GAME_SOUND, NO_VOICE_TRACK, VOICE_IN_GAME},
    community::CommunityError,
    config::{Settings, StorageSettings},
    detection::Evidence,
    hotkey::{HotkeyAction, HotkeyOwner},
    library::{ClipKind, ClipRecord},
    video::EncoderBackend,
};
use medalcraft_engine::{
    Consent, EngineState, EngineStatus,
    storage::{self, Usage},
};

pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = bytes as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else if v >= 100.0 {
        format!("{v:.0} {}", UNITS[unit])
    } else {
        format!("{v:.1} {}", UNITS[unit]).replace('.', ",")
    }
}

pub fn clips_label(n: usize) -> String {
    plural(n, ["klip", "klipy", "klipów"])
}

/// Name for a group in which there may be screenshots.
pub fn items_label<'a>(items: impl IntoIterator<Item = &'a ClipRecord>) -> String {
    let (mut all, mut pictures) = (0, 0);
    for c in items {
        all += 1;
        pictures += usize::from(c.kind == ClipKind::Screenshot);
    }
    match pictures {
        0 => clips_label(all),
        n if n == all => plural(n, ["zrzut", "zrzuty", "zrzutów"]),
        _ => plural(all, ["element", "elementy", "elementów"]),
    }
}

/// „Bez limitu” or „50 GB”.
pub fn limit(gb: u32) -> String {
    match gb {
        0 => "Bez limitu".into(),
        gb => format!("{gb} GB"),
    }
}

pub fn days(n: u32) -> String {
    if n == 1 {
        "1 dniu".into()
    } else {
        format!("{n} dniach")
    }
}

pub fn disk(u: &Usage) -> String {
    if u.total == 0 {
        return "Nie wiadomo, ile miejsca zostało na dysku.".into();
    }
    let free = format!("Wolne {} z {}.", human_size(u.free), human_size(u.total));
    if u.is_low() {
        return format!("{free} Nowe klipy mogą się nie zapisać.");
    }
    free
}

pub fn space_problem(u: &Usage) -> Option<String> {
    u.is_low()
        .then(|| format!("Na dysku zostało tylko {}.", human_size(u.free)))
}

/// How much can still be recorded; empty when nobody knows.
pub fn time_left(u: &Usage, s: &Settings) -> String {
    if u.total == 0 {
        return String::new();
    }
    let time = match storage::time_left(u.free, s).as_secs() / 60 {
        0..=1 => return "Na długie nagranie nie ma już miejsca.".into(),
        m @ 2..=119 => format!("{m} min"),
        m => format!("{} godz.", m / 60),
    };
    format!("Przy obecnych ustawieniach wystarczy to na około {time} nagrywania.")
}

pub fn trash_note(s: &StorageSettings) -> String {
    if s.auto_delete {
        return format!("Klipy z kosza znikają na zawsze po {}.", days(s.trash_days));
    }
    "Klipy z kosza zostają na dysku, dopóki nie usuniesz ich na zawsze.".into()
}

/// What the automatic clean-up will do, with the names of the first clips.
pub fn cleanup(to_trash: &[ClipRecord], to_purge: &[ClipRecord]) -> String {
    let list = |clips: &[ClipRecord]| {
        let bytes = clips.iter().map(|c| c.size_bytes).sum();
        let mut names: Vec<String> = clips.iter().take(3).map(|c| c.title.clone()).collect();
        if clips.len() > names.len() {
            names.push(format!("i {} więcej", clips.len() - names.len()));
        }
        let (label, size) = (items_label(clips), human_size(bytes));
        format!("{label}, {size} ({})", names.join(", "))
    };
    let mut parts = Vec::new();
    if !to_trash.is_empty() {
        parts.push(format!("Do kosza trafi teraz: {}.", list(to_trash)));
    }
    if !to_purge.is_empty() {
        parts.push(format!("Na zawsze zniknie z kosza: {}.", list(to_purge)));
    }
    if parts.is_empty() {
        return "Po zapisaniu ustawień nic teraz nie zniknie.".into();
    }
    parts.join("\n")
}

pub fn cleaned(trashed: usize, purged: usize) -> String {
    match (trashed, purged) {
        (n, 0) => format!("Limit miejsca: do kosza przeniesiono {}.", clips_label(n)),
        (0, n) => format!("Z kosza usunięto na zawsze {}.", clips_label(n)),
        (t, p) => format!(
            "Do kosza przeniesiono {}, a z kosza usunięto na zawsze {}.",
            clips_label(t),
            clips_label(p)
        ),
    }
}

pub const MICROPHONE_HINT: &str =
    "Nagra 5 sekund, żeby porównać dźwięk bez redukcji i z redukcją. Próbka nie trafia na dysk.";

/// `Ok(false)`: the recording is silent.
pub fn microphone_test(heard: medalcraft_core::Result<bool>) -> String {
    match heard {
        Ok(true) => "Odtwórz obie wersje i porównaj.".into(),
        Ok(false) => "Mikrofon nic nie usłyszał. Sprawdź, czy nie jest wyciszony.".into(),
        Err(e) => format!("Nie udało się nagrać: {}", translate(&e.to_string())),
    }
}

/// Polish plural: 1 klip, 2–4 klipy, 5+ klipów (12–14 use the genitive form).
fn plural(n: usize, [one, few, many]: [&str; 3]) -> String {
    let word = match (n % 10, n % 100) {
        _ if n == 1 => one,
        (2..=4, r) if !(12..=14).contains(&r) => few,
        _ => many,
    };
    format!("{n} {word}")
}

pub fn duration(ms: u64) -> String {
    minutes((ms + 500) / 1000)
}

/// `7:05`, from an hour on `1:07:05`.
pub fn minutes(s: u64) -> String {
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Player clock with tenths of a second.
pub fn clock(seconds: f32) -> String {
    let tenths = (f64::from(seconds.max(0.0)) * 10.0 + 0.001) as u64;
    format!("{},{}", minutes(tenths / 10), tenths % 10)
}

/// What can be heard in a clip.
pub fn tracks(c: &ClipRecord) -> String {
    let names: Vec<String> = c.sounds.iter().map(|s| s.title().to_lowercase()).collect();
    match (&names[..], c.audio_tracks) {
        (_, 0) => "brak".into(),
        ([], 1) => "1 ścieżka".into(),
        ([], n) => format!("{n} ścieżki"),
        ([one], _) => format!("tylko {one}"),
        ([first @ .., last], _) => format!("{} i {last}", first.join(", ")),
    }
}

/// How the encoder that would be used is called on the start screen.
pub fn encoder(backend: EncoderBackend) -> &'static str {
    match backend {
        EncoderBackend::Nvenc => "karta NVIDIA (NVENC)",
        EncoderBackend::Amf => "karta AMD (AMF)",
        EncoderBackend::QuickSync => "układ Intel (Quick Sync)",
        EncoderBackend::Vaapi => "karta graficzna (VAAPI)",
        EncoderBackend::MediaFoundation => "karta graficzna przez Windows (Media Foundation)",
        EncoderBackend::Software => "procesor",
    }
}

/// Why the server with the accounts did not do what was asked.
pub fn community(e: &CommunityError) -> String {
    match e {
        CommunityError::SignedOut => "Sesja wygasła. Zaloguj się ponownie.",
        CommunityError::Cancelled => "",
        CommunityError::NoAnswer => {
            "Przeglądarka nie odpowiedziała w ciągu 5 minut. Spróbuj ponownie."
        }
        CommunityError::Forged => {
            "Odpowiedź z przeglądarki nie pasuje do tego logowania, więc ją odrzucono. Spróbuj ponownie."
        }
        CommunityError::SignIn(kind) => match kind.as_str() {
            "user_count_exceeded" => "Na serwerze nie ma już miejsca na nowe konta.",
            "user_blocked" => "To konto jest zablokowane.",
            _ => "Logowanie nie powiodło się albo zostało przerwane w przeglądarce.",
        },
        CommunityError::Refused(code) => match code.as_str() {
            "deleted" => "Tego konta nie ma już na serwerze.",
            "too_young" => "Społeczność jest dla osób od 16 lat.",
            "terms_changed" => "Regulamin się zmienił. Zaktualizuj aplikację, aby założyć konto.",
            "nick_invalid" => {
                "Nick może mieć od 3 do 20 znaków: litery, cyfry, kropkę, myślnik i podkreślenie."
            }
            "nick_taken" => "Ten nick albo bardzo podobny jest już zajęty.",
            "invite_invalid" => "To zaproszenie jest nieprawidłowe albo wygasło.",
            "invite_used" => "To zaproszenie zostało już użyte.",
            "full" => "Na serwerze nie ma już miejsca na nowe konta.",
            "avatar_invalid" => "Nie można użyć tego pliku jako zdjęcia. Wybierz inny.",
            "no_person" => "Nie ma osoby o takim nicku. Wpisz cały nick, bez skrótów.",
            "yourself" => "To Twój nick.",
            "already_friends" => "Już jesteście znajomymi.",
            "already_sent" => "Zaproszenie do tej osoby już czeka na odpowiedź.",
            "blocked_by_you" => "Ta osoba jest przez Ciebie zablokowana. Najpierw ją odblokuj.",
            "friends_full" => "Masz już 50 znajomych. Więcej się nie zmieści.",
            "their_friends_full" => "Ta osoba ma już najwięcej znajomych, ile można.",
            "sent_full" => "20 Twoich zaproszeń czeka na odpowiedź. Cofnij któreś, żeby wysłać następne.",
            "their_inbox_full" => "Ta osoba ma za dużo zaproszeń bez odpowiedzi. Spróbuj później.",
            "too_often" => "Za dużo prób. Spróbuj ponownie później.",
            _ => "Serwer nie wykonał polecenia. Spróbuj ponownie później.",
        },
        CommunityError::Offline(_) => {
            "Serwer społeczności nie odpowiada. Sprawdź połączenie z siecią."
        }
        CommunityError::Limit => {
            "Społeczność wykorzystała swój darmowy limit. Spróbuj ponownie później."
        }
        CommunityError::Unexpected(_) => {
            "To nie wygląda na serwer społeczności. Sprawdź adres i projekt."
        }
        CommunityError::Local(e) => return translate(&e.to_string()),
    }
    .into()
}

/// Where FFmpeg was expected.
pub fn no_ffmpeg(s: &Settings) -> String {
    let variable = std::env::var(medalcraft_runtime::ENV_FFMPEG).unwrap_or_default();
    if !s.ffmpeg.path.as_os_str().is_empty() {
        format!(
            "Nie ma pliku wybranego w ustawieniach: {}",
            s.ffmpeg.path.display()
        )
    } else if !variable.is_empty() {
        format!("Nie ma pliku ze zmiennej MEDALCRAFT_FFMPEG: {variable}")
    } else {
        "Nie ma go w folderze programu ani w PATH.".into()
    }
}

/// What keeps a global hotkey from working.
pub fn hotkey_problem(s: &EngineStatus) -> Option<String> {
    let text = match s.hotkeys_by {
        HotkeyOwner::Application => return hotkey_problems(s).into_iter().next(),
        HotkeyOwner::Asked => {
            "System pyta o skróty w osobnym oknie. Zadziałają po jego zatwierdzeniu."
        }
        HotkeyOwner::Desktop { .. } if s.hotkey.is_none() => {
            "Skrót zapisu klipu nie ma klawiszy. Zmień to w Ustawienia → Skróty i długość."
        }
        // The settings explain what to do instead; it is not a fault.
        HotkeyOwner::Desktop { .. } | HotkeyOwner::Nobody => return None,
    };
    Some(text.into())
}

/// Every key of the application that does not work.
pub fn hotkey_problems(s: &EngineStatus) -> Vec<String> {
    let known = |e: &str| {
        if let Some((_, hotkey)) = e.split_once("has no key for the hotkey ") {
            return Some(format!("Ta klawiatura nie ma klawisza {hotkey}."));
        }
        let e = e.split_once("hotkey ")?.1;
        if let Some((hotkey, _)) = e.split_once(" is taken") {
            return Some(format!("Skrót {hotkey} jest zajęty przez inny program."));
        }
        let (hotkey, why) = e.split_once(" is unavailable: ")?;
        Some(format!("Skrót {hotkey} nie działa: {why}"))
    };
    let clip = s.hotkey_error.iter().map(|e| ("", e));
    let others = s.hotkey_problems.iter().map(|(action, e)| {
        let name = match action {
            HotkeyAction::ToggleRecording => " długiego nagrania",
            HotkeyAction::TakeScreenshot => " zrzutu ekranu",
            HotkeyAction::AddMark => " znacznika",
            HotkeyAction::SaveClip => " zapisu klipu",
        };
        (name, e)
    });
    clip.chain(others)
        .map(|(name, e)| known(e).unwrap_or_else(|| format!("Skrót{name} nie działa: {e}")))
        .collect()
}

pub fn local(unix_ms: u64) -> Option<DateTime<Local>> {
    Local.timestamp_millis_opt(unix_ms as i64).single()
}

/// Heading of a day in the library.
pub fn day(date: NaiveDate, today: NaiveDate) -> String {
    const MONTHS: [&str; 12] = [
        "stycznia",
        "lutego",
        "marca",
        "kwietnia",
        "maja",
        "czerwca",
        "lipca",
        "sierpnia",
        "września",
        "października",
        "listopada",
        "grudnia",
    ];
    match (today - date).num_days() {
        0 => "Dzisiaj".into(),
        1 => "Wczoraj".into(),
        _ => {
            let text = format!("{} {}", date.day(), MONTHS[date.month0() as usize]);
            if date.year() == today.year() {
                text
            } else {
                format!("{text} {}", date.year())
            }
        }
    }
}

pub fn when(unix_ms: u64, now: DateTime<Local>) -> String {
    let Some(t) = local(unix_ms) else {
        return String::new();
    };
    match (now.date_naive() - t.date_naive()).num_days() {
        0 => t.format("%H:%M").to_string(),
        1 => t.format("wczoraj %H:%M").to_string(),
        _ => t.format("%d.%m.%Y").to_string(),
    }
}

pub const NO_FOLDER: &str = "Folder klipów jest niedostępny. Sprawdź, czy dysk jest podłączony.";

/// Warnings of the engine are English log texts with stable beginnings.
pub fn translate(message: &str) -> String {
    // „2 of 10: ” before the first of the errors.
    if let Some((counts, rest)) = message.split_once(": ")
        && let Some((failed, all)) = counts.split_once(" of ")
        && failed.parse::<usize>().and(all.parse::<usize>()).is_ok()
    {
        return format!("Nie udało się {failed} z {all}. {}", translate(rest));
    }
    if let Some(playing) = message.strip_prefix(NO_GAME_SOUND) {
        let start = "Nie znajduję dźwięku gry, więc go nie nagrywam.";
        let end = "Możesz wybrać „Cały system” w Ustawienia → Dźwięk.";
        return if playing.is_empty() {
            format!("{start} Teraz nic nie gra.")
        } else {
            format!("{start} Teraz słychać: {playing}. {end}")
        };
    }
    if let Some(others) = message.strip_prefix(VOICE_IN_GAME) {
        return format!(
            "Z dźwięku gry mogę pominąć tylko jeden program do rozmów. Nagrywa się z nią też: {others}."
        );
    }
    const PREFIXES: &[(&str, &str)] = &[
        (
            "not enough free disk space to save",
            "Na dysku brakuje miejsca.",
        ),
        (
            "cannot delete prepared files: ",
            "Nie usunięto plików roboczych: ",
        ),
        (
            "not enough free disk space to record",
            "Na dysku brakuje miejsca.",
        ),
        ("capture did not start: ", "Nagrywanie nie ruszyło: "),
        (
            "format error: the recording is empty",
            "Nie nagrało się nic.",
        ),
        (
            "game window capture failed, recording the display instead: ",
            "Nie udało się nagrać okna gry, więc nagrywam cały ekran: ",
        ),
        ("cannot import ", "Nie zaimportowano pliku "),
        ("cannot delete clip: ", "Nie usunięto klipu: "),
        ("nothing to save again", "Tego klipu nie ma już w pamięci."),
        ("cannot create clip file: ", ""),
        ("cannot save the copy: ", "Nie zapisano nowego klipu: "),
        ("cannot prepare the clip: ", "Nie przygotowano klipu: "),
        ("cannot create the link: ", "Nie utworzono linku: "),
        (
            "cannot queue upload: ",
            "Nie dodano klipu do kolejki wysyłania: ",
        ),
        ("cannot upload ", "Nie przesłano klipu "),
        ("cannot cancel the upload: ", "Nie anulowano wysyłania: "),
        (
            "cannot read clip library: not found: the clip folder",
            NO_FOLDER,
        ),
        (
            "cannot read clip library: ",
            "Nie można odczytać folderu klipów: ",
        ),
        (
            "the clip is already being prepared",
            "Ten klip jest już przygotowywany.",
        ),
        (
            "the clip is being uploaded; rename it afterwards",
            "Ten klip jest właśnie wysyłany. Zmień nazwę po zakończeniu.",
        ),
        (
            "the clip cannot be uploaded now",
            "Tego klipu nie można teraz wysłać.",
        ),
        (
            "clip queued; sign in to start uploading",
            "Klip czeka w kolejce. Zaloguj się do Google Drive w ustawieniach.",
        ),
        (
            "cloud uploads are disabled in settings",
            "Wysyłanie do Google Drive jest wyłączone w ustawieniach.",
        ),
        ("cloud uploads disabled: ", "Google Drive niedostępny: "),
        ("sign-in failed: ", "Logowanie nie powiodło się: "),
        ("sign-out failed: ", "Wylogowanie nie powiodło się: "),
        (
            "game detection unavailable: ",
            "Wykrywanie gier nie działa: ",
        ),
        (
            "audio unavailable, recording video only: ",
            "Nagrywam bez dźwięku: ",
        ),
        (
            "PipeWire does not answer",
            "PipeWire nie odpowiada, więc nie nagrywam dźwięku gry.",
        ),
        (
            "recording the sound of the whole system: no game is known",
            "Nagrywam dźwięk całego systemu, bo nie widzę gry.",
        ),
        (
            "recording the sound of the whole system: it is not supported here",
            "Nagrywam dźwięk całego systemu, bo ten system nie pozwala nagrać samej gry.",
        ),
        ("settings rejected: ", "Ustawienia odrzucone: "),
        (
            "the clip folder change applies after restarting MedalCraft",
            "Nowy folder klipów zadziała po ponownym uruchomieniu aplikacji.",
        ),
        ("cannot restore clip: ", "Nie przywrócono klipu: "),
        ("cannot rename clip: ", "Nie zmieniono nazwy: "),
        ("cannot empty the trash: ", "Nie opróżniono kosza: "),
        ("cannot change clip: ", "Nie zapisano zmiany klipu: "),
        ("cannot create album: ", "Nie utworzono albumu: "),
        ("cannot delete album: ", "Nie usunięto albumu: "),
        ("clip export failed: ", ""),
    ];
    PREFIXES
        .iter()
        .find_map(|(en, pl)| {
            let rest = message.strip_prefix(en)?;
            // A whole sentence does not need the details.
            if pl.ends_with('.') {
                return Some((*pl).to_owned());
            }
            Some(format!("{pl}{}", translate_cause(rest)))
        })
        .unwrap_or_else(|| translate_cause(message))
}

/// Replace the end of a message from a known cause on; what precedes it, such as a file
/// name, stays.
fn translate_cause(message: &str) -> String {
    const BAD_DISK: &str = "Dysk lub folder jest niedostępny.";
    const LONG_PATH: &str = "Ścieżka do pliku jest za długa. Wybierz folder bliżej początku dysku.";
    const CAUSES: &[(&str, &str)] = &[
        (
            "invalid configuration: community.server and community.project",
            "Podaj adres serwera i projekt albo zostaw oba pola puste.",
        ),
        (
            "invalid configuration: community.server needs https://",
            "Adres serwera musi zaczynać się od https://.",
        ),
        (
            "invalid configuration: community.server",
            "To nie jest adres serwera. Przykład: https://example.com/v1.",
        ),
        (
            "invalid configuration: community.project",
            "To nie jest identyfikator projektu.",
        ),
        (
            "backend failure: audio source SystemOutput failed: no audio output \"",
            "Nie ma urządzenia ze zmiennej MEDALCRAFT_TEST_AUDIO_OUTPUT.",
        ),
        (
            "unsupported capability: no hardware ",
            "Karta graficzna nie koduje tu wideo. Możesz włączyć Ustawienia → Nagrywanie → Procesor jako zapas.",
        ),
        (
            "unsupported capability: the clip is too long for this file size",
            "Ten klip jest za długi na taki rozmiar pliku. Przytnij go albo wybierz większy limit.",
        ),
        (
            "unsupported capability: the file is still larger than the limit",
            "Nie udało się zmieścić klipu w limicie. Przytnij go albo wybierz większy limit.",
        ),
        (
            "unsupported capability: the GIF is still larger than the limit",
            "Nie udało się zmieścić GIF-a w limicie. Wybierz krótszy fragment albo większy limit.",
        ),
        (
            "unsupported capability: this program is not FFmpeg",
            if cfg!(windows) {
                "To nie jest FFmpeg. Wskaż plik ffmpeg.exe."
            } else {
                "To nie jest FFmpeg. Wskaż plik programu ffmpeg."
            },
        ),
        (
            "unsupported capability: this FFmpeg cannot capture the screen",
            "Ta wersja FFmpeg nie umie nagrywać ekranu. Potrzebna jest 8.1 lub nowsza.",
        ),
        (
            "backend failure: the microphone gave no sound",
            "Mikrofon nie wysłał dźwięku.",
        ),
        (
            "backend failure: no picture to take",
            "Nie ma obrazu do zapisania. Okno gry może być zminimalizowane.",
        ),
        ("nothing to save yet: ", "Nic nie jest teraz nagrywane."),
        (
            "format error: no video",
            "Plik jest uszkodzony albo nie zawiera obrazu.",
        ),
        (
            "format error: unreadable picture",
            "Nie można odczytać obrazu. Plik jest uszkodzony albo ma nieobsługiwany format.",
        ),
        (
            "unsupported capability: this file type",
            "Możesz zaimportować pliki MP4, MKV, WebM i MOV.",
        ),
        (
            "invalid state: the clip is being prepared or uploaded",
            "Ten klip jest właśnie przygotowywany albo wysyłany. Poczekaj na koniec albo to anuluj.",
        ),
        ("not found: the clip folder", NO_FOLDER),
        (
            "permission denied: the clip folder",
            "Brak prawa zapisu w folderze klipów. Wybierz inny w Ustawienia → Magazyn.",
        ),
        ("not found: clip ", "Nie ma już tego klipu na dysku."),
        ("storage: a clip named ", "Inny klip ma już taką nazwę."),
        ("storage: album name is empty", "Wpisz nazwę albumu."),
        ("storage: album ", "Taki album już jest."),
        (
            "not found: ffmpeg",
            "Brakuje programu FFmpeg. Wskażesz go w Ustawienia → Diagnostyka.",
        ),
        (
            "backend failure: ffmpeg stopped responding",
            "FFmpeg przestał odpowiadać.",
        ),
        ("capture source ended", "Obraz do nagrania zniknął."),
        (
            "unsupported capability: this desktop has no screen sharing portal",
            "To środowisko nie udostępnia ekranu programom. Zainstaluj xdg-desktop-portal z dodatkiem dla swojego pulpitu albo zaloguj się do sesji X11.",
        ),
        (
            "unsupported capability: this desktop does not share such a source",
            "To środowisko nie udostępnia wybranego źródła. Zmień je w Ustawienia → Nagrywanie → Źródło obrazu.",
        ),
        (
            "permission denied: the screen was not shared",
            "Nie nagrywam, bo system nie dostał zgody na pokazanie ekranu. Wybierz „Zacznij nagrywać” w menu na górze okna, a zapyta ponownie.",
        ),
        (
            "permission denied: the desktop ended the sharing",
            "Nie nagrywam, bo udostępnianie ekranu zostało zakończone. Wybierz „Zacznij nagrywać” w menu na górze okna, żeby wrócić do nagrywania.",
        ),
        (
            NO_VOICE_TRACK,
            "Rozmowa nagrywa się razem z grą, bo tutaj nie da się jej oddzielić.",
        ),
        ("gfxcapture", "Windows nie udostępnił obrazu okna."),
        ("network: ", "Brak połączenia z siecią."),
    ];
    // FFmpeg's text, which may follow its other complaints.
    if message.contains("No space left on device") {
        let at = message.find("backend failure: ").unwrap_or(0);
        return format!("{}Na dysku brakuje miejsca.", &message[..at]);
    }
    // Error codes of the system; the text next to them is in its language.
    if let Some(at) = message.find("I/O: ") {
        #[cfg(not(windows))]
        let known = [
            ("(os error 28)", "Na dysku brakuje miejsca."),
            ("(os error 122)", "Na dysku brakuje miejsca."),
            ("(os error 13)", "Brak dostępu do pliku lub folderu."),
            ("(os error 30)", "Brak dostępu do pliku lub folderu."),
            ("(os error 2)", "Pliku nie ma już na dysku."),
            ("(os error 5)", BAD_DISK),
            ("(os error 36)", LONG_PATH),
        ];
        #[cfg(windows)]
        let known = [
            ("(os error 112)", "Na dysku brakuje miejsca."),
            ("(os error 39)", "Na dysku brakuje miejsca."),
            ("(os error 32)", "Plik jest używany przez inny program."),
            ("(os error 5)", "Brak dostępu do pliku lub folderu."),
            ("(os error 2)", "Pliku nie ma już na dysku."),
            ("(os error 33)", "Plik jest używany przez inny program."),
            ("(os error 19)", "Dysk jest tylko do odczytu."),
            ("(os error 206)", LONG_PATH),
            ("(os error 3)", BAD_DISK),
            ("(os error 21)", BAD_DISK),
            ("(os error 53)", BAD_DISK),
            ("(os error 59)", BAD_DISK),
            ("(os error 64)", BAD_DISK),
            ("(os error 433)", BAD_DISK),
            ("(os error 1117)", BAD_DISK),
            ("(os error 1167)", BAD_DISK),
        ];
        if let Some((_, pl)) = known.iter().find(|(code, _)| message.contains(code)) {
            return format!("{}{pl}", &message[..at]);
        }
    }
    CAUSES
        .iter()
        .find_map(|(en, pl)| message.find(en).map(|at| format!("{}{pl}", &message[..at])))
        .unwrap_or_else(|| message.to_owned())
}

/// Why a program counts as a game.
pub fn why(evidence: Evidence) -> &'static str {
    match evidence {
        Evidence::Added => "Dodana przez Ciebie",
        Evidence::Known => "Lista znanych gier",
        Evidence::Steam => "Biblioteka Steam",
        Evidence::Epic => "Biblioteka Epic Games",
        Evidence::Gog => "Biblioteka GOG",
        Evidence::Xbox => "Biblioteka Xbox",
        Evidence::Riot => "Biblioteka Riot Games",
        Evidence::Ubisoft => "Biblioteka Ubisoft",
        Evidence::Ea => "Biblioteka EA",
        Evidence::BattleNet => "Biblioteka Battle.net",
        Evidence::Heroic => "Biblioteka Heroic",
        Evidence::Lutris => "Biblioteka Lutris",
        Evidence::Windows => "Windows uznaje ją za grę",
        Evidence::Engine => "Ma pliki silnika gier",
    }
}

/// (kind, text) of the recorder state.
pub fn state(s: &EngineStatus) -> (&'static str, String) {
    use medalcraft_core::config::Trigger;
    match s.state() {
        EngineState::Idle if s.consent == Consent::Refused => ("idle", "Nie nagrywam".into()),
        EngineState::AwaitingPermission if s.consent == Consent::Asked => {
            ("starting", "Czekam na zgodę".into())
        }
        EngineState::Idle => (
            "idle",
            if s.settings.detection.trigger == Trigger::Games {
                "Czekam na grę".into()
            } else {
                "Nie nagrywam".into()
            },
        ),
        EngineState::AwaitingPermission => ("starting", "Uruchamiam nagrywanie".into()),
        EngineState::Capturing => ("rec", "Nagrywam".into()),
        EngineState::Saving => ("saving", "Zapisuję klip".into()),
        EngineState::Stopping => ("idle", "Zatrzymuję nagrywanie".into()),
        EngineState::Faulted(m) => ("error", format!("Nagrywanie nie działa: {}", translate(&m))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_times_and_sizes() {
        assert_eq!(clock(7.4), "0:07,4");
        assert_eq!(clock(83.04), "1:23,0");
        assert_eq!(duration(59_700), "1:00");
        assert_eq!(duration(3_725_000), "1:02:05");
        assert_eq!(clock(3_725.5), "1:02:05,5");
        assert_eq!(human_size(1_572_864), "1,5 MB");
        assert_eq!(human_size(12), "12 B");
    }

    #[test]
    fn counts_clips_and_screenshots() {
        let of = |kind| ClipRecord {
            kind,
            ..ClipRecord::default()
        };
        let (clip, shot) = (of(ClipKind::Recording), of(ClipKind::Screenshot));
        assert_eq!(items_label([&clip, &clip]), "2 klipy");
        assert_eq!(items_label(vec![&shot; 5]), "5 zrzutów");
        assert_eq!(items_label([&clip, &shot]), "2 elementy");
    }

    #[test]
    fn describes_the_clean_up() {
        let clips: Vec<ClipRecord> = (1..=5)
            .map(|n| ClipRecord {
                title: format!("K{n}"),
                size_bytes: 1 << 20,
                ..ClipRecord::default()
            })
            .collect();
        assert_eq!(
            cleanup(&clips, &clips[..1]),
            "Do kosza trafi teraz: 5 klipów, 5,0 MB (K1, K2, K3, i 2 więcej).\n\
             Na zawsze zniknie z kosza: 1 klip, 1,0 MB (K1)."
        );
        assert!(cleanup(&[], &[]).contains("nic"));
        let full = "clip export failed: backend failure: ffmpeg stdin: pipe; ffmpeg: x: No space left on device";
        assert_eq!(translate(full), "Na dysku brakuje miejsca.");
    }

    #[test]
    fn names_days() {
        let today = NaiveDate::from_ymd_opt(2026, 1, 2).unwrap();
        let at = |y, m, d| day(NaiveDate::from_ymd_opt(y, m, d).unwrap(), today);
        assert_eq!(at(2026, 1, 2), "Dzisiaj");
        assert_eq!(at(2026, 1, 1), "Wczoraj");
        assert_eq!(at(2025, 12, 24), "24 grudnia 2025");
    }

    #[test]
    fn translates_known_warnings_only() {
        assert_eq!(
            translate("cannot import \"a.mp4\": format error: no video"),
            "Nie zaimportowano pliku \"a.mp4\": Plik jest uszkodzony albo nie zawiera obrazu."
        );
        let full = if cfg!(windows) { 112 } else { 28 };
        assert_eq!(
            translate(&format!(
                "cannot import \"a.mkv\": I/O: There is not enough space (os error {full})"
            )),
            "Nie zaimportowano pliku \"a.mkv\": Na dysku brakuje miejsca."
        );
        assert_eq!(
            translate("nothing to save yet: invalid state: replay buffer has no video yet"),
            "Nic nie jest teraz nagrywane."
        );
        assert_eq!(translate("something new"), "something new");
        assert_eq!(
            translate("2 of 10: cannot delete clip: not found: clip \"a\""),
            "Nie udało się 2 z 10. Nie usunięto klipu: Nie ma już tego klipu na dysku."
        );
        assert_eq!(
            translate("cannot read clip library: not found: the clip folder: x (os error 3)"),
            NO_FOLDER
        );
        assert_eq!(
            translate("cannot rename clip: storage: a clip named \"Ą\" already exists"),
            "Nie zmieniono nazwy: Inny klip ma już taką nazwę."
        );
        let mut s = EngineStatus {
            hotkey_error: Some("hotkey F8 is taken: x".into()),
            ..EngineStatus::default()
        };
        assert_eq!(
            hotkey_problems(&s),
            ["Skrót F8 jest zajęty przez inny program."]
        );
        s.hotkey_error = Some("hotkey F8 is unavailable: no access".into());
        assert_eq!(hotkey_problems(&s), ["Skrót F8 nie działa: no access"]);
        let gone = medalcraft_core::audio::no_test_output("x");
        assert_eq!(
            translate(&format!(
                "audio unavailable, recording video only: backend failure: audio source SystemOutput failed: {gone}"
            )),
            "Nagrywam bez dźwięku: Nie ma urządzenia ze zmiennej MEDALCRAFT_TEST_AUDIO_OUTPUT."
        );
        // The texts of the errors themselves, not copies of them.
        let none = medalcraft_core::video::select_encoder(
            medalcraft_core::config::EncoderChoice::AutoHardware,
            medalcraft_core::media::Codec::H264,
            false,
            &[],
        );
        assert!(
            translate(&none.unwrap_err().to_string()).starts_with("Karta graficzna nie koduje")
        );
        assert_eq!(
            translate(&format!("{NO_GAME_SOUND}Discord, Firefox")),
            "Nie znajduję dźwięku gry, więc go nie nagrywam. Teraz słychać: Discord, Firefox. \
             Możesz wybrać „Cały system” w Ustawienia → Dźwięk."
        );
        assert_eq!(
            translate(&format!("{VOICE_IN_GAME}Zoom")),
            "Z dźwięku gry mogę pominąć tylko jeden program do rozmów. Nagrywa się z nią też: Zoom."
        );
        assert!(translate(NO_VOICE_TRACK).starts_with("Rozmowa nagrywa się razem z grą"));
        let silent = medalcraft_core::Error::backend("the microphone gave no sound");
        assert_eq!(
            translate(&silent.to_string()),
            "Mikrofon nie wysłał dźwięku."
        );
    }
}
