//! "Report a problem": puts a report together, shows all of it and saves it as one file.
//! Nothing is sent from here; the user gives the file to whoever they want.
use super::*;
use medalcraft_runtime::report::{self, Part};

/// Characters in a line of the preview; a longer one is broken for the list.
const LINE: usize = 400;

#[derive(Default)]
pub struct Reporting {
    /// Shown to the user and saved exactly like this.
    parts: Vec<Part>,
    saved: Option<PathBuf>,
    /// Results of an older preparation are ignored.
    attempt: u32,
}

impl Gui {
    pub(super) fn open_report(&mut self) {
        self.go(Place::new("settings", ""));
        self.ui.global::<Form>().set_section("help".into());
    }

    /// After a crash, once and in a quiet moment: not over the first steps, a game or a
    /// hidden window.
    pub(super) fn offer_report(&mut self) {
        let quiet = !self.hidden
            && !self.first_run
            && self.place().view != "welcome"
            && self.latest().game.is_none()
            && !self.latest().is_capturing();
        if self.crashed && quiet {
            self.crashed = false;
            tracing::debug!("a report is offered");
            let text = tr!(
                "MedalCraft closed unexpectedly the last time. You can prepare a report that helps to fix it."
            );
            self.push_toast("info", text, None, true);
        }
    }

    fn report_state(&self, state: &str) {
        self.ui.global::<Report>().set_state(state.into());
    }

    fn prepare_report(&mut self) {
        self.forget_report();
        self.report_state("working");
        let attempt = self.reporting.attempt;
        let said = self.ui.global::<Report>().get_said().to_string();
        let (settings, config) = (self.settings.clone(), self.config_path.clone());
        let (status, probe) = (self.latest().clone(), self.probe.clone());
        std::thread::spawn(move || {
            let probe = probe.unwrap_or_else(|| Arc::new(medalcraft_runtime::probe(&settings)));
            let about = crate::ABOUT;
            let parts = report::collect(about, &said, &settings, &config, &status, Some(&probe));
            post(move |g| {
                if g.reporting.attempt == attempt {
                    g.show_report(parts);
                }
            });
        });
    }

    fn show_report(&mut self, parts: Vec<Part>) {
        let files = parts.iter().map(|p| ReportFile {
            name: p.name.as_str().into(),
            about: about(&p.name).into(),
            size: size(p.text.len()).into(),
        });
        let r = self.ui.global::<Report>();
        r.set_files(model(files.collect()));
        tracing::debug!(files = parts.len(), "report prepared");
        self.reporting.parts = parts;
        self.report_state("ready");
    }

    /// The description changed, so the prepared report is not the right one any more.
    fn forget_report(&mut self) {
        self.reporting = Reporting {
            attempt: self.reporting.attempt.wrapping_add(1),
            ..Reporting::default()
        };
        let r = self.ui.global::<Report>();
        r.set_files(ModelRc::default());
        r.set_lines(ModelRc::default());
        r.set_shown("".into());
        r.set_file("".into());
        self.report_state("idle");
    }

    fn preview_report(&self, name: &str) {
        let part = self.reporting.parts.iter().find(|p| p.name == name);
        let Some(part) = part else { return };
        let r = self.ui.global::<Report>();
        r.set_lines(model(broken_lines(part.text.lines())));
        r.set_shown(name.into());
    }

    /// In the place that the user chose.
    fn save_report(&mut self, path: PathBuf) {
        match report::save_to(&path, &self.reporting.parts) {
            Ok(()) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.ui.global::<Report>().set_file(name.as_ref().into());
                self.reporting.saved = Some(path);
            }
            Err(e) => {
                tracing::error!(error = %e, "report not saved");
                self.toast("error", &tr!("Report not saved: {why}", why = e), None);
            }
        }
    }

    /// The same file, kept with the logs, or its text where the clipboard takes no files.
    fn copy_report(&mut self) {
        let parts = std::mem::take(&mut self.reporting.parts);
        let file = report::save(&self.config_path, &parts).map_err(|e| e.to_string());
        let copied = file.and_then(|path| {
            if self.copy_from_window(What::Files(std::slice::from_ref(&path))) {
                return Ok(());
            }
            let what = path.display().to_string();
            self.put_on_clipboard(&what, |c| c.set().file_list(&[path]))
        });
        let text = report::as_text(&parts);
        self.reporting.parts = parts;
        match copied {
            Ok(()) => self.toast(
                "ok",
                tr!("The ZIP file is copied. Paste it into a message or a folder."),
                None,
            ),
            Err(e) => {
                tracing::warn!(error = %e, "the report is copied as a text");
                if self.copy_from_window(What::Text(&text))
                    || self.clipboard(&text, |c| c.set_text(&text))
                {
                    let note = tr!(
                        "The file could not be copied, so the text of the report was copied instead, without older logs. “Save ZIP…” has everything."
                    );
                    self.toast("info", note, None);
                }
            }
        }
    }
}

