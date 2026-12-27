//! Words for a settings file that was refused; both front ends show them.
use medalcraft_engine::config::{Problem, Rejected};

/// "line 12, capture.fps", or nothing when the whole file is the problem.
pub fn place(r: &Rejected) -> String {
    let line = r.line.map(|n| format!("line {n}"));
    let parts: Vec<String> = line.into_iter().chain(r.key.clone()).collect();
    parts.join(", ")
}

pub fn reason(r: &Rejected) -> String {
    match &r.problem {
        Problem::Unreadable(e) => format!("The file cannot be read: {e}"),
        Problem::Syntax(e) => format!("TOML syntax error: {e}"),
        Problem::UnknownKey => {
            "This version of MedalCraft does not know this key. It is a typo or the file comes from a newer version."
                .into()
        }
        Problem::Value(e) => format!("Value not allowed: {e}"),
    }
}

/// Everything in a few lines, for a terminal.
pub fn describe(r: &Rejected) -> String {
    let place = Some(place(r)).filter(|p| !p.is_empty());
    let place = place.map_or(String::new(), |p| format!("Place: {p}\n"));
    format!(
        "the settings file was refused, so nothing was started\nFile: {}\n{place}{}",
        r.path.display(),
        reason(r)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use medalcraft_engine::config::load;

    fn text(content: &str) -> String {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.toml");
        std::fs::write(&path, content).unwrap();
        describe(&load(&path).unwrap_err())
    }

    #[test]
    fn names_the_file_the_line_and_the_key() {
        let t = text("[capture]\nfps = 30\nfsp = 30\n");
        assert!(t.contains("c.toml"), "{t}");
        assert!(t.contains("line 3, capture.fsp"), "{t}");
        assert!(t.contains("does not know this key"), "{t}");
        let t = text("[capture]\nfps = 0\n");
        assert!(t.contains("line 2, capture.fps"), "{t}");
        assert!(t.contains("must be in 1..=240"), "{t}");
        let t = text("[capture]\nencoder = \"magic\"\n");
        assert!(
            t.contains("unknown variant `magic`, expected one of"),
            "{t}"
        );
    }
}
