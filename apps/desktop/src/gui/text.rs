//! Texts built from engine data, in the language of the user. Pure code.
use super::lang::{self, text_id, tr, trn};
use chrono::{DateTime, Datelike, Local, NaiveDate, TimeZone};
use medalcraft_core::{
    audio::{
        NO_GAME_SOUND, NO_PROGRAM_TRACKS, NO_VOICE_TRACK, SHARED_SOUND, SOUND_IS_MISSING,
        VOICE_IN_GAME,
    },
    community::CommunityError,
    config::{SIZE_RANGE, Settings, StorageSettings},
    detection::Evidence,
    hotkey::{HotkeyAction, HotkeyOwner},
    library::{ClipKind, ClipRecord},
    media::Sound,
    programs::Category,
    video::{EncoderBackend, NO_AV1},
};
use medalcraft_engine::{
    CameraStatus, Consent, EngineState, EngineStatus, NoCamera, NoSecond, SecondStatus,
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
        lang::decimal(&format!("{v:.1} {}", UNITS[unit]))
    }
}

pub fn clips_label(n: usize) -> String {
    trn!("{n} clip", "{n} clips", n)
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
        n if n == all => trn!("{n} screenshot", "{n} screenshots", n),
        _ => trn!("{n} item", "{n} items", all),
    }
}

/// “No limit” or “50 GB”.
pub fn limit(gb: u32) -> String {
    match gb {
        0 => tr!("No limit").into(),
        gb => format!("{gb} GB"),
    }
}

/// Why a size written by hand cannot be used.
pub fn wrong_size() -> String {
    tr!(
        "Enter a whole number from {from} to {to}.",
        from = SIZE_RANGE.start(),
        to = SIZE_RANGE.end()
    )
}

/// After “after”: some languages need another form there.
pub fn days(n: u32) -> String {
    trn!("after" => "{n} day", "{n} days", n as usize)
}

pub fn disk(u: &Usage) -> String {
    if u.total == 0 {
        return tr!("It is not known how much disk space is left.").into();
    }
    let free = tr!(
        "Free: {free} of {all}.",
        free = human_size(u.free),
        all = human_size(u.total)
    );
    if u.is_low() {
        return format!("{free} {}", tr!("New clips may not be saved."));
    }
    free
}

pub fn space_problem(u: &Usage) -> Option<String> {
    u.is_low()
        .then(|| tr!("Only {free} left on the disk.", free = human_size(u.free)))
}

/// How much can still be recorded; empty when nobody knows.
pub fn time_left(u: &Usage, s: &Settings) -> String {
    if u.total == 0 {
        return String::new();
    }
    match storage::time_left(u.free, s).as_secs() / 60 {
        0..=1 => tr!("There is no space left for a long recording.").into(),
        m @ 2..=119 => tr!(
            "With the current settings this is enough for about {minutes} min of recording.",
            minutes = m
        ),
        m => tr!(
            "With the current settings this is enough for about {hours} h of recording.",
            hours = m / 60
        ),
    }
}

pub fn trash_note(s: &StorageSettings) -> String {
    if s.auto_delete {
        return tr!(
            "Clips in the trash are deleted permanently after {time}.",
            time = days(s.trash_days)
        );
    }
    tr!("Clips in the trash stay on the disk until you delete them permanently.").into()
}

/// What the automatic clean-up will do, with the names of the first clips.
pub fn cleanup(to_trash: &[ClipRecord], to_purge: &[ClipRecord]) -> String {
    let list = |clips: &[ClipRecord]| {
        let bytes = clips.iter().map(ClipRecord::bytes).sum();
        let mut names: Vec<String> = clips.iter().take(3).map(|c| c.title.clone()).collect();
        if clips.len() > names.len() {
            names.push(tr!("and {count} more", count = clips.len() - names.len()));
        }
        let (label, size) = (items_label(clips), human_size(bytes));
        format!("{label}, {size} ({})", names.join(", "))
    };
    let mut parts = Vec::new();
    if !to_trash.is_empty() {
        parts.push(tr!(
            "Going to the trash now: {clips}.",
            clips = list(to_trash)
        ));
    }
    if !to_purge.is_empty() {
        parts.push(tr!(
            "Deleted permanently from the trash: {clips}.",
            clips = list(to_purge)
        ));
    }
    if parts.is_empty() {
        return tr!("Nothing is deleted now when you save the settings.").into();
    }
    parts.join("\n")
}

pub fn cleaned(trashed: usize, purged: usize) -> String {
    match (trashed, purged) {
        (n, 0) => tr!(
            "Space limit. Moved to the trash: {clips}.",
            clips = clips_label(n)
        ),
        (0, n) => tr!(
            "Permanently deleted from the trash: {clips}.",
            clips = clips_label(n)
        ),
        (t, p) => tr!(
            "Moved to the trash: {moved}. Permanently deleted from it: {deleted}.",
            moved = clips_label(t),
            deleted = clips_label(p)
        ),
    }
}

pub fn microphone_hint() -> &'static str {
    tr!(
        "Records 5 seconds, so you can compare the sound without and with the reduction. The sample is not written to the disk."
    )
}

