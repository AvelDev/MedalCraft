//! The live stream in the window: its card in the settings, the menu of the recorder and the
//! questions before the first start and before the end of the program. The keys go straight to
//! the keyring and never come back.
use super::{
    Form, Gui, Live, LiveRow, LiveSound, LiveState, MainWindow, Place, lang, lang::tr, lang::trn,
    model, post, text, with,
};
use medalcraft_core::{
    config::{GameAudio, Settings, TargetMode, VoiceAudio},
    live::{
        LIVE_BITRATES, LIVE_RATES, LIVE_SIZES, LiveEnd, LiveLink, LiveService, LiveSettings,
        LiveSounds, LiveStatus,
    },
};
use medalcraft_engine::{Command, EngineEvent};
use medalcraft_runtime::live::{self as runtime, StreamKeys};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{collections::HashMap, time::Duration};

/// What the card knows and the settings do not.
#[derive(Default)]
pub struct Airing {
    /// Whether the keyring has a key. Only of the chosen services: others are not looked for.
    keys: HashMap<LiveService, bool>,
    errors: HashMap<LiveService, String>,
}

pub fn name(service: LiveService) -> &'static str {
    match service {
        LiveService::Server => tr!("Own server"),
        service => service.name(),
    }
}

fn list(services: &[LiveService]) -> String {
    let names: Vec<_> = services.iter().map(|s| name(*s)).collect();
    names.join(", ")
}

/// Where the stream goes.
pub fn places(settings: &Settings) -> String {
    list(&settings.live.enabled())
}

/// Why there is no stream. What a server says stays in its language.
pub fn why(message: &str) -> String {
    let known = [
        (
            "the stream key is missing",
            tr!("The stream key is missing."),
        ),
        (
            "no destination of the stream",
            tr!("No service is chosen for the stream."),
        ),
        (
            "this is not a stream key",
            tr!("This is not a stream key. Copy only the key, without an address."),
        ),
        (
            "must not have a password in it",
            tr!(
                "The address must not have a password in it, because the settings are a plain file."
            ),
        ),
        (
            "must not have a key in it",
            tr!("The address must not have a key in it. Paste the key in its own field."),
        ),
        (
            "without a password",
            tr!(
                "The address must not have a password in it, because the settings are a plain file."
            ),
        ),
        (
            "the address of the stream",
            tr!("This is not an address of a server. Example: rtmp://192.168.1.10/live."),
        ),
        ("the server was not found", tr!("The server was not found.")),
        ("no network", tr!("There is no network connection.")),
        (
            "the server does not answer",
            tr!("The server does not answer."),
        ),
        (
            "the server refused the connection",
            tr!("The server refused the connection."),
        ),
        (
            "the server closed the connection",
            tr!("The server closed the connection. The stream key may be wrong."),
        ),
        (
            "the connection ended",
            tr!("The server closed the connection. The stream key may be wrong."),
        ),
        (
            "the server does not speak RTMP",
            tr!("This server does not take streams."),
        ),
        (
            "the server gave no stream",
            tr!("This server does not take streams."),
        ),
        (
            "the connection is not safe",
            tr!("The connection is not safe: the certificate of the server is not trusted."),
        ),
    ];
    let found = known.iter().find(|(part, _)| message.contains(part));
    if let Some((_, text)) = found {
        return (*text).into();
    }
    match message.split_once("the server refused the stream") {
        Some((_, said)) if said.trim_matches([':', ' ']).is_empty() => {
            tr!("The server refused the stream.").into()
        }
        Some((_, said)) => tr!(
            "The server refused the stream: {why}",
            why = said.trim_matches([':', ' '])
        ),
        None => text::translate(message),
    }
}

/// “6 Mbps”, “4.5 Mbps”
fn rate(bits: u32) -> String {
    let number = (f64::from(bits) / 100_000.0).round() / 10.0;
    format!("{} {}", lang::decimal(&number.to_string()), tr!("Mbps"))
}

/// The texts of a list and the place in it. A value from the file that is not on it is last.
fn choice<T: PartialEq + Copy>(
    all: &[T],
    now: T,
    text: impl Fn(T) -> String,
) -> (ModelRc<SharedString>, i32) {
    let own = (!all.contains(&now)).then_some(now);
    let at = all.iter().position(|v| *v == now).unwrap_or(all.len());
    let texts = all.iter().copied().chain(own).map(|v| text(v).into());
    (model(texts.collect()), at as i32)
}

