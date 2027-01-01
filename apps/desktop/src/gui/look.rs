//! The look of the program: colours, fonts, sizes and icons of the chosen skin go to the
//! tokens of `theme.slint`, and the page "Appearance" changes them. A skin that nobody changed
//! costs nothing: the tokens already have its values.
use super::{
    Gui, Icons, Look as Page, MainWindow, PaletteItem, T, icons,
    lang::{self, tr},
    model, post, text, tray, with,
};
use medalcraft_core::{
    color::{READABLE, Rgb},
    look::{
        Density, FONTS, Hemisphere, IconSet, Look, Mode, Palette, SYSTEM_FONT, Skin, skin_name,
    },
    season::Event,
};
use medalcraft_engine::{
    Command, config as settings_io,
    skins::{self, Refused},
};
use medalcraft_platform::appearance;
use slint::{Color, ComponentHandle, Model, ModelRc, SharedString};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
};

/// Families of `FONTS`, in the same order.
pub const FAMILIES: [&str; FONTS.len()] = [
    "Inter",
    "Atkinson Hyperlegible Next",
    "Nunito",
    "JetBrains Mono",
];
/// Files of those that the window does not bring itself.
const FILES: [&[u8]; 3] = [
    include_bytes!("../../../../assets/fonts/AtkinsonHyperlegibleNext.ttf"),
    include_bytes!("../../../../assets/fonts/Nunito.ttf"),
    include_bytes!("../../../../assets/fonts/JetBrainsMono.ttf"),
];
/// Next to the accent of the palette. None of them is the red of recording and deleting.
const ACCENTS: [u32; 10] = [
    0x7c3aed, 0x2563eb, 0x0e7490, 0x14b8a6, 0x15803d, 0x65a30d, 0xf59e0b, 0xc2410c, 0xdb2777,
    0x64748b,
];

pub fn color(c: Rgb) -> Color {
    Color::from_argb_encoded(0xff00_0000 | c.0)
}

fn rgb(c: Color) -> Rgb {
    Rgb(c.as_argb_encoded() & 0xff_ffff)
}

/// The tokens of one window.
pub fn paint(t: &T, skin: &Skin, system_light: bool) {
    let light = skin.is_light(system_light);
    let c = skin.colors(light);
    t.set_light(c.light);
    macro_rules! colors {
        ($($name:ident: $set:ident),+ $(,)?) => { $(t.$set(color(c.$name));)+ };
    }
    colors!(
        bg: set_bg, shell: set_shell, panel: set_panel, card: set_card, up: set_up,
        up2: set_up2, plate: set_plate, line: set_line, line2: set_line2, tx: set_tx,
        tx2: set_tx2, tx3: set_tx3, on_tx: set_on_tx, pri: set_pri, pri_h: set_pri_h,
        on_pri: set_on_pri, on_pri_tx: set_on_pri_tx, pri_tx: set_pri_tx, pri_bg: set_pri_bg,
        pri_dim: set_pri_dim, focus: set_focus, knob: set_knob, knob_off: set_knob_off,
        head: set_head, rec: set_rec, bad: set_bad, bad_bg: set_bad_bg, bad_h: set_bad_h,
        bad_line: set_bad_line, ok: set_ok, warn: set_warn,
    );
    t.set_text(f32::from(skin.text_size) / 100.0);
    t.set_density(skin.density.factor());
    t.set_round(f32::from(skin.rounding) / 100.0);
    t.set_rail(f32::from(skin.side_bar));
    t.set_bar(f32::from(skin.playback_bar));
    t.set_timeline(f32::from(skin.timeline) / 100.0);
    t.set_font(family(skin).into());
    // Big enough for a taskbar on a dense screen
    t.set_emblem(tray::image(tray::emblem(skin, light).draw(128)));
}

fn family(skin: &Skin) -> &str {
    skin.system_font().unwrap_or_else(|| {
        let at = FONTS.iter().position(|f| *f == skin.font);
        FAMILIES[at.unwrap_or(0)]
    })
}

/// Gives the chosen font to Slint. Letters that it lacks come from Inter, and only then from
/// the fonts of the system.
fn bring_font(skin: &Skin) {
    use slint::fontique_012::fontique::{Blob, GenericFamily};
    if skin.font == FONTS[0] {
        return;
    }
    let mut fonts = slint::fontique_012::shared_collection();
    let at = FONTS.iter().position(|f| *f == skin.font);
    if let Some(i) = at
        && fonts.family_id(FAMILIES[i]).is_none()
    {
        fonts.register_fonts(Blob::new(std::sync::Arc::new(FILES[i - 1])), None);
    }
    if let Some(inter) = fonts.family_id(FAMILIES[0]) {
        fonts.set_generic_families(GenericFamily::SystemUi, std::iter::once(inter));
    }
}