/// `Ok(false)`: the recording is silent.
pub fn microphone_test(heard: medalcraft_core::Result<bool>) -> String {
    match heard {
        Ok(true) => tr!("Play both versions and compare.").into(),
        Ok(false) => tr!("The microphone heard nothing. Check that it is not muted.").into(),
        Err(e) => tr!("Recording failed: {why}", why = translate(&e.to_string())),
    }
}

pub fn duration(ms: u64) -> String {
    minutes((ms + 500) / 1000)
}

/// A chosen length, short in every language: `45 s`, `2 min`, `1 min 30 s`.
pub fn length(seconds: u32) -> String {
    let minutes = tr!("{minutes} min", minutes = seconds / 60);
    let rest = tr!("{seconds} s", seconds = seconds % 60);
    match (seconds / 60, seconds % 60) {
        (0, _) => rest,
        (_, 0) => minutes,
        _ => format!("{minutes} {rest}"),
    }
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
    lang::decimal(&format!("{}.{}", minutes(tenths / 10), tenths % 10))
}

/// What can be heard in a clip.
pub fn tracks(c: &ClipRecord) -> String {
    let mut names: Vec<&str> = Vec::new();
    for sound in &c.sounds {
        let category = match sound {
            Sound::Program(n) => c.programs.get(usize::from(*n)).map(|p| p.category),
            _ => None,
        };
        let name = heard(*sound, category.unwrap_or_default());
        if !names.contains(&name) {
            names.push(name);
        }
    }
    match (&names[..], c.audio_tracks) {
        (_, 0) => tr!("heard" => "none").into(),
        ([], n) => trn!("{n} track", "{n} tracks", n as usize),
        ([one], _) => tr!("only {sound}", sound = one),
        ([first @ .., last], _) => tr!(
            "{sounds} and {last}",
            sounds = first.join(", "),
            last = last
        ),
    }
}

/// Inside a sentence. `Sound::title` is written into files, so it is never translated.
fn heard(sound: Sound, program: Category) -> &'static str {
    match (sound, program) {
        (Sound::Microphone, _) => tr!("heard" => "microphone"),
        (Sound::Game, _) | (_, Category::Game) => tr!("heard" => "game"),
        (Sound::Voice, _) | (_, Category::Voice) => tr!("heard" => "voice chat"),
        (_, Category::Music) => tr!("heard" => "music"),
        (_, Category::Browser) => tr!("heard" => "browser"),
        (_, Category::Other) => tr!("heard" => "other programs"),
    }
}

/// Name of a track in the editor.
pub fn sound(sound: Sound) -> &'static str {
    match sound {
        Sound::Game => tr!("Game"),
        Sound::Voice => tr!("Voice chat"),
        Sound::Microphone => tr!("Microphone"),
        // The lanes know its name.
        Sound::Program(_) => tr!("Other programs"),
    }
}

/// How the encoder that would be used is called on the start screen.
pub fn encoder(backend: EncoderBackend) -> &'static str {
    match backend {
        EncoderBackend::Nvenc => tr!("NVIDIA graphics card (NVENC)"),
        EncoderBackend::Amf => tr!("AMD graphics card (AMF)"),
        EncoderBackend::QuickSync => tr!("Intel graphics (Quick Sync)"),
        EncoderBackend::Vaapi => tr!("graphics card (VAAPI)"),
        EncoderBackend::MediaFoundation => tr!("graphics card through Windows (Media Foundation)"),
        EncoderBackend::Software => tr!("processor"),
    }
}

/// Why the server with the accounts did not do what was asked.
pub fn community(e: &CommunityError) -> String {
    match e {
        CommunityError::SignedOut => tr!("The session has expired. Sign in again."),
        CommunityError::Cancelled => "",
        CommunityError::NoAnswer => {
            tr!("The browser did not answer within 5 minutes. Try again.")
        }
        CommunityError::Forged => {
            tr!("The answer from the browser does not match this sign-in, so it was refused. Try again.")
        }
        CommunityError::SignIn(kind) => match kind.as_str() {
            "user_count_exceeded" => tr!("The server has no room for new accounts."),
            "user_blocked" => tr!("This account is blocked."),
            _ => tr!("The sign-in failed or was cancelled in the browser."),
        },
        CommunityError::Refused(code) => match code.as_str() {
            "deleted" => tr!("This account is no longer on the server."),
            "too_young" => tr!("The community is for people aged 16 or over."),
            "terms_changed" => tr!("The terms have changed. Update the app to create an account."),
            "nick_invalid" => {
                tr!("A nickname can have 3 to 20 characters: letters, digits, a dot, a hyphen and an underscore.")
            }
            "nick_taken" => tr!("This nickname or a very similar one is already taken."),
            "invite_invalid" => tr!("This invitation is invalid or has expired."),
            "invite_used" => tr!("This invitation has already been used."),
            "full" => tr!("The server has no room for new accounts."),
            "avatar_invalid" => tr!("This file cannot be used as a picture. Choose another one."),
            "no_person" => tr!("Nobody has this nickname. Type the whole nickname."),
            "yourself" => tr!("This is your own nickname."),
            "already_friends" => tr!("You are already friends."),
            "already_sent" => tr!("Your invitation to this person is already waiting for an answer."),
            "blocked_by_you" => tr!("You have blocked this person. Unblock them first."),
            "friends_full" => tr!("You already have 50 friends, which is the maximum."),
            "their_friends_full" => tr!("This person already has the maximum number of friends."),
            "sent_full" => tr!("20 of your invitations are waiting for an answer. Withdraw one to send another."),
            "their_inbox_full" => tr!("This person has too many unanswered invitations. Try later."),
            "too_often" => tr!("Too many attempts. Try again later."),
            _ => tr!("The server could not do this. Try again later."),
        },
        CommunityError::Offline(_) => {
            tr!("The community server does not answer. Check your network connection.")
        }
        CommunityError::Limit => {
            tr!("The community has used up its free limit. Try again later.")
        }
        CommunityError::Unexpected(_) => {
            tr!("This does not look like a community server. Check the address and the project.")
        }
        CommunityError::Local(e) => return translate(&e.to_string()),
    }
    .into()
}