fn picked<T: Copy>(all: &[T], at: i32) -> Option<T> {
    usize::try_from(at).ok().and_then(|i| all.get(i)).copied()
}

/// A changed row keeps what is being written in the others.
fn put<T: Clone + PartialEq + 'static>(old: ModelRc<T>, new: Vec<T>) -> Option<ModelRc<T>> {
    if old.row_count() != new.len() {
        return Some(ModelRc::new(VecModel::from(new)));
    }
    for (i, row) in new.into_iter().enumerate() {
        if old.row_data(i).as_ref() != Some(&row) {
            old.set_row_data(i, row);
        }
    }
    None
}

/// Switches only for the sounds that the stream can leave out, with a note when some cannot.
fn sounds(s: &Settings, separable: bool) -> (Vec<LiveSound>, String) {
    let audio = &s.audio;
    let of = |id: &str, name: &str, on| LiveSound {
        id: id.into(),
        name: name.into(),
        on,
    };
    let apart = audio.programs_apart() && separable;
    let whole = audio.game_audio == GameAudio::System && !apart;
    let mut all = Vec::new();
    if audio.game_audio != GameAudio::Off {
        let name = if whole {
            tr!("Sound of the computer")
        } else {
            tr!("Game")
        };
        all.push(of("game", name, s.live.sounds.game));
    }
    let voice = match audio.voice_audio {
        VoiceAudio::Separate => true,
        VoiceAudio::Auto => audio.game_audio == GameAudio::System,
        _ => false,
    };
    if voice {
        all.push(of("voice", tr!("Voice chat"), s.live.sounds.voice));
    }
    if audio.microphone_enabled() {
        all.push(of(
            "microphone",
            tr!("Microphone"),
            s.live.sounds.microphone,
        ));
    }
    if apart {
        all.push(of("music", tr!("Music"), s.live.sounds.music));
        all.push(of("browsers", tr!("Browsers"), s.live.sounds.browsers));
        all.push(of("others", tr!("Other programs"), s.live.sounds.others));
    }
    let note = if all.is_empty() {
        tr!("Nothing is recorded with sound, so the stream has none either.")
    } else if whole {
        tr!(
            "All programs are recorded in one track, so music and browsers cannot be left out. You can separate them in Settings → Audio."
        )
    } else {
        ""
    };
    (all, note.into())
}

fn turn_sound(s: &mut LiveSounds, id: &str, on: bool) {
    match id {
        "game" => s.game = on,
        "voice" => s.voice = on,
        "microphone" => s.microphone = on,
        "music" => s.music = on,
        "browsers" => s.browsers = on,
        _ => s.others = on,
    }
}

fn rows(s: &LiveSettings, own: &Airing) -> Vec<LiveRow> {
    let row = |service: LiveService| {
        let to = s.destination(service);
        let address = s.address(service);
        let usual = match service.usual_address() {
            "" => "rtmp://192.168.1.10/live",
            usual => usual,
        };
        LiveRow {
            id: service.id().into(),
            name: name(service).into(),
            on: to.enabled,
            keyed: address.is_ok_and(|a| a.takes_a_key())
                || (to.server.is_empty() && service == LiveService::Server),
            key: match own.keys.get(&service) {
                None => "",
                Some(false) => "none",
                Some(true) => "saved",
            }
            .into(),
            server: to.server.as_str().into(),
            usual: usual.into(),
            error: own.errors.get(&service).cloned().unwrap_or_default().into(),
        }
    };
    LiveService::ALL.map(row).to_vec()
}