fn choose_place(parts: usize) {
    if parts == 0 {
        return;
    }
    let task = async {
        let file = rfd::AsyncFileDialog::new()
            .set_title(tr!("Save the report"))
            .set_file_name(report::name())
            .add_filter("ZIP", &["zip"])
            .save_file()
            .await;
        if let Some(file) = file {
            with(|g| g.save_report(with_ending(file.path())));
        }
    };
    if let Err(e) = slint::spawn_local(task) {
        tracing::warn!(error = %e, "no file dialog");
    }
}

/// Some systems leave the ending to the application. A file that is there already was not in
/// the question of the system, so it stays.
fn with_ending(path: &Path) -> PathBuf {
    let whole = path.with_added_extension("zip");
    let has = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
    if has || whole.exists() {
        path.to_path_buf()
    } else {
        whole
    }
}

fn size(bytes: usize) -> String {
    match bytes {
        0..100_000 => format!("{} KB", bytes.div_ceil(1000)),
        _ => text::human_size(bytes as u64),
    }
}

fn broken_lines<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<SharedString> {
    let mut out = Vec::new();
    for mut line in lines {
        while let Some((end, _)) = line.char_indices().nth(LINE) {
            out.push(line[..end].into());
            line = &line[end..];
        }
        out.push(line.into());
    }
    out
}

fn about(name: &str) -> String {
    let text = match name {
        "description.txt" => tr!("Your description"),
        "system.txt" => tr!("Program version and hardware"),
        "settings.txt" => tr!("Settings without names and folders"),
        "state.txt" => tr!("What the program does and how many clips there are"),
        _ => return log_about(name).unwrap_or_else(|| tr!("Log of the program").into()),
    };
    text.into()
}

/// `logs/medalcraft-20261224-153012-…`: when that run started.
fn log_about(name: &str) -> Option<String> {
    let time = name.strip_prefix("logs/medalcraft-")?.get(..15)?;
    let time = chrono::NaiveDateTime::parse_from_str(time, "%Y%m%d-%H%M%S").ok()?;
    let date = tr!(
        "short date" => "{month}/{day}",
        month = time.format("%m"),
        day = time.format("%d")
    );
    Some(tr!(
        "Log from {date}, {time}",
        date = date,
        time = time.format("%H:%M")
    ))
}

pub fn connect(ui: &MainWindow) {
    let r = ui.global::<Report>();
    r.on_open(|| with(Gui::open_report));
    r.on_edited(|| {
        with(|g| {
            if g.ui.global::<Report>().get_state() != "idle" {
                g.forget_report();
            }
        });
    });
    r.on_prepare(|| with(Gui::prepare_report));
    r.on_show(|name| with(|g| g.preview_report(&name)));
    r.on_save(|| {
        // The dialog must not hold the application.
        let mut parts = 0;
        with(|g| parts = g.reporting.parts.len());
        choose_place(parts);
    });
    r.on_reveal(|| {
        with(|g| {
            if let Some(path) = &g.reporting.saved {
                reveal_path(path);
            }
        });
    });
    r.on_copy(|| with(Gui::copy_report));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_are_broken_and_nothing_is_lost() {
        let long = "ż".repeat(LINE * 2 + 1);
        let lines = broken_lines(["a", "", &long].into_iter());
        assert_eq!(lines.len(), 5);
        let joined: String = lines[2..].iter().map(SharedString::as_str).collect();
        assert_eq!(joined, long);
    }

    #[test]
    fn a_report_is_always_a_zip() {
        let dir = tempfile::tempdir().unwrap();
        let of = |name: &str| {
            let path = with_ending(&dir.path().join(name));
            path.file_name().unwrap().to_str().unwrap().to_owned()
        };
        assert_eq!((of("a.zip"), of("a.ZIP")), ("a.zip".into(), "a.ZIP".into()));
        assert_eq!((of("a"), of("a.b")), ("a.zip".into(), "a.b.zip".into()));
        std::fs::write(dir.path().join("a.zip"), "x").unwrap();
        assert_eq!(of("a"), "a");
    }

    #[test]
    fn logs_tell_when_they_begin() {
        let name = "logs/medalcraft-20261224-153012-abcdef-01.log";
        assert_eq!(about(name), "Log from 12/24, 15:30");
        assert_eq!(about("logs/x"), tr!("Log of the program"));
        assert_eq!(
            about("state.txt"),
            tr!("What the program does and how many clips there are")
        );
    }
}