/// Where FFmpeg was expected.
pub fn no_ffmpeg(s: &Settings) -> String {
    let variable = std::env::var(medalcraft_runtime::ENV_FFMPEG).unwrap_or_default();
    if !s.ffmpeg.path.as_os_str().is_empty() {
        tr!(
            "The file chosen in the settings does not exist: {file}",
            file = s.ffmpeg.path.display()
        )
    } else if !variable.is_empty() {
        tr!(
            "The file from the variable MEDALCRAFT_FFMPEG does not exist: {file}",
            file = variable
        )
    } else {
        tr!("It is neither in the program folder nor in PATH.").into()
    }
}

/// What keeps a global hotkey from working.
pub fn hotkey_problem(s: &EngineStatus) -> Option<String> {
    let text = match s.hotkeys_by {
        HotkeyOwner::Application => return hotkey_problems(s).into_iter().next(),
        HotkeyOwner::Asked => {
            tr!(
                "The system asks about the shortcuts in a separate window. They work once you confirm it."
            )
        }
        HotkeyOwner::Desktop { .. } if s.hotkey.is_none() => {
            tr!("The shortcut for saving a clip has no keys. Change it in Settings → Shortcuts.")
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
            return Some(tr!("This keyboard has no {key} key.", key = hotkey));
        }
        let e = e.split_once("hotkey ")?.1;
        if let Some((hotkey, _)) = e.split_once(" is set twice") {
            return Some(tr!(
                "The shortcut {hotkey} is set for two actions.",
                hotkey = hotkey
            ));
        }
        if let Some((hotkey, _)) = e.split_once(" is taken") {
            return Some(tr!(
                "The shortcut {hotkey} is used by another program.",
                hotkey = hotkey
            ));
        }
        let (hotkey, why) = e.split_once(" is unavailable: ")?;
        Some(tr!(
            "The shortcut {hotkey} does not work: {why}",
            hotkey = hotkey,
            why = why
        ))
    };
    let other = |action: Option<HotkeyAction>, e: &String| match action {
        None => tr!("The shortcut does not work: {why}", why = e),
        Some(HotkeyAction::ToggleRecording) => {
            tr!(
                "The shortcut for a long recording does not work: {why}",
                why = e
            )
        }
        Some(HotkeyAction::TakeScreenshot) => {
            tr!(
                "The shortcut for a screenshot does not work: {why}",
                why = e
            )
        }
        Some(HotkeyAction::AddMark) => {
            tr!("The shortcut for a marker does not work: {why}", why = e)
        }
        Some(HotkeyAction::SaveGame) => {
            tr!(
                "The shortcut for saving only the game does not work: {why}",
                why = e
            )
        }
        Some(HotkeyAction::SaveSecond) => {
            tr!(
                "The shortcut for saving only the second screen does not work: {why}",
                why = e
            )
        }
        Some(HotkeyAction::ToggleLive) => {
            tr!(
                "The shortcut for the live stream does not work: {why}",
                why = e
            )
        }
        Some(HotkeyAction::Overlay) => {
            tr!(
                "The shortcut for the quick settings over the game does not work: {why}",
                why = e
            )
        }
        Some(HotkeyAction::SaveClip) => {
            tr!(
                "The shortcut for saving a clip does not work: {why}",
                why = e
            )
        }
    };
    let clip = s.hotkey_error.iter().map(|e| (None, e));
    let others = s.hotkey_problems.iter().map(|(a, e)| (Some(*a), e));
    clip.chain(others)
        .map(|(action, e)| known(e).unwrap_or_else(|| other(action, e)))
        .collect()
}

/// What happens with the second picture, and whether it is missing. Empty when it is off.
pub fn second(s: &SecondStatus) -> (String, bool) {
    match s {
        SecondStatus::Off => (String::new(), false),
        SecondStatus::Starting => (tr!("starting…").into(), false),
        SecondStatus::Recording => (tr!("recorded next to the game").into(), false),
        SecondStatus::Missing(why) => (no_second(why), true),
    }
}

/// The same for the camera.
pub fn camera(s: &CameraStatus) -> (&'static str, bool) {
    match s {
        CameraStatus::Off => ("", false),
        CameraStatus::Starting => (tr!("starting…"), false),
        CameraStatus::Recording => (tr!("recorded next to the game"), false),
        CameraStatus::Missing(why) => (no_camera(why), true),
    }
}