/// Everything at once, for a window without `Gui`.
#[cfg(test)]
pub fn dress(ui: &MainWindow, look: &Look) {
    let skin = &look.skin;
    super::season::Season::default().choose(ui, &look.events);
    if *skin == Skin::default() {
        return;
    }
    bring_font(skin);
    paint(&ui.global::<T>(), skin, false);
    icons::choose(&ui.global::<Icons>(), skin.icons);
    super::games::set_light(ui, skin.is_light(false));
}

fn system_fonts() -> Vec<String> {
    let mut fonts = slint::fontique_012::shared_collection();
    // The names that start with "@" are for vertical writing.
    let names = fonts.family_names().filter(|n| !n.starts_with(['@', '.']));
    let mut names: Vec<String> = names.map(Into::into).collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

/// New values in the rows of a list. A new list would take the focus of the keyboard away.
fn put<V: Clone + PartialEq + 'static>(
    now: ModelRc<V>,
    items: Vec<V>,
    set: impl FnOnce(ModelRc<V>),
) {
    if now.row_count() != items.len() {
        set(model(items));
        return;
    }
    for (i, item) in items.into_iter().enumerate() {
        if now.row_data(i).as_ref() != Some(&item) {
            now.set_row_data(i, item);
        }
    }
}

fn swatch(name: &str, skin: &Skin, light: bool) -> PaletteItem {
    let base = skin.base(light);
    PaletteItem {
        name: name.into(),
        background: color(base.background),
        panel: color(base.panel),
        text: color(base.text),
        accent: color(base.accent),
    }
}

fn palette_name(p: Palette) -> &'static str {
    match p {
        Palette::Violet => tr!("palette" => "Violet"),
        Palette::Ocean => tr!("palette" => "Ocean"),
        Palette::Turquoise => tr!("palette" => "Turquoise"),
        Palette::Forest => tr!("palette" => "Forest"),
        Palette::Ember => tr!("palette" => "Ember"),
        Palette::Rose => tr!("palette" => "Rose"),
        Palette::Graphite => tr!("palette" => "Graphite"),
        Palette::Midnight => tr!("palette" => "Midnight"),
        Palette::Contrast => tr!("palette" => "High contrast"),
    }
}

pub fn event_name(event: Event) -> &'static str {
    match event {
        Event::Winter => tr!("Winter"),
        Event::NewYear => tr!("New Year"),
        Event::Spring => tr!("season" => "Spring"),
        Event::Summer => tr!("Summer"),
        Event::Halloween => tr!("Halloween"),
    }
}

/// `4.46` as “4.4”: never the number that would be enough.
fn contrast_text(contrast: f32) -> String {
    lang::decimal(&format!("{:.1}", (contrast * 10.0).floor() / 10.0))
}

/// Puts the choices of the page on it.
pub fn show_page(ui: &MainWindow, look: &Look, system_light: bool) {
    let page = ui.global::<Page>();
    let skin = &look.skin;
    let light = skin.is_light(system_light);
    let own = skin.own(light);
    page.set_mode(skin.mode.index() as i32);
    page.set_light(light);
    page.set_palette(skin.palette.index() as i32);
    let palettes = Palette::ALL.iter().map(|p| {
        let plain = Skin {
            palette: *p,
            ..Skin::default()
        };
        swatch(palette_name(*p), &plain, light)
    });
    put(page.get_palettes(), palettes.collect(), |m| {
        page.set_palettes(m);
    });
    let accents = std::iter::once(skin.palette.base(light).accent).chain(ACCENTS.map(Rgb));
    put(page.get_accents(), accents.map(color).collect(), |m| {
        page.set_accents(m);
    });
    let base = skin.base(light);
    page.set_accent(color(base.accent));
    page.set_background(color(base.background));
    page.set_panel(color(base.panel));
    page.set_text(color(base.text));
    page.set_own_accent(skin.accent.is_some());
    page.set_own_background(own.background.is_some());
    page.set_own_panel(own.panel.is_some());
    page.set_own_text(own.text.is_some());
    let contrast = base.contrast();
    page.set_contrast(if contrast < READABLE {
        contrast_text(contrast).into()
    } else {
        SharedString::default()
    });
    page.set_alarming(skin.accent.is_some_and(Rgb::is_alarming));

    let font = FONTS.iter().position(|f| *f == skin.font);
    page.set_font(font.unwrap_or(FONTS.len()) as i32);
    page.set_family(skin.system_font().unwrap_or_default().into());
    page.set_text_size(skin.text_size.into());
    page.set_side_bar(skin.side_bar.into());
    page.set_playback_bar(skin.playback_bar.into());
    page.set_timeline(skin.timeline.into());
    page.set_rounding(skin.rounding.into());
    page.set_density(skin.density.index() as i32);
    page.set_icons(skin.icons.index() as i32);
    page.set_changed(look.has_a_look());

    let saved = look.saved.iter().map(|s| swatch(&s.name, &s.skin, light));
    put(page.get_skins(), saved.collect(), |m| page.set_skins(m));
    let used = look.saved.iter().position(|s| s.skin == *skin);
    page.set_used(used.map_or(-1, |i| i as i32));

    let events = &look.events;
    let event = events.theme;
    page.set_event(event.map_or(0, |e| e as i32 + 1));
    page.set_in_season(if events.auto {
        0
    } else {
        2 - i32::from(events.offer)
    });
    page.set_motion(events.motion);
    page.set_hemisphere(events.hemisphere.index() as i32);
}