pub fn show(ui: &MainWindow, s: &Settings, own: &Airing) {
    let l = ui.global::<Live>();
    if let Some(new) = put(l.get_rows(), rows(&s.live, own)) {
        l.set_rows(new);
    }
    let separable = ui.global::<Form>().get_programs_separable();
    let (all, note) = sounds(s, separable);
    if let Some(new) = put(l.get_sounds(), all) {
        l.set_sounds(new);
    }
    l.set_sounds_note(note.into());
    let live = &s.live;
    let size = |(w, h): (u32, u32)| format!("{w}×{h}");
    let (sizes, at) = choice(&LIVE_SIZES, (live.width, live.height), size);
    l.set_sizes(sizes);
    l.set_size(at);
    let (rates, at) = choice(&LIVE_RATES, live.fps, |v| v.to_string());
    l.set_rates(rates);
    l.set_rate(at);
    let (bitrates, at) = choice(&LIVE_BITRATES, live.bitrate, rate);
    l.set_bitrates(bitrates);
    l.set_bitrate(at);
    let note = live.too_much_for().map(|(service, most)| {
        tr!(
            "{service} takes at most {most}.",
            service = name(service),
            most = rate(most)
        )
    });
    l.set_bitrate_note(note.unwrap_or_default().into());
    l.set_ready(!live.enabled().is_empty());
}

fn link(l: &medalcraft_core::live::LiveLinkStatus) -> LiveState {
    let problem = l.problem.as_deref().map(why);
    let (kind, text) = match (&l.link, problem) {
        (LiveLink::Live, _) if l.dropped > 0 => (
            "ok",
            trn!(
                "{n} dropped frame",
                "{n} dropped frames",
                l.dropped as usize
            ),
        ),
        (LiveLink::Live, _) => ("ok", tr!("On air").into()),
        (LiveLink::Waiting(s), Some(why)) if *s > 0 => (
            "bad",
            format!("{why} {}", tr!("Next try in {seconds} s.", seconds = s)),
        ),
        (_, Some(why)) => ("bad", why),
        (LiveLink::Ready, None) => ("busy", tr!("Waiting for a picture").into()),
        (_, None) => ("busy", tr!("Connecting…").into()),
    };
    LiveState {
        name: name(l.service).into(),
        text: text.into(),
        kind: kind.into(),
    }
}

/// In the menu of the recorder and in the top bar.
pub fn show_status(ui: &MainWindow, status: Option<&LiveStatus>) {
    let l = ui.global::<Live>();
    l.set_on(status.is_some());
    let Some(s) = status else {
        return l.set_on_air(false);
    };
    l.set_on_air(s.is_on_air() && !s.waiting);
    l.set_time(text::minutes(s.seconds).into());
    let dropped = s.all_dropped() as usize;
    let text = if let Some(problem) = &s.problem {
        why(problem)
    } else if s.waiting {
        tr!("Waiting for a picture. Nothing is shown to anybody now.").into()
    } else {
        format!(
            "{}, {}",
            rate(s.kbps() * 1000),
            trn!("{n} dropped frame", "{n} dropped frames", dropped)
        )
    };
    l.set_text(text.into());
    if let Some(new) = put(l.get_links(), s.links.iter().map(link).collect()) {
        l.set_links(new);
    }
}

/// What the user agrees to, before the first stream.
pub fn question(s: &Settings) -> String {
    let picture = match s.capture.target {
        TargetMode::GameWindow => {
            tr!(
                "Only the game window is shown. The stream ends when there is no game for 10 minutes."
            )
        }
        TargetMode::Region => {
            tr!("Everything in the chosen part of the screen is shown, notifications too.")
        }
        _ => {
            tr!("The whole screen is shown, with everything on it, notifications and messages too.")
        }
    };
    let places = tr!("Your stream goes to: {services}.", services = places(s));
    format!("{places} {picture}")
}

impl Gui {
    pub(super) fn show_live(&self) {
        self.ui
            .global::<Live>()
            .set_available(runtime::is_available());
        show(&self.ui, &self.settings, &self.airing);
        if runtime::is_available() {
            self.look_for_keys();
        }
    }

    /// The keyring may wait for the user, so not here.
    fn look_for_keys(&self) {
        let unknown = self.settings.live.enabled().into_iter();
        let unknown: Vec<_> = unknown
            .filter(|s| !self.airing.keys.contains_key(s))
            .collect();
        if unknown.is_empty() {
            return;
        }
        let keys = StreamKeys::new(&self.config_path);
        std::thread::spawn(move || {
            let found: Vec<_> = unknown.into_iter().map(|s| (s, keys.has(s))).collect();
            post(move |g| {
                for (service, has) in found {
                    if let Err(e) = &has {
                        g.airing.errors.insert(service, no_keyring(e));
                    }
                    g.airing.keys.insert(service, has.unwrap_or(false));
                }
                show(&g.ui, &g.settings, &g.airing);
            });
        });
    }