pub fn no_camera(why: &NoCamera) -> &'static str {
    match why {
        NoCamera::NotConnected => tr!("the camera is not connected"),
        NoCamera::Busy => tr!("another program is using the camera"),
        NoCamera::Failed => tr!("the camera does not work"),
    }
}

pub fn no_second(why: &NoSecond) -> String {
    match why {
        NoSecond::Monitor => tr!("the chosen monitor is not connected").into(),
        NoSecond::Window => tr!("the chosen program has no open window").into(),
        NoSecond::Minimized => tr!("the window of the chosen program is minimized").into(),
        NoSecond::Region => {
            tr!("the chosen part no longer fits on the monitor; draw it again").into()
        }
        NoSecond::SameAsGame => {
            tr!("the game is on the chosen screen, so both pictures would be the same").into()
        }
        NoSecond::Encoder => {
            tr!("the graphics card cannot record another picture at the same time").into()
        }
        NoSecond::Unsupported(_) => tr!("this system does not allow it").into(),
        NoSecond::Failed(e) => translate(e),
    }
}

pub fn local(unix_ms: u64) -> Option<DateTime<Local>> {
    Local.timestamp_millis_opt(unix_ms as i64).single()
}

/// Heading of a day in the library.
pub fn day(date: NaiveDate, today: NaiveDate) -> String {
    match (today - date).num_days() {
        0 => tr!("Today").into(),
        1 => tr!("Yesterday").into(),
        _ if date.year() == today.year() => {
            tr!("date" => "{month} {day}", month = month(date.month0()), day = date.day())
        }
        _ => self::date(date),
    }
}

/// With the year.
pub fn date(date: NaiveDate) -> String {
    tr!(
        "date" => "{month} {day}, {year}",
        month = month(date.month0()),
        day = date.day(),
        year = date.year()
    )
}

/// In the form used next to the number of the day.
fn month(at: u32) -> &'static str {
    match at {
        0 => tr!("date" => "January"),
        1 => tr!("date" => "February"),
        2 => tr!("date" => "March"),
        3 => tr!("date" => "April"),
        4 => tr!("date" => "May"),
        5 => tr!("date" => "June"),
        6 => tr!("date" => "July"),
        7 => tr!("date" => "August"),
        8 => tr!("date" => "September"),
        9 => tr!("date" => "October"),
        10 => tr!("date" => "November"),
        _ => tr!("date" => "December"),
    }
}

pub fn when(unix_ms: u64, now: DateTime<Local>) -> String {
    let Some(t) = local(unix_ms) else {
        return String::new();
    };
    let time = t.format("%H:%M");
    match (now.date_naive() - t.date_naive()).num_days() {
        0 => time.to_string(),
        1 => tr!("yesterday {time}", time = time),
        _ => tr!(
            "short date" => "{month}/{day}/{year}",
            month = t.format("%m"),
            day = t.format("%d"),
            year = t.year()
        ),
    }
}

const NO_FOLDER: &str =
    text_id!("The clip folder is unavailable. Check that the disk is connected.");

pub fn no_folder() -> &'static str {
    lang::get("", NO_FOLDER)
}