/// One choice of the page. False for a name or a number that is not there.
fn pick(look: &mut Look, id: &str, index: i32) -> bool {
    let Ok(i) = usize::try_from(index) else {
        return false;
    };
    fn set<V: Copy>(to: &mut V, all: &[V], i: usize) -> bool {
        all.get(i).map(|v| *to = *v).is_some()
    }
    let skin = &mut look.skin;
    match id {
        "in-season" => {
            (look.events.auto, look.events.offer) = (i == 0, i < 2);
            i < 3
        }
        "mode" => set(&mut skin.mode, Mode::ALL, i),
        "palette" => {
            // Colours chosen for another palette would not fit this one.
            (skin.accent, skin.dark, skin.light) = Default::default();
            set(&mut skin.palette, Palette::ALL, i)
        }
        "density" => set(&mut skin.density, Density::ALL, i),
        "icons" => set(&mut skin.icons, IconSet::ALL, i),
        "font" => {
            skin.font = match FONTS.get(i) {
                Some(font) => (*font).into(),
                None if skin.system_font().is_some() => return true,
                None => format!(
                    "{SYSTEM_FONT}{}",
                    if cfg!(windows) {
                        "Segoe UI"
                    } else {
                        "Noto Sans"
                    }
                ),
            };
            true
        }
        "hemisphere" => set(&mut look.events.hemisphere, Hemisphere::ALL, i),
        "event" => {
            look.events.theme = i.checked_sub(1).and_then(|i| Some(Event::ALL.get(i)?.0));
            look.events.for_season = false;
            true
        }
        _ => false,
    }
}

fn number(skin: &mut Skin, id: &str, value: f32) {
    use medalcraft_core::look::{BAR, RAIL, ROUND, TEXT, TIMELINE};
    let (to, range) = match id {
        "text-size" => (&mut skin.text_size, TEXT),
        "side-bar" => (&mut skin.side_bar, RAIL),
        "playback-bar" => (&mut skin.playback_bar, BAR),
        "timeline" => (&mut skin.timeline, TIMELINE),
        "rounding" => (&mut skin.rounding, ROUND),
        _ => return,
    };
    *to = (value.round() as u16).clamp(*range.start(), *range.end());
}

/// `None` = as in the palette.
fn dye(skin: &mut Skin, light: bool, id: &str, color: Option<Rgb>) {
    let own = skin.own_mut(light);
    match id {
        "background" => own.background = color,
        "panel" => own.panel = color,
        "text" => own.text = color,
        _ => skin.accent = color,
    }
}

fn refusal(why: &Refused) -> String {
    let why = match why {
        Refused::Unreadable(e) => tr!("the file cannot be read ({why})", why = e),
        Refused::TooLarge => tr!("it is too large").into(),
        Refused::NotASkin => tr!("it is not a skin of MedalCraft").into(),
        Refused::Newer => tr!("it comes from a newer version of MedalCraft").into(),
        Refused::Name => tr!("the skin has no proper name").into(),
        Refused::Key(key) => tr!("wrong value: {key}", key = key),
    };
    tr!("This file was not imported: {why}.", why = why)
}

#[derive(Default)]
pub struct Looks {
    /// The choices on the page, saved or not
    pub draft: RefCell<Look>,
    /// What the tokens have; nothing = the values from `theme.slint`
    shown: RefCell<Option<(Skin, bool)>>,
    pub system_light: Cell<bool>,
    families: RefCell<Vec<String>>,
}