    fn save_live(&mut self, change: impl FnOnce(&mut LiveSettings)) {
        self.save_at_once(|s| change(&mut s.live));
        self.show_live();
    }

    fn turn_destination(&mut self, id: &str, on: bool) {
        if let Some(service) = LiveService::from_id(id) {
            self.airing.errors.remove(&service);
            self.save_live(|s| s.destination_mut(service).enabled = on);
        }
    }

    fn set_live_server(&mut self, id: &str, address: &str) {
        let Some(service) = LiveService::from_id(id) else {
            return;
        };
        let mut new = self.settings.live.clone();
        let address = address.trim();
        let usual = address == service.usual_address();
        new.destination_mut(service).server = if usual { "" } else { address }.into();
        match new.validate() {
            Ok(()) => {
                self.airing.errors.remove(&service);
                self.save_live(|s| *s = new);
            }
            Err(e) => {
                self.airing.errors.insert(service, why(&e.to_string()));
                self.show_live();
            }
        }
    }

    fn set_live_key(&mut self, id: &str, key: String) {
        let Some(service) = LiveService::from_id(id) else {
            return;
        };
        let (keys, has) = (StreamKeys::new(&self.config_path), !key.trim().is_empty());
        std::thread::spawn(move || {
            let done = keys.set(service, &key);
            drop(key);
            post(move |g| {
                match done {
                    Ok(()) => {
                        g.airing.errors.remove(&service);
                        g.airing.keys.insert(service, has);
                        g.ui.global::<Live>().set_replacing(-1);
                    }
                    Err(medalcraft_core::Error::InvalidConfig(e)) => {
                        g.airing.errors.insert(service, why(&e));
                    }
                    Err(e) => {
                        g.airing.errors.insert(service, no_keyring(&e));
                    }
                }
                show(&g.ui, &g.settings, &g.airing);
            });
        });
    }

    fn pick_live_picture(&mut self) {
        let l = self.ui.global::<Live>();
        let size = picked(&LIVE_SIZES, l.get_size());
        let fps = picked(&LIVE_RATES, l.get_rate());
        let bitrate = picked(&LIVE_BITRATES, l.get_bitrate());
        self.save_live(|s| {
            (s.width, s.height) = size.unwrap_or((s.width, s.height));
            s.fps = fps.unwrap_or(s.fps);
            s.bitrate = bitrate.unwrap_or(s.bitrate);
        });
    }

    fn toggle_live(&mut self) {
        if self.latest().live.is_some() {
            return self.send(Command::StopLive);
        }
        if self.settings.live.enabled().is_empty() {
            self.go(Place::new("settings", ""));
            self.ui.global::<Form>().set_section("record".into());
            // The card is there after the page has been laid out.
            slint::Timer::single_shot(Duration::from_millis(60), || {
                with(|g| g.ui.global::<Live>().set_seek(true));
            });
            return;
        }
        if self.settings.live.confirmed {
            return self.send(Command::StartLive);
        }
        self.ask_about_first_stream();
    }

    fn ask_about_first_stream(&mut self) {
        if self.settings.live.enabled().is_empty() {
            return self.live_problem(&why("no destination of the stream"));
        }
        let text = question(&self.settings);
        self.dialog("go-live", Vec::new(), "", &text);
    }

    /// After the question.
    pub(super) fn go_live(&mut self) {
        self.save_at_once(|s| s.live.confirmed = true);
        self.send(Command::StartLive);
    }

    /// True when the end of the program has to wait for an answer.
    pub(super) fn asks_about_live(&mut self) -> bool {
        if self.latest().live.is_none() {
            return false;
        }
        self.show_window();
        let text = tr!("The stream ends together with the program.");
        self.dialog("quit-live", Vec::new(), "", text);
        true
    }

    fn live_problem(&mut self, why: &str) {
        self.problem(&tr!("The stream has not started: {why}", why = why));
    }