/// Warnings of the engine are English log texts with stable beginnings.
pub fn translate(message: &str) -> String {
    // “2 of 10: ” before the first of the errors.
    if let Some((counts, rest)) = message.split_once(": ")
        && let Some((failed, all)) = counts.split_once(" of ")
        && failed.parse::<usize>().and(all.parse::<usize>()).is_ok()
    {
        return tr!(
            "Failed: {failed} of {all}. {why}",
            failed = failed,
            all = all,
            why = translate(rest)
        );
    }
    // Names stand in quotes, so that they stay out of the logs.
    let names = |start: &str| Some(message.strip_prefix(start)?.trim_matches('"'));
    if let Some(playing) = names(NO_GAME_SOUND) {
        return if playing.is_empty() {
            tr!("The sound of the game was not found, so it is not recorded. Nothing is playing now.")
                .into()
        } else {
            tr!(
                "The sound of the game was not found, so it is not recorded. Playing now: {programs}. You can choose “Whole system” in Settings → Audio.",
                programs = playing
            )
        };
    }
    if let Some(programs) = names(SHARED_SOUND) {
        return tr!(
            "These programs share one track, because one of them started the other: {programs}.",
            programs = programs
        );
    }
    if let Some(others) = names(VOICE_IN_GAME) {
        return tr!(
            "Only one voice chat program can be left out of the game sound. Also recorded with it: {programs}.",
            programs = others
        );
    }
    // With the rest of the message in place of `{why}`, or whole sentences without it.
    const PREFIXES: &[(&str, &str)] = &[
        (
            "not enough free disk space to save",
            text_id!("There is not enough disk space."),
        ),
        (
            "cannot delete prepared files: ",
            text_id!("The work files were not deleted: {why}"),
        ),
        (
            "not enough free disk space to record",
            text_id!("There is not enough disk space."),
        ),
        (
            "capture did not start: ",
            text_id!("Recording did not start: {why}"),
        ),
        (
            "format error: the recording is empty",
            text_id!("Nothing was recorded."),
        ),
        (
            "game window capture failed, recording the display instead: ",
            text_id!(
                "The game window could not be recorded, so the whole screen is recorded: {why}"
            ),
        ),
        ("cannot import ", text_id!("Not imported: {why}")),
        ("cannot export: ", text_id!("Not exported: {why}")),
        (
            "cannot delete clip: ",
            text_id!("The clip was not deleted: {why}"),
        ),
        (
            "clips are not saved by themselves until tomorrow: ",
            text_id!("Clips are not saved by themselves any more today. The limit is {why}."),
        ),
        (
            "clips are not saved by themselves: there is little free space",
            text_id!("A clip was not saved by itself, because little space is left."),
        ),
        (
            "nothing to save again",
            text_id!("This clip is no longer in memory."),
        ),
        ("cannot create clip file: ", "{why}"),
        (
            "cannot save the copy: ",
            text_id!("The new clip was not saved: {why}"),
        ),
        (
            "cannot prepare the clip: ",
            text_id!("The clip was not prepared: {why}"),
        ),
        (
            "cannot prepare the file with the game: ",
            text_id!("The file with the game was not prepared: {why}"),
        ),
        (
            "cannot prepare the file with the second screen: ",
            text_id!("The file with the second screen was not prepared: {why}"),
        ),
        (
            "cannot make smaller ",
            text_id!("Not made smaller, the clip stays as it was: {why}"),
        ),
        (
            "cannot create the link: ",
            text_id!("The link was not created: {why}"),
        ),
        (
            "cannot queue upload: ",
            text_id!("The clip was not added to the upload queue: {why}"),
        ),
        ("cannot upload ", text_id!("Not uploaded: {why}")),
        (
            "cannot cancel the upload: ",
            text_id!("The upload was not cancelled: {why}"),
        ),
        (
            "cannot read clip library: not found: the clip folder",
            NO_FOLDER,
        ),
        (
            "cannot read clip library: ",
            text_id!("The clip folder cannot be read: {why}"),
        ),
        (
            "the clip is already being prepared",
            text_id!("This clip is already being prepared."),
        ),
        (
            "the clip is being uploaded; rename it afterwards",
            text_id!("This clip is being uploaded. Rename it afterwards."),
        ),
        (
            "the clip cannot be uploaded now",
            text_id!("This clip cannot be uploaded now."),
        ),
        (
            "clip queued; sign in to start uploading",
            text_id!("The clip is in the queue. Sign in to Google Drive in the settings."),
        ),
        (
            "cloud uploads are disabled in settings",
            text_id!("Upload to Google Drive is off in the settings."),
        ),
        (
            "cloud uploads disabled: ",
            text_id!("Google Drive is unavailable: {why}"),
        ),
        ("sign-in failed: ", text_id!("The sign-in failed: {why}")),
        ("sign-out failed: ", text_id!("The sign-out failed: {why}")),
        (
            "game detection unavailable: ",
            text_id!("Game detection does not work: {why}"),
        ),
        (
            "audio unavailable, recording video only: ",
            text_id!("Recording without sound: {why}"),
        ),
        (
            "PipeWire does not answer",
            text_id!("PipeWire does not answer, so the game sound is not recorded."),
        ),
        (
            "recording the sound of the whole system: no game is known",
            text_id!("Recording the sound of the whole system, because no game was found."),
        ),
        (
            "recording the sound of the whole system: it is not supported here",
            text_id!(
                "Recording the sound of the whole system, because this system cannot record the game alone."
            ),
        ),
        (
            "settings rejected: ",
            text_id!("The settings were refused: {why}"),
        ),
        (
            "the clip folder change applies after restarting MedalCraft",
            text_id!("The new clip folder works after the app is restarted."),
        ),
        (
            "cannot restore clip: ",
            text_id!("The clip was not restored: {why}"),
        ),
        (
            "cannot rename clip: ",
            text_id!("The name was not changed: {why}"),
        ),
        (
            "cannot empty the trash: ",
            text_id!("The trash was not emptied: {why}"),
        ),
        (
            "cannot change clip: ",
            text_id!("The change of the clip was not saved: {why}"),
        ),
        (
            "cannot create album: ",
            text_id!("The album was not created: {why}"),
        ),
        (
            "cannot delete album: ",
            text_id!("The album was not deleted: {why}"),
        ),
        ("clip export failed: ", "{why}"),
        (
            "the second picture is not recorded any more: ",
            text_id!("The second screen is no longer recorded: {why}"),
        ),
        (
            "there is no second picture to save",
            text_id!("There is nothing from the second screen to save."),
        ),
        (
            "there is no second picture; the game was saved instead",
            text_id!("There is nothing from the second screen, so the game was saved."),
        ),
    ];
    PREFIXES
        .iter()
        .find_map(|(start, id)| {
            let rest = message.strip_prefix(start)?;
            let text = lang::get("", id);
            Some(lang::fill(text, &[("why", &translate_cause(rest))]))
        })
        .unwrap_or_else(|| translate_cause(message))
}