impl Gui {
    /// The skin and the event theme that belong on the screen: the settings show what is being
    /// chosen, every other view what is saved.
    pub(super) fn current_look(&self) -> std::cell::Ref<'_, Look> {
        self.looks.draft.borrow()
    }

    fn is_choosing(&self) -> bool {
        self.place().view == "settings"
    }

    pub(super) fn show_look(&self) {
        let look = match self.is_choosing() {
            true => self.current_look().clone(),
            false => self.settings.look.clone(),
        };
        let skin = &look.skin;
        if skin.mode == Mode::System {
            let light = appearance::is_light().unwrap_or_default();
            self.looks.system_light.set(light);
        }
        let light = skin.is_light(self.looks.system_light.get());
        self.season.choose(&self.ui, &look.events);
        self.follow_logo(tray::emblem(skin, light));
        let mut shown = self.looks.shown.borrow_mut();
        let before = shown.clone().unwrap_or_default();
        if before == (skin.clone(), light) {
            return;
        }
        bring_font(skin);
        paint(&self.ui.global::<T>(), skin, light);
        if before.0.icons != skin.icons {
            icons::choose(&self.ui.global::<Icons>(), skin.icons);
        }
        if before.1 != light {
            super::games::set_light(&self.ui, light);
        }
        *shown = Some((skin.clone(), light));
        if let Some(tray) = &self.tray {
            tray.set_skinned(*skin != Skin::default());
        }
    }

    /// For windows made later.
    pub(super) fn paint_window(&self, t: &T) {
        if let Some((skin, light)) = &*self.looks.shown.borrow() {
            paint(t, skin, *light);
        }
    }

    /// The same for a window with icons.
    pub(super) fn paint_icons(&self, to: &Icons) {
        if let Some((skin, _)) = &*self.looks.shown.borrow()
            && skin.icons != Skin::default().icons
        {
            icons::choose(to, skin.icons);
        }
    }

    pub(super) fn load_look(&self) {
        *self.looks.draft.borrow_mut() = self.settings.look.clone();
        self.show_look();
        self.show_look_page();
    }

    pub(super) fn show_look_page(&self) {
        let light = self.looks.system_light.get();
        show_page(&self.ui, &self.current_look(), light);
        let page = self.ui.global::<Page>();
        page.set_system_still(!appearance::animates());
    }

    /// The change waits for "Save changes", as everything in the settings.
    fn choose(&mut self, change: impl FnOnce(&mut Look, bool)) {
        let light = self.ui.global::<Page>().get_light();
        change(&mut self.looks.draft.borrow_mut(), light);
        self.show_look();
        self.show_look_page();
        self.form_changed();
    }

    /// Written at once; other changes in the form keep waiting. False when it cannot be saved.
    pub(super) fn keep_look(&mut self, change: impl Fn(&mut Look)) -> bool {
        let mut updated = self.settings.clone();
        change(&mut updated.look);
        updated.look.faults.clear();
        // The first steps write the file themselves: a file would end them after a restart.
        if !self.first_run || self.config_path.exists() {
            if let Err(e) = settings_io::save(&self.config_path, &updated) {
                let why = text::translate(&e.to_string());
                self.problem(&tr!("Not saved: {why}", why = why));
                return false;
            }
            self.send(Command::ReloadSettings(Box::new(updated.clone())));
        }
        self.settings = updated;
        {
            let mut draft = self.looks.draft.borrow_mut();
            change(&mut draft);
            draft.faults.clear();
        }
        self.show_look();
        self.show_look_page();
        self.form_changed();
        true
    }

    /// The way back from a look that cannot be read; it works in every view.
    pub(super) fn default_look(&mut self) {
        if self.keep_look(Look::reset) {
            tracing::info!("default look");
            self.toast("ok", tr!("MedalCraft has its default look again."), None);
        }
    }

    /// Values of the file that could not be used.
    pub(super) fn tell_about_look(&mut self) {
        let faults = &self.settings.look.faults;
        if !faults.is_empty() {
            let text = tr!(
                "Some values of the look in the settings file are wrong, so the default ones are used: {keys}.",
                keys = faults.join(", ")
            );
            self.toast("info", &text, None);
            self.notice("info", &text, "");
        }
    }

    fn skin_problem(&self, text: &str) {
        self.ui.global::<Page>().set_error(text.into());
    }

    fn keep_skin(&mut self) {
        let typed = self.ui.global::<Page>().get_name();
        let Some(name) = skin_name(&typed) else {
            self.skin_problem(tr!("Choose a name of up to 40 characters."));
            return;
        };
        if self.settings.look.find(&name).is_some() {
            self.skin_problem(tr!("There is a skin with this name already."));
            return;
        }
        let skin = self.current_look().skin.clone();
        if self.add_skin(&name, &skin) {
            self.ui.global::<Page>().set_name(SharedString::default());
            self.toast("ok", &tr!("Skin saved: {name}", name = name), None);
        }
    }

    fn add_skin(&mut self, name: &str, skin: &Skin) -> bool {
        self.skin_problem("");
        if self.settings.look.is_full() && self.settings.look.find(name).is_none() {
            self.skin_problem(tr!("There is no room for more skins. Delete one first."));
            return false;
        }
        self.keep_look(|l| {
            l.keep(name, skin.clone());
        })
    }

    fn change_skin(&mut self, action: &str, name: &str) {
        self.skin_problem("");
        let Some(skin) = self.settings.look.find(name).cloned() else {
            return;
        };
        tracing::debug!(action, "skin");
        match action {
            "use" => self.choose(|l, _| l.skin = skin),
            "keep" => {
                let now = self.current_look().skin.clone();
                if self.add_skin(name, &now) {
                    self.toast("ok", &tr!("Skin saved: {name}", name = name), None);
                }
            }
            "duplicate" => {
                let copy = self.settings.look.free_name(name);
                self.add_skin(&copy, &skin);
            }
            "rename" => self.dialog("rename-skin", vec![name.into()], name, ""),
            "delete" => self.dialog("delete-skin", vec![name.into()], "", name),
            "export" => export_dialog(name.into(), skin),
            _ => {}
        }
    }

    pub(super) fn rename_skin(&mut self, from: &str, to: &str) {
        let Some(to) = skin_name(to) else {
            self.skin_problem(tr!("Choose a name of up to 40 characters."));
            return;
        };
        if !self.settings.look.clone().rename(from, &to) {
            self.skin_problem(tr!("There is a skin with this name already."));
            return;
        }
        self.keep_look(|l| {
            l.rename(from, &to);
        });
    }

    pub(super) fn delete_skin(&mut self, name: &str) {
        self.keep_look(|l| l.delete(name));
    }

    fn import_skin(&mut self, read: Result<(String, Skin), Refused>) {
        match read {
            Ok((name, skin)) => {
                let name = self.settings.look.free_name(&name);
                if self.add_skin(&name, &skin) {
                    self.toast("ok", &tr!("Skin imported: {name}", name = name), None);
                }
            }
            Err(why) => {
                tracing::info!("a skin was refused");
                self.skin_problem(&refusal(&why));
            }
        }
    }

    pub(super) fn find_fonts(&self, wanted: &str) {
        let mut all = self.looks.families.borrow_mut();
        if all.is_empty() {
            *all = system_fonts();
        }
        let wanted = wanted.trim().to_lowercase();
        let found = all.iter().filter(|n| n.to_lowercase().contains(&wanted));
        let page = self.ui.global::<Page>();
        page.set_families(model(found.map(SharedString::from).collect()));
    }
}

