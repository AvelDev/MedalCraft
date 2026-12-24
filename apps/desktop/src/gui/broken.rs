//! The window for a settings file that was refused. Until the user decides, there is no
//! engine: the defaults could record into a library the file was meant to keep away from.
use super::{BrokenSettings, reveal_path};
use medalcraft_core::{Error, config::Settings};
use medalcraft_engine::config::{self as settings_io, Problem, Rejected};
use medalcraft_runtime::broken;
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
    ui.set_place(broken::place(r).into());
    ui.set_reason(broken::reason(r).into());
}

fn start_over(path: &Path) -> medalcraft_core::Result<Chosen> {
    let copy = settings_io::start_over(path)?;
    let settings = settings_io::load(path)?;
    Ok((settings, Some(copy)))
}

/// Waits for the user; `None` when the window was closed.
pub fn ask(
    rejected: &Rejected,
    opened: impl FnOnce(),
) -> Result<Option<Chosen>, slint::PlatformError> {
    let ui = BrokenSettings::new()?;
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
                ui.set_answer("Sprawdzono jeszcze raz. Plik nadal jest odrzucany.".into());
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
                    _ => "obok jest już za dużo kopii".into(),
                };
                let text = format!("Nie zaczęto od nowa, stary plik został bez zmian: {why}");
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
            super::tray::sharpen_icon(ui.window());
        }
    });
    let done = ui.run();
    WINDOW.with(|w| w.borrow_mut().take());
    done?;
    Ok(chosen.take())
}