    pub(super) fn live_event(&mut self, event: EngineEvent) {
        match event {
            EngineEvent::LiveAsked if self.hidden => {
                // The window does not come over the game by itself.
                let text = tr!(
                    "Open MedalCraft and choose “Go live” in the recording menu. The shortcut works from the second time on."
                );
                self.notify("ok", text, None);
            }
            EngineEvent::LiveAsked => self.ask_about_first_stream(),
            EngineEvent::LiveStarted => {
                let text = tr!(
                    "You are live: {services}",
                    services = places(&self.settings)
                );
                self.toast("ok", &text, None);
            }
            EngineEvent::LiveStopped(LiveEnd::User) => {
                self.toast("info", tr!("The stream has ended."), None);
            }
            EngineEvent::LiveStopped(LiveEnd::NoPicture) => {
                self.problem(tr!(
                    "The stream has ended, because there was no game for 10 minutes."
                ));
            }
            EngineEvent::LiveFailed(m) => self.live_problem(&why(&m)),
            EngineEvent::LiveLost(service, m) => {
                let text = tr!(
                    "{service} does not get the stream: {why}",
                    service = name(service),
                    why = why(&m)
                );
                self.toast("error", &text, None);
                self.notice("error", &text, "");
            }
            EngineEvent::LiveBack(service) => {
                let text = tr!("{service} gets the stream again", service = name(service));
                self.toast("ok", &text, None);
            }
            _ => {}
        }
    }
}

fn no_keyring(e: &medalcraft_core::Error) -> String {
    tracing::warn!(error = %e, "live: the keyring does not work");
    tr!("The keyring of the system does not work, so there is no place for the key.").into()
}