fn import_dialog() {
    let task = async {
        let file = rfd::AsyncFileDialog::new()
            .set_title(tr!("Import a skin from a file"))
            .add_filter(tr!("Skin of MedalCraft"), &[skins::EXTENSION])
            .pick_file()
            .await;
        if let Some(file) = file {
            let path = file.path().to_path_buf();
            // A disk of another computer can take its time.
            std::thread::spawn(move || {
                let read = skins::read(&path);
                post(move |g| g.import_skin(read));
            });
        }
    };
    if let Err(e) = slint::spawn_local(task) {
        tracing::warn!(error = %e, "no file dialog");
    }
}

/// A name of a skin as a name of a file.
fn file_name(name: &str) -> String {
    let good = |c: char| !c.is_control() && !"<>:\"/\\|?*".contains(c);
    let name: String = name.chars().filter(|c| good(*c)).collect();
    let name = name.trim_matches([' ', '.']);
    let name = if name.is_empty() { "skin" } else { name };
    format!("{name}.{}", skins::EXTENSION)
}

fn export_dialog(name: String, skin: Skin) {
    let task = async move {
        let file = rfd::AsyncFileDialog::new()
            .set_title(tr!("Export"))
            .add_filter(tr!("Skin of MedalCraft"), &[skins::EXTENSION])
            .set_file_name(file_name(&name))
            .save_file()
            .await;
        if let Some(file) = file {
            let path = with_extension(file.path());
            std::thread::spawn(move || {
                let done = skins::write(&path, &name, &skin).map_err(|e| e.to_string());
                post(move |g| match done {
                    Ok(()) => g.toast("ok", &tr!("Skin exported: {name}", name = name), None),
                    Err(e) => {
                        let why = text::translate(&e);
                        g.skin_problem(&tr!("Not saved: {why}", why = why));
                    }
                });
            });
        }
    };
    if let Err(e) = slint::spawn_local(task) {
        tracing::warn!(error = %e, "no file dialog");
    }
}

