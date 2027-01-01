//! The window for a settings file that was refused. Until the user decides, there is no
//! engine: the defaults could record into a library the file was meant to keep away from.
use super::{
    BrokenSettings,
    lang::{self, tr},
    reveal_path,
};
use medalcraft_core::{
    Error,
    config::{Settings, UiSettings},
};
use medalcraft_engine::config::{self as settings_io, Problem, Rejected};
use medalcraft_platform::emblem::Emblem;
use slint::{ComponentHandle, Weak};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
};

thread_local! {
    static WINDOW: RefCell<Option<Weak<BrokenSettings>>> = const { RefCell::new(None) };
}

/// Settings to start with and, after starting over, the copy of the old file.
pub type Chosen = (Settings, Option<PathBuf>);

/// Bring the window forward for a later start; false when it is not open.
pub fn show_again() -> bool {
    let window = WINDOW.with(|w| w.borrow().as_ref().and_then(Weak::upgrade));
    window.is_some_and(|w| {
        w.window().set_minimized(false);
        super::tray::to_front(w.window());
        w.show().is_ok()
    })
}

fn describe(ui: &BrokenSettings, r: &Rejected) {
    // The text of the error may quote the file.
    let problem = match r.problem {
        Problem::Unreadable(_) => "unreadable",
        Problem::Syntax(_) => "syntax",
        Problem::UnknownKey => "unknown key",
        Problem::Value(_) => "value",
    };
    tracing::error!(
        problem,
        line = r.line,
        "settings refused, nothing was started"
    );
    ui.set_file(r.path.display().to_string().into());
    ui.set_place(place(r).into());
    ui.set_reason(reason(r).into());
}

/// The file as a whole was refused, but its language may still be readable.
fn language(path: &Path) -> UiSettings {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let line = text.lines().find_map(|l| {
        let value = l.trim().strip_prefix("language")?.trim_start();
        value.strip_prefix('=')?.trim_start().strip_prefix('"')
    });
    let code = line.and_then(|l| l.split('"').next()).unwrap_or_default();
    UiSettings {
        language: code.into(),
        ..UiSettings::default()
    }
}

/// “line 12, capture.fps”, or nothing when the whole file is the problem.
fn place(r: &Rejected) -> String {
    let line = r.line.map(|line| tr!("line {line}", line = line));
    let parts: Vec<String> = line.into_iter().chain(r.key.clone()).collect();
    parts.join(", ")
}

fn reason(r: &Rejected) -> String {
    match &r.problem {
        Problem::Unreadable(e) => tr!("The file cannot be read: {why}", why = e),
        Problem::Syntax(e) => tr!("TOML syntax error: {why}", why = e),
        Problem::UnknownKey => tr!(
            "This version of MedalCraft does not know this key. It is a typo or the file comes from a newer version."
        )
        .into(),
        Problem::Value(e) => tr!("Value not allowed: {why}", why = value(e)),
    }
}

/// The parser and the checks write English with a few fixed words.
fn value(message: &str) -> String {
    let words = [
        ("unknown variant", tr!("unknown value")),
        ("invalid type:", tr!("wrong type:")),
        ("expected one of", tr!("choose from:")),
        ("expected", tr!("needed:")),
        ("must be in", tr!("– allowed range:")),
        ("must be at least", tr!("– at least")),
        ("..=", "–"),
    ];
    words
        .iter()
        .fold(message.to_owned(), |m, (from, to)| m.replace(from, to))
}

fn start_over(path: &Path) -> medalcraft_core::Result<Chosen> {
    let mut new = Settings::default();
    // The one of the window with the question.
    new.ui.language = lang::code().into();
    let copy = settings_io::start_over(path, &new)?;
    let settings = settings_io::load(path)?;
    Ok((settings, Some(copy)))
}

/// Waits for the user; `None` when the window was closed.
pub fn ask(
    rejected: &Rejected,
    opened: impl FnOnce(),
) -> Result<Option<Chosen>, slint::PlatformError> {
    lang::choose(&language(&rejected.path));
    let ui = BrokenSettings::new()?;
    lang::show();
    super::name_windows()?;
    describe(&ui, rejected);
    let path: Rc<Path> = rejected.path.as_path().into();
    let chosen: Rc<RefCell<Option<Chosen>>> = Rc::default();
    let choose = {
        let chosen = Rc::clone(&chosen);
        move |c| {
            *chosen.borrow_mut() = Some(c);
            let _ = slint::quit_event_loop();
        }
    };
    ui.on_open_folder({
        let path = Rc::clone(&path);
        move || reveal_path(&path)
    });
    ui.on_retry({
        let (ui, path, choose) = (ui.as_weak(), Rc::clone(&path), choose.clone());
        move || match settings_io::load(&path) {
            Ok(settings) => choose((settings, None)),
            Err(r) => {
                let ui = ui.unwrap();
                describe(&ui, &r);
                ui.set_answer(tr!("Checked again. The file is still refused.").into());
            }
        }
    });
    ui.on_start_over({
        let ui = ui.as_weak();
        move || match start_over(&path) {
            Ok(c) => choose(c),
            Err(e) => {
                tracing::error!(error = %e, "cannot start over");
                let why = match e {
                    Error::Io(e) => e.to_string(),
                    _ => tr!("there are already too many copies next to it").into(),
                };
                let text = tr!(
                    "Not started over, the old file is unchanged: {why}",
                    why = why
                );
                ui.unwrap().set_answer(text.into());
            }
        }
    });
    WINDOW.with(|w| *w.borrow_mut() = Some(ui.as_weak()));
    opened();
    let window = ui.as_weak();
    // The window exists once the loop runs.
    slint::Timer::single_shot(std::time::Duration::from_millis(100), move || {
        if let Some(ui) = window.upgrade() {
            super::tray::sharpen_icon(ui.window(), Emblem::default());
        }
    });
    let done = ui.run();
    WINDOW.with(|w| w.borrow_mut().take());
    done?;
    Ok(chosen.take())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(content: &str) -> (tempfile::TempDir, Rejected) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.toml");
        std::fs::write(&path, content).unwrap();
        let rejected = settings_io::load(&path).unwrap_err();
        (dir, rejected)
    }

    #[test]
    fn explains_the_file_in_its_language() {
        let (_dir, r) = refused("[capture]\nfps = 0\n");
        assert_eq!(place(&r), "line 2, capture.fps");
        assert!(
            reason(&r).contains("allowed range: 1–540"),
            "{}",
            reason(&r)
        );
        let (_dir, r) = refused("[capture]\nencoder = \"magic\"\n[ui]\nlanguage = \"pl\"\n");
        assert_eq!(language(&r.path).language, "pl");
        lang::choose(&language(&r.path));
        assert_eq!(place(&r), "wiersz 2, capture.encoder");
        assert!(
            reason(&r).contains("nieznane `magic`, do wyboru:"),
            "{}",
            reason(&r)
        );
    }

    #[test]
    fn starting_over_keeps_the_language() {
        for (code, content) in [
            ("pl", "[capture]\nfps = 0\n[ui]\nlanguage = \"pl\"\n"),
            ("en", "[capture]\nfps = 0\n"),
        ] {
            let (_dir, r) = refused(content);
            lang::choose(&language(&r.path));
            let (settings, copy) = start_over(&r.path).unwrap();
            assert_eq!(settings.ui.language, code);
            assert_eq!(settings.capture, Settings::default().capture);
            assert_eq!(std::fs::read_to_string(copy.unwrap()).unwrap(), content);
        }
    }
}