/// Replace the end of a message from a known cause on; what precedes it, such as a file
/// name, stays.
fn translate_cause(message: &str) -> String {
    const BAD_DISK: &str = text_id!("The disk or folder is unavailable.");
    const LONG_PATH: &str = text_id!(
        "The path to the file is too long. Choose a folder closer to the root of the disk."
    );
    const CAUSES: &[(&str, &str)] = &[
        (
            "invalid configuration: community.server and community.project",
            text_id!("Enter the server address and the project, or leave both empty."),
        ),
        (
            "invalid configuration: community.server needs https://",
            text_id!("The server address must begin with https://."),
        ),
        (
            "invalid configuration: community.server",
            text_id!("This is not a server address. Example: https://example.com/v1."),
        ),
        (
            "invalid configuration: community.project",
            text_id!("This is not a project ID."),
        ),
        (
            "backend failure: audio source SystemOutput failed: no audio output \"",
            text_id!("The device from the variable MEDALCRAFT_TEST_AUDIO_OUTPUT does not exist."),
        ),
        (
            "unsupported capability: no hardware ",
            text_id!(
                "The graphics card does not encode video here. You can turn on Settings → Recording → Advanced → Processor as a fallback."
            ),
        ),
        (
            "unsupported capability: the clip is too long for this file size",
            text_id!("This clip is too long for this file size. Trim it or choose a larger limit."),
        ),
        (
            "unsupported capability: the file is still larger than the limit",
            text_id!("The clip does not fit in the limit. Trim it or choose a larger limit."),
        ),
        (
            "unsupported capability: the GIF is still larger than the limit",
            text_id!("The GIF does not fit in the limit. Choose a shorter part or a larger limit."),
        ),
        (
            "unsupported capability: the clip has no sound",
            text_id!("This clip has no sound."),
        ),
        (
            "unsupported capability: this program is not FFmpeg",
            if cfg!(windows) {
                text_id!("This is not FFmpeg. Choose the ffmpeg.exe file.")
            } else {
                text_id!("This is not FFmpeg. Choose the ffmpeg program file.")
            },
        ),
        (
            "unsupported capability: this FFmpeg cannot capture the screen",
            text_id!(
                "This version of FFmpeg cannot record the screen. Version 8.1 or newer is needed."
            ),
        ),
        (
            "backend failure: the microphone gave no sound",
            text_id!("The microphone sent no sound."),
        ),
        (
            "backend failure: the monitor is not connected",
            text_id!("the chosen monitor is not connected"),
        ),
        (
            "backend failure: the region is not on the monitor",
            text_id!("the chosen part no longer fits on the monitor; draw it again"),
        ),
        (
            "another recording is in progress",
            text_id!("another recording is already in progress"),
        ),
        (
            "backend failure: no picture to take",
            text_id!("There is no picture to save. The game window may be minimized."),
        ),
        (
            "nothing to save yet: ",
            text_id!("Nothing is being recorded now."),
        ),
        (
            "format error: no video",
            text_id!("The file is damaged or has no video."),
        ),
        (
            "format error: unreadable picture",
            text_id!(
                "The picture cannot be read. The file is damaged or its format is not supported."
            ),
        ),
        (
            "format error: the archive is damaged",
            text_id!("The file is damaged."),
        ),
        (
            "unsupported capability: an archive of a newer version",
            text_id!("The file was made by a newer version of MedalCraft."),
        ),
        (
            "unsupported capability: a packed archive",
            text_id!("The file was changed by another program."),
        ),
        (
            "storage: not enough free disk space",
            text_id!("There is not enough disk space."),
        ),
        (
            "unsupported capability: this file type",
            text_id!("You can import MP4, MKV, WebM and MOV files."),
        ),
        (
            "format error: the new file is not the same clip",
            text_id!("The new file did not pass the check. Try again or save a new clip."),
        ),
        (
            "invalid state: the clip has changed in the meantime",
            text_id!("Another program changed the file in the meantime."),
        ),
        (
            "invalid state: the two pictures would not match",
            text_id!("The two screens would no longer match."),
        ),
        (
            "invalid state: the clip is being prepared or uploaded",
            text_id!("This clip is busy now. Wait until the work ends or cancel it."),
        ),
        ("not found: the clip folder", NO_FOLDER),
        (
            "permission denied: the clip folder",
            text_id!(
                "There is no permission to write to the clip folder. Choose another one in Settings → Storage."
            ),
        ),
        (
            "not found: clip ",
            text_id!("This clip is no longer on the disk."),
        ),
        (
            "storage: a clip named ",
            text_id!("Another clip already has this name."),
        ),
        (
            "storage: album name is empty",
            text_id!("Enter the name of the album."),
        ),
        ("storage: album ", text_id!("This album already exists.")),
        (
            "not found: ffmpeg",
            text_id!("FFmpeg is missing. Choose it in Settings → Report a problem."),
        ),
        (
            "backend failure: ffmpeg stopped responding",
            text_id!("FFmpeg stopped responding."),
        ),
        (
            "capture source ended",
            text_id!("The recorded picture disappeared."),
        ),
        (
            "unsupported capability: this desktop has no screen sharing portal",
            text_id!(
                "This desktop does not share the screen with programs. Install xdg-desktop-portal with the add-on for your desktop or sign in to an X11 session."
            ),
        ),
        (
            "unsupported capability: this desktop does not share such a source",
            text_id!(
                "This desktop does not share the chosen source. Change it in Settings → Recording → Picture source."
            ),
        ),
        (
            "permission denied: another monitor was chosen",
            text_id!(
                "Another monitor was chosen in the window of the desktop than in the settings."
            ),
        ),
        (
            "permission denied: the screen was not shared",
            text_id!(
                "Not recording, because the system was not allowed to share the screen. Choose “Start recording” in the menu at the top of the window and it asks again."
            ),
        ),
        (
            "permission denied: the desktop ended the sharing",
            text_id!(
                "Not recording, because the screen sharing was ended. Choose “Start recording” in the menu at the top of the window to record again."
            ),
        ),
        (
            NO_PROGRAM_TRACKS,
            text_id!("This system cannot separate programs, so all of them are in one track."),
        ),
        (
            SOUND_IS_MISSING,
            text_id!("A part of the sound of the computer is not in any track."),
        ),
        (
            NO_VOICE_TRACK,
            text_id!(
                "The voice chat is recorded with the game, because it cannot be separated here."
            ),
        ),
        (
            NO_AV1,
            text_id!(
                "Recording in H.264, because no encoder allowed in the settings can make AV1 on this computer. You can change it in Settings → Recording."
            ),
        ),
        (
            "gfxcapture",
            text_id!("Windows did not share the picture of the window."),
        ),
        ("network: ", text_id!("There is no network connection.")),
    ];
    // FFmpeg's text, which may follow its other complaints.
    if message.contains("No space left on device") {
        let at = message.find("backend failure: ").unwrap_or(0);
        return format!(
            "{}{}",
            &message[..at],
            tr!("There is not enough disk space.")
        );
    }
    // Error codes of the system; the text next to them is in its language.
    if let Some(at) = message.find("I/O: ") {
        #[cfg(not(windows))]
        let known = [
            ("(os error 28)", text_id!("There is not enough disk space.")),
            (
                "(os error 122)",
                text_id!("There is not enough disk space."),
            ),
            (
                "(os error 13)",
                text_id!("There is no access to the file or folder."),
            ),
            (
                "(os error 30)",
                text_id!("There is no access to the file or folder."),
            ),
            (
                "(os error 2)",
                text_id!("The file is no longer on the disk."),
            ),
            ("(os error 5)", BAD_DISK),
            ("(os error 36)", LONG_PATH),
        ];
        #[cfg(windows)]
        let known = [
            (
                "(os error 112)",
                text_id!("There is not enough disk space."),
            ),
            ("(os error 39)", text_id!("There is not enough disk space.")),
            (
                "(os error 32)",
                text_id!("The file is used by another program."),
            ),
            (
                "(os error 5)",
                text_id!("There is no access to the file or folder."),
            ),
            (
                "(os error 2)",
                text_id!("The file is no longer on the disk."),
            ),
            (
                "(os error 33)",
                text_id!("The file is used by another program."),
            ),
            ("(os error 19)", text_id!("The disk is read-only.")),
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
        if let Some((_, id)) = known.iter().find(|(code, _)| message.contains(code)) {
            return format!("{}{}", &message[..at], lang::get("", id));
        }
    }
    CAUSES
        .iter()
        .find_map(|(cause, id)| {
            let at = message.find(cause)?;
            Some(format!("{}{}", &message[..at], lang::get("", id)))
        })
        .unwrap_or_else(|| message.to_owned())
}

/// Why a program counts as a game.
pub fn why(evidence: Evidence) -> &'static str {
    match evidence {
        Evidence::Added => tr!("Added by you"),
        Evidence::Known => tr!("List of known games"),
        Evidence::Steam => tr!("Steam library"),
        Evidence::Epic => tr!("Epic Games library"),
        Evidence::Gog => tr!("GOG library"),
        Evidence::Xbox => tr!("Xbox library"),
        Evidence::Riot => tr!("Riot Games library"),
        Evidence::Ubisoft => tr!("Ubisoft library"),
        Evidence::Ea => tr!("EA library"),
        Evidence::BattleNet => tr!("Battle.net library"),
        Evidence::Heroic => tr!("Heroic library"),
        Evidence::Lutris => tr!("Lutris library"),
        Evidence::Windows => tr!("Windows considers it a game"),
        Evidence::Engine => tr!("Has files of a game engine"),
    }
}