fn with_extension(path: &Path) -> PathBuf {
    match path.extension() {
        Some(e) if e.eq_ignore_ascii_case(skins::EXTENSION) => path.into(),
        _ => {
            let mut name = path.file_name().unwrap_or_default().to_owned();
            name.push(format!(".{}", skins::EXTENSION));
            path.with_file_name(name)
        }
    }
}

pub fn connect(ui: &MainWindow) {
    let page = ui.global::<Page>();
    page.on_pick(|id, i| {
        with(|g| {
            if id == "font" && i as usize == FONTS.len() {
                g.find_fonts("");
            }
            g.choose(|l, _| {
                pick(l, &id, i);
            });
        });
    });
    page.on_number(|id, v| with(|g| g.choose(|l, _| number(&mut l.skin, &id, v))));
    page.on_switched(|id, on| {
        with(|g| {
            g.choose(|l, _| {
                if id == "motion" {
                    l.events.motion = on;
                }
            });
        });
    });
    page.on_paint(|id, c| {
        with(|g| g.choose(|l, light| dye(&mut l.skin, light, &id, Some(rgb(c)))));
    });
    page.on_type(|id, text| {
        // Half of a code is not an error yet, but not a colour either.
        let parsed = Rgb::parse(&text);
        if let Some(c) = parsed {
            with(|g| g.choose(|l, light| dye(&mut l.skin, light, &id, Some(c))));
        }
        parsed.is_some() || text.trim().trim_start_matches('#').len() < 6
    });
    page.on_code(|c| rgb(c).to_string().to_uppercase().into());
    page.on_clear(|id| with(|g| g.choose(|l, light| dye(&mut l.skin, light, &id, None))));
    page.on_repair(|| with(|g| g.choose(|l, light| l.skin.repair(light))));
    page.on_restore(|| with(|g| g.choose(|l, _| l.reset())));
    page.on_find_font(|t| with(|g| g.find_fonts(&t)));
    page.on_take_font(|name| {
        with(|g| g.choose(|l, _| l.skin.font = format!("{SYSTEM_FONT}{name}")));
    });
    page.on_keep(|| with(Gui::keep_skin));
    page.on_import(import_dialog);
    page.on_skin(|action, name| with(|g| g.change_skin(&action, &name)));
    page.on_answer(|yes| with(|g| g.answer_season(yes)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::offscreen::Offscreen;
    use medalcraft_core::look::{BAR, RAIL, ROUND, TEXT, TIMELINE};
    use std::path::Path;

    /// The tokens as they come from the file and as `paint` puts them.
    fn tokens(t: &T) -> Vec<String> {
        let colors = [
            t.get_bg(),
            t.get_shell(),
            t.get_panel(),
            t.get_card(),
            t.get_up(),
            t.get_up2(),
            t.get_plate(),
            t.get_line(),
            t.get_line2(),
            t.get_tx(),
            t.get_tx2(),
            t.get_tx3(),
            t.get_on_tx(),
            t.get_pri(),
            t.get_pri_h(),
            t.get_on_pri(),
            t.get_on_pri_tx(),
            t.get_pri_tx(),
            t.get_pri_bg(),
            t.get_pri_dim(),
            t.get_focus(),
            t.get_knob(),
            t.get_knob_off(),
            t.get_head(),
            t.get_rec(),
            t.get_bad(),
            t.get_bad_bg(),
            t.get_bad_h(),
            t.get_bad_line(),
            t.get_ok(),
            t.get_warn(),
        ];
        let sizes = [
            t.get_text(),
            t.get_density(),
            t.get_round(),
            t.get_rail(),
            t.get_bar(),
            t.get_timeline(),
        ];
        let mut all: Vec<String> = colors.iter().map(|c| rgb(*c).to_string()).collect();
        all.extend(sizes.iter().map(ToString::to_string));
        all.extend([t.get_light().to_string(), t.get_font().into()]);
        all
    }

    #[test]
    fn the_default_skin_is_what_the_files_draw() {
        let o = Offscreen::new(1000, 700);
        let t = o.ui.global::<T>();
        let before = tokens(&t);
        let picture = o.draw();
        paint(&t, &Skin::default(), false);
        assert_eq!(tokens(&t), before);
        o.press_nothing();
        assert!(o.draw().as_bytes() == picture.as_bytes());
        let mut light = Skin {
            mode: Mode::Light,
            ..Skin::default()
        };
        light.text_size = 120;
        paint(&t, &light, false);
        assert_ne!(tokens(&t), before);
        paint(&t, &Skin::default(), false);
        o.press_nothing();
        assert!(
            o.draw().as_bytes() == picture.as_bytes(),
            "the way back is exact"
        );
    }

    #[test]
    fn choices_of_the_page_reach_the_skin_and_stay_in_their_ranges() {
        let mut look = Look::default();
        assert!(pick(&mut look, "mode", 1) && pick(&mut look, "icons", 3));
        assert!(pick(&mut look, "font", 2) && pick(&mut look, "event", 5));
        assert_eq!(
            (look.skin.mode, look.skin.icons),
            (Mode::Light, IconSet::Duotone)
        );
        assert_eq!(
            (family(&look.skin), look.events.theme),
            ("Nunito", Some(Event::Halloween))
        );
        assert!(pick(&mut look, "event", 0) && look.events.theme.is_none());
        for (id, i) in [("mode", 3), ("mode", -1), ("palette", 99), ("what", 0)] {
            assert!(!pick(&mut look, id, i), "{id} {i}");
        }
        dye(&mut look.skin, true, "background", Some(Rgb(5)));
        assert_eq!(
            (look.skin.light.background, look.skin.dark.background),
            (Some(Rgb(5)), None)
        );
        assert!(pick(&mut look, "palette", 1));
        assert!(
            look.skin.light.background.is_none(),
            "another palette, other colours"
        );
        for (id, range) in [
            ("text-size", TEXT),
            ("side-bar", RAIL),
            ("playback-bar", BAR),
            ("timeline", TIMELINE),
            ("rounding", ROUND),
        ] {
            for value in [-5.0, 1e9, f32::NAN] {
                number(&mut look.skin, id, value);
                let now = [
                    look.skin.text_size,
                    look.skin.side_bar,
                    look.skin.playback_bar,
                    look.skin.timeline,
                    look.skin.rounding,
                ];
                assert!(now.iter().any(|n| n == range.start() || n == range.end()));
                assert_written(&look.skin);
            }
        }
    }

    /// Whatever the page makes has to be read back from the file.
    fn assert_written(skin: &Skin) {
        let settings = medalcraft_core::config::Settings {
            look: Look {
                skin: skin.clone(),
                ..Look::default()
            },
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.toml");
        settings_io::save(&path, &settings).unwrap();
        assert_eq!(settings_io::load(&path).unwrap().look, settings.look);
    }

    #[test]
    fn bundled_fonts_have_the_names_of_the_list() {
        let _o = Offscreen::new(300, 200);
        for font in FONTS {
            let skin = Skin {
                font: font.into(),
                ..Skin::default()
            };
            bring_font(&skin);
            let mut fonts = slint::fontique_012::shared_collection();
            assert!(fonts.family_id(family(&skin)).is_some(), "{font}");
        }
    }

    #[test]
    fn names_of_files_are_safe() {
        assert_eq!(
            file_name("Mój: \"skin\" / 1"),
            "Mój skin  1.medalcraft-skin"
        );
        assert_eq!(file_name("..."), "skin.medalcraft-skin");
        assert_eq!(
            with_extension(Path::new("a/b.txt")),
            Path::new("a/b.txt.medalcraft-skin")
        );
        assert_eq!(
            with_extension(Path::new("a/b.MedalCraft-Skin")),
            Path::new("a/b.MedalCraft-Skin")
        );
        assert_eq!(contrast_text(4.49), "4.4");
    }

    #[test]
    fn a_colour_can_be_typed_and_chosen_with_the_keys_alone() {
        use slint::platform::Key;
        use std::rc::Rc;
        let o = Offscreen::new(1280, 1500);
        let app = o.ui.global::<crate::gui::App>();
        app.set_view("settings".into());
        o.ui.global::<crate::gui::Form>().set_section("look".into());
        show_page(&o.ui, &Look::default(), false);
        let page = o.ui.global::<Page>();
        let painted = Rc::new(RefCell::new(Vec::new()));
        page.on_code(|c| rgb(c).to_string().into());
        let (seen, weak) = (painted.clone(), o.ui.as_weak());
        page.on_type(move |id, text| {
            let parsed = Rgb::parse(&text);
            if let Some(c) = parsed {
                seen.borrow_mut().push((id.to_string(), c));
                let ui = weak.unwrap();
                ui.global::<Page>().set_accent(color(c));
            }
            parsed.is_some()
        });
        let (seen, weak) = (painted.clone(), o.ui.as_weak());
        page.on_paint(move |id, c| {
            seen.borrow_mut().push((id.to_string(), rgb(c)));
            weak.unwrap().global::<Page>().set_accent(c);
        });
        o.press_nothing();
        o.click(1060.0, 632.0);
        o.press(Key::End);
        for _ in 0..8 {
            o.press(Key::Backspace);
        }
        for c in "#00ff00".chars() {
            o.press(c);
        }
        assert_eq!(
            painted.borrow().last(),
            Some(&("accent".into(), Rgb(0x00ff00)))
        );
        painted.borrow_mut().clear();
        // The swatch, then the hue: 120 degrees and one step more
        o.press(Key::Tab);
        o.press(Key::Space);
        o.picture("colour-picker");
        o.press(Key::Tab);
        o.press(Key::RightArrow);
        let last = painted.borrow().last().cloned();
        assert_eq!(last, Some(("accent".into(), Rgb(0x00ff04))));
        // Brightness to nothing and back keeps the hue and the saturation.
        o.press(Key::Tab);
        o.press(Key::Tab);
        o.press(Key::Home);
        assert_eq!(painted.borrow().last().unwrap().1, Rgb(0));
        o.press(Key::End);
        assert_eq!(painted.borrow().last().unwrap().1, Rgb(0x00ff04));
    }

    #[test]
    fn the_logo_takes_the_accent() {
        let o = Offscreen::new(960, 620);
        for accent in [None, Some(Rgb(0x0f_766e)), Some(Rgb(0xfa_cc15))] {
            let mut look = Look::default();
            look.skin.accent = accent;
            dress(&o.ui, &look);
            let t = o.ui.global::<T>();
            // The icon of the window has the same colours.
            let icon = t.get_emblem().to_rgba8().unwrap();
            let edge =
                icon.as_slice()[(icon.height() / 2 * icon.width() + icon.width() / 16) as usize];
            // The edge of the tile, left of the sign
            let (x, y) = (t.get_rail() / 2.0 - 14.0, t.get_top() / 2.0);
            let picture = o.draw();
            let at = y as usize * picture.width() as usize + x as usize;
            let (seen, pri) = (picture.as_slice()[at], t.get_pri().to_argb_u8());
            assert_eq!((seen.r, seen.g, seen.b), (pri.red, pri.green, pri.blue));
            if accent.is_some() {
                assert_eq!((edge.r, edge.g, edge.b), (pri.red, pri.green, pri.blue));
            }
            o.picture(&format!("logo-{}", accent.map_or(0, |c| c.0)));
        }
    }

    /// A colour, a size of text or a font written in a view would not follow the skin.
    #[test]
    fn views_have_no_colours_sizes_or_fonts_of_their_own() {
        // The colours of the texts that the editor puts on a film
        const CONTENT: [&str; 5] = ["#ffffff", "#ffd84a", "#ff6b57", "#6fe3a1", "#b79cff"];
        let mut found = Vec::new();
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
        for file in std::fs::read_dir(folder).unwrap() {
            let path = file.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            // The tokens themselves, and the window that has to work without them
            if !name.ends_with(".slint") || name == "theme.slint" {
                continue;
            }
            let code = std::fs::read_to_string(&path).unwrap();
            for (n, line) in code.lines().enumerate() {
                let line = line.split("//").next().unwrap_or_default();
                let color = line.match_indices('#').any(|(i, _)| {
                    let rest = &line[i + 1..];
                    let digits = rest.chars().take_while(char::is_ascii_hexdigit).count();
                    let ends = rest[digits..]
                        .chars()
                        .next()
                        .is_none_or(|c| !c.is_alphanumeric());
                    // Not in a text, as "#1"
                    let quoted = line[..i].matches('"').count() % 2 == 1;
                    let whole = &line[i..=i + digits];
                    [3, 4, 6, 8].contains(&digits)
                        && ends
                        && !quoted
                        && !(name == "editor.slint" && CONTENT.contains(&whole))
                });
                let unquoted: String = line.split('"').step_by(2).collect();
                let named = [": white", ": black", "Colors.", "? white", "? black"];
                let size = line.contains("font-size:")
                    && !line.contains("T.pt")
                    && !line.contains("root.size")
                    && !line.contains("self.")
                    && !line.contains("parent.");
                let family = line.contains("font-family:") && !line.contains("T.font");
                if color || size || family || named.iter().any(|w| unquoted.contains(w)) {
                    found.push(format!("{name}:{} {}", n + 1, line.trim()));
                }
            }
        }
        assert!(
            found.is_empty(),
            "take them from T in theme.slint:\n{}",
            found.join("\n")
        );
    }
}
