//! Words for a settings file that was refused; both front ends show them.
use medalcraft_engine::config::{Problem, Rejected};

/// "wiersz 12, capture.fps", or nothing when the whole file is the problem.
pub fn place(r: &Rejected) -> String {
    let line = r.line.map(|n| format!("wiersz {n}"));
    let parts: Vec<String> = line.into_iter().chain(r.key.clone()).collect();
    parts.join(", ")
}

pub fn reason(r: &Rejected) -> String {
    match &r.problem {
        Problem::Unreadable(e) => format!("Nie można odczytać pliku: {e}"),
        Problem::Syntax(e) => format!("Błąd zapisu TOML: {e}"),
        Problem::UnknownKey => {
            "Ta wersja MedalCraft nie zna tego klucza. To literówka albo plik z nowszej wersji."
                .into()
        }
        Problem::Value(e) => format!("Niedozwolona wartość: {}", value(e)),
    }
}

fn value(message: &str) -> String {
    const WORDS: [(&str, &str); 7] = [
        ("unknown variant", "nieznane"),
        ("invalid type:", "zły typ:"),
        ("expected one of", "do wyboru:"),
        ("expected", "oczekiwano:"),
        ("must be in", "– dozwolony zakres:"),
        ("must be at least", "– co najmniej"),
        ("..=", "–"),
    ];
    WORDS
        .iter()
        .fold(message.to_owned(), |m, (en, pl)| m.replace(en, pl))
}

/// Everything in a few lines, for a terminal.
pub fn describe(r: &Rejected) -> String {
    let place = Some(place(r)).filter(|p| !p.is_empty());
    let place = place.map_or(String::new(), |p| format!("Miejsce: {p}\n"));
    format!(
        "plik ustawień został odrzucony, więc nic nie uruchomiono\nPlik: {}\n{place}{}",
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
        assert!(t.contains("wiersz 3, capture.fsp"), "{t}");
        assert!(t.contains("nie zna tego klucza"), "{t}");
        let t = text("[capture]\nfps = 0\n");
        assert!(t.contains("wiersz 2, capture.fps"), "{t}");
        assert!(t.contains("dozwolony zakres: 1–240"), "{t}");
        let t = text("[capture]\nencoder = \"magic\"\n");
        assert!(t.contains("nieznane `magic`, do wyboru:"), "{t}");
    }
}
