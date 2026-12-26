//! What goes into the file that the user can give to whoever repairs the application.
//! Everything passes the filter of the logs, also what the user wrote.
use crate::{ProbeReport, locate_ffmpeg};
use medalcraft_core::config::Settings;
use medalcraft_engine::{EngineStatus, config, disclosure};
use medalcraft_logs::{filter::Filter, report as file};
use medalcraft_platform::system::{self, SystemInfo};
use std::{
    fmt::Display,
    io,
    path::{Path, PathBuf},
};

pub use medalcraft_logs::report::{Part, as_text, name, save_to};

const UNKNOWN: &str = "nieznane";
/// Characters of the description.
const DESCRIPTION: usize = 4000;

/// Asks FFmpeg, drivers and devices, so not on the UI thread. `program` names the version
/// and `said` is what the user wrote about the problem.
pub fn collect(
    program: &str,
    said: &str,
    settings: &Settings,
    config: &Path,
    status: &EngineStatus,
    probe: Option<&ProbeReport>,
) -> Vec<Part> {
    medalcraft_logs::flush();
    let filter = Filter::of_this_computer();
    let clean = |name: &str, text: &str| Part {
        name: name.into(),
        text: text.lines().map(|l| filter.clean(l) + "\n").collect(),
    };
    let info = system::read(&config::clip_directory(settings));
    let version = locate_ffmpeg(settings).and_then(|f| f.version());
    let version = version.unwrap_or_else(|e| format!("nie działa: {e}"));
    let mut parts = Vec::new();
    if !said.trim().is_empty() {
        let said: String = said.trim().chars().take(DESCRIPTION).collect();
        parts.push(clean("opis.txt", &said));
    }
    let text = describe(program, &version, &info, status, probe);
    parts.push(clean("system.txt", &text));
    parts.push(clean(
        "ustawienia.txt",
        &lines(disclosure::settings(settings)),
    ));
    parts.push(clean("stan.txt", &lines(disclosure::status(status))));
    parts.extend(file::logs(&config::logs_path(config), &filter, &parts));
    parts
}

/// Writes them as one file and returns its path. It stays with the logs, or in the folder for
/// temporary files when that one refuses.
pub fn save(config: &Path, parts: &[Part]) -> io::Result<PathBuf> {
    file::save(&config::logs_path(config), parts).or_else(|e| {
        tracing::warn!(error = %e, "the folder of the logs refuses the report");
        file::save(&std::env::temp_dir().join("MedalCraft"), parts)
    })
}

fn lines(values: Vec<(&'static str, String)>) -> String {
    let one = |(name, value)| format!("{name} = {value}\n");
    values.into_iter().map(one).collect()
}

fn known(value: Option<impl Display>) -> String {
    value.map_or_else(|| UNKNOWN.into(), |v| v.to_string())
}

fn gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / f64::from(1 << 30))
}

fn describe(
    program: &str,
    ffmpeg: &str,
    info: &SystemInfo,
    status: &EngineStatus,
    probe: Option<&ProbeReport>,
) -> String {
    let mut out = vec![
        ("Program", program.to_owned()),
        ("System", known(info.os.as_ref())),
        (
            "Procesor",
            format!(
                "{}, wątki: {}",
                known(info.cpu.as_ref()),
                known(info.threads)
            ),
        ),
        (
            "Pamięć",
            format!(
                "{}, wolne: {}",
                known(info.memory.map(gib)),
                known(info.free_memory.map(gib))
            ),
        ),
    ];
    for gpu in &info.gpus {
        let text = format!(
            "{}, sterownik {}, pamięć {}",
            gpu.name,
            known(gpu.driver.as_ref()),
            known(gpu.memory.map(gib))
        );
        out.push(("Karta graficzna", text));
    }
    if info.gpus.is_empty() {
        out.push(("Karta graficzna", UNKNOWN.into()));
    }
    for m in &info.monitors {
        let hdr = m.hdr.map(|on| if on { "włączony" } else { "wyłączony" });
        let text = format!(
            "{}x{}, {} Hz, skala {}, HDR {}",
            m.width,
            m.height,
            known(m.hz),
            known(m.scale_percent.map(|s| format!("{s}%"))),
            known(hdr)
        );
        out.push(("Monitor", text));
    }
    if info.monitors.is_empty() {
        out.push(("Monitor", UNKNOWN.into()));
    }
    let space = Some(status.usage).filter(|u| u.total > 0);
    out.push((
        "Dysk klipów",
        format!(
            "{}, {}, wolne {} z {}",
            known(info.disk.kind.as_ref()),
            known(info.disk.file_system.as_ref()),
            known(space.map(|u| gib(u.free))),
            known(space.map(|u| gib(u.total)))
        ),
    ));
    let format = info.sound_format;
    out.push((
        "Dźwięk",
        format!(
            "wyjścia: {}, wejścia: {}, domyślne wyjście: {}",
            known(info.sound.map(|s| s.0)),
            known(info.sound.map(|s| s.1)),
            known(format.map(|(hz, channels)| format!("{hz} Hz, kanały: {channels}")))
        ),
    ));
    out.push(("FFmpeg", ffmpeg.to_owned()));
    match probe {
        None => out.push(("Kodery", UNKNOWN.into())),
        Some(probe) => {
            for (backend, names, direct) in &probe.encoders {
                let direct = if *direct { ", bez kopiowania" } else { "" };
                out.push((
                    "Koder",
                    format!("{backend:?}: {}{direct}", names.join(", ")),
                ));
            }
            if probe.encoders.is_empty() {
                out.push(("Kodery", "żaden nie działa".into()));
            }
            let yes = |b| if b { "tak" } else { "nie" }.to_owned();
            out.push(("Dźwięk samej gry", yes(probe.per_application_audio)));
            out.push(("Rozmowa osobno", yes(probe.voice_apart)));
        }
    }
    let one = |(name, value)| format!("{name}: {value}\n");
    out.into_iter().map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_not_known_is_said() {
        let text = describe(
            "MedalCraft",
            "8.0",
            &SystemInfo::default(),
            &EngineStatus::default(),
            None,
        );
        assert!(text.contains("Karta graficzna: nieznane\n"), "{text}");
        assert!(text.contains("Monitor: nieznane\n"), "{text}");
        assert!(text.contains("wolne nieznane z nieznane\n"), "{text}");
    }
}
