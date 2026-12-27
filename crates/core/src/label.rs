//! What stands for a clip or a game in the logs, which must not hold names: a number that
//! means something only during this run.
use std::{
    borrow::Cow,
    collections::HashMap,
    fmt,
    path::Path,
    sync::{Mutex, PoisonError},
};

type Numbers = HashMap<&'static str, HashMap<String, usize>>;

static KNOWN: Mutex<Option<Numbers>> = Mutex::new(None);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Label(&'static str, usize);

impl fmt::Display for Label {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} #{}", self.0, self.1)
    }
}

fn label(kind: &'static str, name: &str) -> Label {
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let numbers = known.get_or_insert_default().entry(kind).or_default();
    let next = numbers.len() + 1;
    Label(kind, *numbers.entry(name.to_owned()).or_insert(next))
}

/// A file of the library, by its id or its path.
pub fn clip(file: impl AsRef<Path>) -> Label {
    let file = file.as_ref();
    let name = file.file_name().unwrap_or(file.as_os_str());
    label("clip", &name.to_string_lossy())
}

pub fn game(name: &str) -> Label {
    label("game", name)
}

pub fn program(file: &str) -> Label {
    label("program", &file.to_lowercase())
}

/// A message for the user without the names in it. They stand in quotes there.
pub fn without_names(message: &str) -> Cow<'_, str> {
    let (Some(first), Some(last)) = (message.find('"'), message.rfind('"')) else {
        return Cow::Borrowed(message);
    };
    // A name may have quotes too, so everything between the outer ones goes.
    let last = if first == last { message.len() } else { last };
    let end = message.get(last + 1..).unwrap_or_default();
    Cow::Owned(format!("{}<name>{end}", &message[..first]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_keeps_its_number() {
        let first = clip("My Game/a.mp4");
        assert_eq!(clip(Path::new("x").join("a.mp4")), first);
        assert_ne!(clip("My Game/b.mp4"), first);
        assert_eq!(program("Game.exe"), program("game.EXE"));
        let text = game("Secret game").to_string();
        assert!(text.starts_with("game #") && !text.contains("Secret"));
    }

    #[test]
    fn messages_lose_the_names() {
        for (message, wanted) in [
            ("no sound", "no sound"),
            (
                "cannot import \"a.mp4\": broken",
                "cannot import <name>: broken",
            ),
            ("clip \"a \"b\" c\" is gone", "clip <name> is gone"),
            ("cut \"in the mid", "cut <name>"),
            ("\"", "<name>"),
        ] {
            assert_eq!(without_names(message), wanted);
        }
    }
}