/// (kind, text) of the recorder state.
pub fn state(s: &EngineStatus) -> (&'static str, String) {
    use medalcraft_core::config::Trigger;
    match s.state() {
        EngineState::Idle if s.consent == Consent::Refused => ("idle", tr!("Not recording").into()),
        EngineState::AwaitingPermission if s.consent == Consent::Asked => {
            ("starting", tr!("Waiting for permission").into())
        }
        EngineState::Idle => (
            "idle",
            if s.settings.detection.trigger == Trigger::Games {
                tr!("Waiting for a game").into()
            } else {
                tr!("Not recording").into()
            },
        ),
        EngineState::AwaitingPermission => ("starting", tr!("Starting the recording").into()),
        EngineState::Capturing if s.recording.as_ref().is_some_and(|r| r.screen) => {
            ("rec", tr!("Recording the screen").into())
        }
        EngineState::Capturing => ("rec", tr!("state" => "Recording").into()),
        EngineState::Saving => ("saving", tr!("Saving the clip").into()),
        EngineState::Stopping => ("idle", tr!("Stopping the recording").into()),
        EngineState::Faulted(m) => (
            "error",
            tr!("Recording does not work: {why}", why = translate(&m)),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::lang::use_language;

    #[test]
    fn formats_times_and_sizes() {
        assert_eq!(clock(7.4), "0:07.4");
        assert_eq!(human_size(1_572_864), "1.5 MB");
        use_language("pl");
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
        assert_eq!(items_label([&clip, &clip]), "2 clips");
        assert_eq!(items_label(vec![&shot; 5]), "5 screenshots");
        assert_eq!(items_label([&clip, &shot]), "2 items");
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
            "Going to the trash now: 5 clips, 5.0 MB (K1, K2, K3, and 2 more).\n\
             Deleted permanently from the trash: 1 clip, 1.0 MB (K1)."
        );
        assert!(cleanup(&[], &[]).starts_with("Nothing"));
        let full = "clip export failed: backend failure: ffmpeg stdin: pipe; ffmpeg: x: No space left on device";
        assert_eq!(translate(full), "There is not enough disk space.");
    }

    #[test]
    fn names_days() {
        let today = NaiveDate::from_ymd_opt(2026, 1, 2).unwrap();
        let at = |y, m, d| day(NaiveDate::from_ymd_opt(y, m, d).unwrap(), today);
        assert_eq!(at(2026, 1, 2), "Today");
        assert_eq!(at(2026, 1, 1), "Yesterday");
        assert_eq!(at(2025, 12, 24), "December 24, 2025");
        use_language("pl");
        assert_eq!(at(2025, 12, 24), "24 grudnia 2025");
    }

    #[test]
    fn translates_known_warnings_only() {
        assert_eq!(
            translate("cannot import \"a.mp4\": format error: no video"),
            "Not imported: \"a.mp4\": The file is damaged or has no video."
        );
        let full = if cfg!(windows) { 112 } else { 28 };
        assert_eq!(
            translate(&format!(
                "cannot import \"a.mkv\": I/O: There is not enough space (os error {full})"
            )),
            "Not imported: \"a.mkv\": There is not enough disk space."
        );
        assert_eq!(
            translate("nothing to save yet: invalid state: replay buffer has no video yet"),
            "Nothing is being recorded now."
        );
        assert_eq!(translate("something new"), "something new");
        assert_eq!(
            translate("2 of 10: cannot delete clip: not found: clip \"a\""),
            "Failed: 2 of 10. The clip was not deleted: This clip is no longer on the disk."
        );
        assert_eq!(
            translate("cannot read clip library: not found: the clip folder: x (os error 3)"),
            NO_FOLDER
        );
        assert_eq!(
            translate("cannot rename clip: storage: a clip named \"Ą\" already exists"),
            "The name was not changed: Another clip already has this name."
        );
        let mut s = EngineStatus {
            hotkey_error: Some("hotkey F8 is taken: x".into()),
            ..EngineStatus::default()
        };
        assert_eq!(
            hotkey_problems(&s),
            ["The shortcut F8 is used by another program."]
        );
        s.hotkey_error = Some("hotkey F8 is unavailable: no access".into());
        assert_eq!(
            hotkey_problems(&s),
            ["The shortcut F8 does not work: no access"]
        );
        let gone = medalcraft_core::audio::no_test_output("x");
        assert_eq!(
            translate(&format!(
                "audio unavailable, recording video only: backend failure: audio source SystemOutput failed: {gone}"
            )),
            "Recording without sound: The device from the variable MEDALCRAFT_TEST_AUDIO_OUTPUT does not exist."
        );
        // The texts of the errors themselves, not copies of them.
        let none = medalcraft_core::video::select_encoder(
            medalcraft_core::config::EncoderChoice::AutoHardware,
            medalcraft_core::media::Codec::H264,
            false,
            &[],
        );
        assert!(
            translate(&none.unwrap_err().to_string())
                .starts_with("The graphics card does not encode")
        );
        assert_eq!(
            translate(&format!("{NO_GAME_SOUND}\"Discord, Firefox\"")),
            "The sound of the game was not found, so it is not recorded. Playing now: Discord, Firefox. \
             You can choose “Whole system” in Settings → Audio."
        );
        assert_eq!(
            translate(&format!("{VOICE_IN_GAME}\"Zoom\"")),
            "Only one voice chat program can be left out of the game sound. Also recorded with it: Zoom."
        );
        assert_eq!(
            translate(&format!("{SHARED_SOUND}\"a.exe, b.exe\"")),
            "These programs share one track, because one of them started the other: a.exe, b.exe."
        );
        assert!(translate(NO_PROGRAM_TRACKS).starts_with("This system cannot separate programs"));
        assert!(translate(SOUND_IS_MISSING).starts_with("A part of the sound"));
        assert!(translate(NO_VOICE_TRACK).starts_with("The voice chat is recorded with the game"));
        assert!(translate(NO_AV1).starts_with("Recording in H.264, because"));
        let silent = medalcraft_core::Error::backend("the microphone gave no sound");
        assert_eq!(
            translate(&silent.to_string()),
            "The microphone sent no sound."
        );
        // The same message of the engine in another language.
        use_language("pl");
        assert_eq!(
            translate(&silent.to_string()),
            "Mikrofon nie wysłał dźwięku."
        );
        assert_eq!(
            translate("2 of 10: cannot delete clip: not found: clip \"a\""),
            "Nie udało się 2 z 10. Nie usunięto klipu: Nie ma już tego klipu na dysku."
        );
    }
}
