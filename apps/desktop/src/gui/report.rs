//! "Zgłoś problem": puts a report together, shows all of it and saves it as one file.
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
        self.report_state("idle");
    }

    fn preview_report(&self, name: &str) {
        let part = self.reporting.parts.iter().find(|p| p.name == name);
        let Some(part) = part else { return };
        let r = self.ui.global::<Report>();
        r.set_lines(model(broken_lines(part.text.lines())));
        r.set_shown(name.into());
    }

    fn save_report(&mut self) {
        match report::save(&self.config_path, &self.reporting.parts) {
            Ok(path) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.ui.global::<Report>().set_file(name.as_ref().into());
                self.reporting.saved = Some(path);
                self.report_state("saved");
            }
            Err(e) => {
                tracing::error!(error = %e, "report not saved");
                self.toast("error", &tr!("Report not saved: {why}", why = e), None);
            }
        }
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
        "opis.txt" => tr!("Your description"),
        "system.txt" => tr!("Program version and hardware"),
        "ustawienia.txt" => tr!("Settings without names and folders"),
        "stan.txt" => tr!("What the program does and how many clips there are"),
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
    r.on_save(|| with(Gui::save_report));
    r.on_reveal(|| {
        with(|g| {
            if let Some(path) = &g.reporting.saved {
                reveal_path(path);
            }
        });
    });
    r.on_copy(|| {
        with(|g| {
            if let Some(path) = g.reporting.saved.clone() {
                g.copied(&[path], super::pair::Copied::File, None);
            }
        });
    });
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
    fn logs_tell_when_they_begin() {
        let name = "logs/medalcraft-20261224-153012-abcdef-01.log";
        assert_eq!(about(name), "Log from 12/24, 15:30");
        assert_eq!(about("logs/x"), tr!("Log of the program"));
        assert_eq!(
            about("stan.txt"),
            tr!("What the program does and how many clips there are")
        );
    }
}