pub fn connect(ui: &MainWindow) {
    let l = ui.global::<Live>();
    l.on_toggle(|| with(Gui::toggle_live));
    l.on_turn(|id, on| with(|g| g.turn_destination(&id, on)));
    l.on_set_key(|id, key| with(|g| g.set_live_key(&id, key.to_string())));
    l.on_set_server(|id, address| with(|g| g.set_live_server(&id, &address)));
    l.on_turn_sound(|id, on| with(|g| g.save_live(|s| turn_sound(&mut s.sounds, &id, on))));
    l.on_pick(|| with(Gui::pick_live_picture));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::{App, offscreen::Offscreen};
    use medalcraft_core::live::LiveLinkStatus;
    use slint::platform::Key;
    use std::{cell::RefCell, rc::Rc};

    fn settings() -> Settings {
        let mut s = Settings::default();
        s.live.twitch.enabled = true;
        s.live.kick.enabled = true;
        s.live.bitrate = 8_000_000;
        s
    }

    fn own() -> Airing {
        let keys = [(LiveService::Twitch, true), (LiveService::Kick, false)];
        Airing {
            keys: keys.into(),
            errors: HashMap::new(),
        }
    }

    fn status() -> LiveStatus {
        let to = |service, link, dropped, problem: Option<&str>| LiveLinkStatus {
            service,
            link,
            dropped,
            kbps: 6160,
            problem: problem.map(Into::into),
        };
        LiveStatus {
            seconds: 754,
            links: vec![
                to(LiveService::Twitch, LiveLink::Live, 0, None),
                to(
                    LiveService::Kick,
                    LiveLink::Waiting(8),
                    12,
                    Some("the server does not answer"),
                ),
            ],
            ..LiveStatus::default()
        }
    }

    #[test]
    fn only_sounds_that_can_be_left_out_have_a_switch() {
        let mut s = settings();
        let ids = |s: &Settings, separable| {
            let (all, note) = sounds(s, separable);
            let ids: Vec<_> = all.iter().map(|s| s.id.to_string()).collect();
            (ids.join(" "), !note.is_empty())
        };
        s.audio.game_audio = GameAudio::System;
        s.audio.voice_audio = VoiceAudio::Separate;
        s.audio.microphone = "default".into();
        s.audio.programs.separate = true;
        let all = "game voice microphone music browsers others";
        assert_eq!(ids(&s, true), (all.into(), false));
        assert_eq!(ids(&s, false), ("game voice microphone".into(), true));
        s.audio.game_audio = GameAudio::Application;
        s.audio.voice_audio = VoiceAudio::Off;
        assert_eq!(ids(&s, true), ("game microphone".into(), false));
        let mut out = LiveSounds::default();
        for id in all.split(' ') {
            turn_sound(&mut out, id, false);
        }
        assert_eq!(format!("{out:?}").matches("false").count(), 6);
    }

    #[test]
    fn errors_are_explained_without_details() {
        let e = why(
            "invalid configuration: live.kick: the address of the stream must not have a password in it",
        );
        assert!(e.starts_with("The address must not have a password"), "{e}");
        assert_eq!(
            why("the server refused the stream: bad key"),
            "The server refused the stream: bad key"
        );
        assert_eq!(
            why("network error: the server refused the stream"),
            "The server refused the stream."
        );
        assert_eq!(rate(4_500_000), "4.5 Mbps");
        assert_eq!(rate(6_160_000), "6.2 Mbps");
    }

    /// For people, see `offscreen`.
    #[test]
    fn the_card_and_the_menu_look_right() {
        for code in ["en", "pl"] {
            std::thread::spawn(move || {
                let o = Offscreen::new(1280, 2300);
                lang::use_language(code);
                lang::show();
                let app = o.ui.global::<App>();
                app.set_view("settings".into());
                app.set_state_text(tr!("state" => "Recording").into());
                app.set_capturing(true);
                app.set_recording(true);
                app.set_recording_time("1:12".into());
                o.ui.global::<Form>().set_section("record".into());
                let mut s = settings();
                show(&o.ui, &s, &own());
                o.press_nothing();
                o.picture(&format!("live-card-{code}"));
                s.live.bitrate = 6_000_000;
                show(&o.ui, &s, &own());
                o.click(200.0, 28.0);
                o.picture(&format!("live-menu-off-{code}"));
                o.press(Key::Escape);
                show_status(&o.ui, Some(&status()));
                o.press_nothing();
                o.click(200.0, 28.0);
                o.picture(&format!("live-menu-on-{code}"));
                o.press(Key::Escape);
                app.set_dialog_subject(question(&s).into());
                for dialog in ["go-live", "quit-live"] {
                    app.set_dialog(dialog.into());
                    o.press_nothing();
                    o.picture(&format!("live-{dialog}-{code}"));
                    app.set_dialog("".into());
                    o.press_nothing();
                }
            })
            .join()
            .unwrap();
        }
    }

    #[test]
    fn a_small_window_still_shows_the_stream() {
        let o = Offscreen::new(960, 620);
        let app = o.ui.global::<App>();
        app.set_capturing(true);
        app.set_recording(true);
        app.set_recording_time("1:12".into());
        app.set_game("Ships at War".into());
        show_status(&o.ui, Some(&status()));
        o.press_nothing();
        o.picture("live-small");
    }

    #[test]
    fn the_settings_scroll_to_the_card() {
        let o = Offscreen::new(1280, 800);
        o.ui.global::<App>().set_view("settings".into());
        o.ui.global::<Form>().set_section("record".into());
        show(&o.ui, &settings(), &own());
        let turned = Rc::new(RefCell::new(String::new()));
        let to = Rc::clone(&turned);
        let l = o.ui.global::<Live>();
        l.on_turn(move |id, _| *to.borrow_mut() = id.to_string());
        o.press_nothing();
        l.set_seek(true);
        o.press_nothing();
        o.picture("live-seek");
        assert!(!l.get_seek());
        // The switch of Twitch is the first one below the title of the card.
        for y in (60..300).step_by(10) {
            if turned.borrow().is_empty() {
                o.click(1148.0, y as f32);
            }
        }
        assert_eq!(*turned.borrow(), "twitch");
    }

    /// The key goes only to the callback and does not stay in the window.
    #[test]
    // The page has other rows above it elsewhere.
    #[cfg(windows)]
    fn a_key_is_written_and_forgotten() {
        let o = Offscreen::new(1280, 2300);
        let s = settings();
        o.ui.global::<App>().set_view("settings".into());
        o.ui.global::<Form>().set_section("record".into());
        show(&o.ui, &s, &own());
        let l = o.ui.global::<Live>();
        let keys = Rc::new(RefCell::new(Vec::new()));
        let to = Rc::clone(&keys);
        l.on_set_key(move |id, key| to.borrow_mut().push(format!("{id} {key}")));
        o.press_nothing();
        // Into the field of Kick
        o.click(700.0, 1794.0);
        o.press("q");
        o.picture("live-key-masked");
        o.press(Key::Return);
        assert_eq!(*keys.borrow(), ["kick q"]);
        o.picture("live-key-empty");
        o.press(Key::Return);
        assert_eq!(*keys.borrow(), ["kick q", "kick "], "the field is empty");
    }
}
