//! Removes what identifies the user from a text before it reaches a file or a terminal.
//!
//! This is the second of two layers. The first one is that the code does not log names at
//! all; this one cleans what came inside an error of the system or of FFmpeg. In doubt it
//! removes too much, but codes of errors survive.

/// Longer texts are cut; nothing useful is that long.
const LONGEST: usize = 16 * 1024;

/// Files of the user are recognised by these endings even without a folder.
#[rustfmt::skip]
const FILES: [&str; 48] = [
    "mp4", "mkv", "webm", "mov", "avi", "m4v", "wmv", "flv", "m4a", "mp3", "aac", "wav", "flac",
    "ogg", "opus", "png", "jpg", "jpeg", "webp", "gif", "bmp", "json", "toml", "txt", "log", "zip",
    "exe", "msi", "lnk", "bat", "cmd", "url", "ini", "cfg", "db", "sqlite", "srt", "part", "tmp",
    "repaired", "desktop", "appimage", "doc", "docx", "pdf", "csv", "html", "medalcraft",
];

/// Files of the application that say nothing about the user.
const OURS: [&str; 5] = [
    "ffmpeg.exe",
    "ffprobe.exe",
    "medalcraft-desktop.exe",
    "medalcraft-cli.exe",
    "config.toml",
];

#[rustfmt::skip]
const DOMAINS: [&str; 16] = [
    "com", "net", "org", "io", "pl", "eu", "dev", "app", "gg", "tv", "me", "cloud", "local", "lan",
    "home", "info",
];

/// The word after one of these is a secret.
#[rustfmt::skip]
const SECRETS: [&str; 9] = [
    "token", "secret", "password", "passwd", "bearer", "authorization", "api_key", "apikey",
    "client_id",
];

#[derive(Clone, Debug, Default)]
pub struct Filter {
    /// Lower-case words and what stands for them, the longest first.
    known: Vec<(Vec<char>, &'static str)>,
}

/// One to one, so that places in both texts stay the same.
fn lower(c: char) -> char {
    let mut l = c.to_lowercase();
    match (l.next(), l.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

fn last_part(path: &str) -> &str {
    let path = path.trim_end_matches(['/', '\\']);
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

impl Filter {
    /// Knows the names of the user and of the computer.
    pub fn of_this_computer() -> Self {
        let mut filter = Self::default();
        let var = |name: &str| std::env::var(name).unwrap_or_default();
        if let Some(home) = std::env::home_dir() {
            filter.hide(last_part(&home.to_string_lossy()), "<user>");
        }
        for name in ["USERNAME", "USER", "LOGNAME", "USERPROFILE", "HOME"] {
            filter.hide(last_part(&var(name)), "<user>");
        }
        for name in ["COMPUTERNAME", "HOSTNAME", "USERDOMAIN", "USERDNSDOMAIN"] {
            filter.hide(&var(name), "<computer>");
        }
        #[cfg(target_os = "linux")]
        for file in ["/proc/sys/kernel/hostname", "/etc/hostname"] {
            let name = std::fs::read_to_string(file).unwrap_or_default();
            filter.hide(&name, "<computer>");
        }
        filter
    }

    /// Shorter words would tear normal text apart.
    pub fn hide(&mut self, word: &str, instead: &'static str) {
        let word: Vec<char> = word.trim().chars().map(lower).collect();
        if word.len() >= 3 && !self.known.iter().any(|(w, _)| *w == word) {
            self.known.push((word, instead));
            self.known.sort_by_key(|(w, _)| std::cmp::Reverse(w.len()));
        }
    }

    /// Cleaning a clean text changes nothing.
    pub fn clean(&self, text: &str) -> String {
        let cut = text.char_indices().nth(LONGEST).map(|(end, _)| end);
        let mut out = String::with_capacity(text.len().min(LONGEST));
        let text = &text[..cut.unwrap_or(text.len())];
        for (i, line) in text.split(['\n', '\r']).enumerate() {
            if i > 0 {
                out.push('\n');
            }
            let plain = |c: char| if c.is_control() { ' ' } else { c };
            let mut line: Vec<char> = line.chars().map(plain).collect();
            // The other quote was cut off together with the rest.
            if cut.is_some() && line.iter().filter(|c| **c == '"').count() % 2 == 1 {
                line.push('"');
            }
            out.extend(self.without_known(&without_patterns(&without_files(&line))));
        }
        out
    }

    fn without_known(&self, line: &[char]) -> Vec<char> {
        let small: Vec<char> = line.iter().copied().map(lower).collect();
        let mut out = Vec::with_capacity(line.len());
        let mut i = 0;
        while i < line.len() {
            if let Some(end) = placeholder(line, i) {
                out.extend(&line[i..end]);
                i = end;
                continue;
            }
            let found = self.known.iter().find(|(word, _)| {
                let inside = |at: Option<usize>| {
                    at.and_then(|at| small.get(at))
                        .is_some_and(|c| c.is_alphanumeric())
                };
                // "Jan" is not in "January".
                small[i..].starts_with(word)
                    && (word.len() >= 5
                        || !inside(i.checked_sub(1)) && !inside(Some(i + word.len())))
            });
            match found {
                Some((word, instead)) => {
                    out.extend(instead.chars());
                    i += word.len();
                }
                None => {
                    out.push(line[i]);
                    i += 1;
                }
            }
        }
        out
    }
}

/// End of a `<name>` written by this filter.
fn placeholder(line: &[char], at: usize) -> Option<usize> {
    if line.get(at) != Some(&'<') {
        return None;
    }
    let length = line[at + 1..].iter().take(12).position(|c| *c == '>')?;
    let inside = &line[at + 1..at + 1 + length];
    (length > 0 && inside.iter().all(char::is_ascii_lowercase)).then_some(at + length + 2)
}

/// `text` is in lower case.
fn starts(line: &[char], at: usize, text: &str) -> bool {
    let mut line = line.get(at..).unwrap_or_default().iter();
    text.chars()
        .all(|c| line.next().is_some_and(|l| lower(*l) == c))
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn run(line: &[char], at: usize, ok: impl Fn(char) -> bool) -> usize {
    at + line[at..].iter().take_while(|c| ok(**c)).count()
}

/// A name with an ending of a file, also with spaces: everything back to a sign that
/// cannot be in it.
fn without_files(line: &[char]) -> Vec<char> {
    let mut out: Vec<char> = Vec::with_capacity(line.len());
    let mut i = 0;
    while i < line.len() {
        out.push(line[i]);
        i += 1;
        if out.last() != Some(&'.') {
            continue;
        }
        let end = run(line, i, is_word);
        let ending: String = line[i..end].iter().map(|c| lower(*c)).collect();
        if !FILES.contains(&ending.as_str()) {
            continue;
        }
        let start = name_start(&out);
        let folders = out[start..].iter().any(|c| matches!(c, '\\' | '/'));
        // A whole path goes later, together with its folders.
        if folders && (start..out.len()).any(|at| path_start(&out, at).is_some()) {
            continue;
        }
        let word = out
            .iter()
            .rposition(|c| !is_word(*c) && !matches!(c, '-' | '.'));
        let word = &out[word.map_or(0, |at| at + 1)..];
        let word: String = word.iter().map(|c| lower(*c)).collect();
        if !folders && OURS.contains(&(word + &ending).as_str()) {
            continue;
        }
        out.truncate(start);
        out.extend("<file>".chars());
        i = end;
    }
    out
}

fn name_start(line: &[char]) -> usize {
    let mut depth = 0;
    let start = (0..line.len()).rev().find(|&i| match line[i] {
        ')' | ']' => {
            depth += 1;
            false
        }
        '(' | '[' if depth > 0 => {
            depth -= 1;
            false
        }
        '"' | '<' | '>' | '|' | '(' | '[' | '„' | '”' => true,
        ':' => line.get(i + 1).is_none_or(|c| *c == ' '),
        // `input 'a.mp4'`, but not `Assassin's Creed.mp4`.
        '\'' => i == 0 || !line[i - 1].is_alphanumeric(),
        '=' => is_key(&line[..i]),
        _ => false,
    });
    run(line, start.map_or(0, |i| i + 1), char::is_whitespace)
}

/// Ends with a name of an argument, as before the sign in `width=640`.
fn is_key(line: &[char]) -> bool {
    let name = |c: &&char| c.is_ascii_lowercase() || **c == '_';
    let length = line.iter().rev().take_while(name).count();
    let before = line.iter().rev().nth(length);
    length > 1 && before.is_none_or(|c| !c.is_alphanumeric())
}

fn without_patterns(line: &[char]) -> Vec<char> {
    let mut out: Vec<char> = Vec::with_capacity(line.len());
    let mut i = 0;
    while i < line.len() {
        if let Some(end) = placeholder(line, i) {
            out.extend(&line[i..end]);
            i = end;
        } else if let Some((instead, end)) = private(line, i) {
            out.extend(instead.chars());
            i = end;
        } else {
            out.push(line[i]);
            i += 1;
        }
    }
    out
}

/// Something private that starts at this place: what to write instead and where it ends.
fn private(line: &[char], at: usize) -> Option<(String, usize)> {
    let c = line[at];
    if matches!(c, '"' | '„' | '“') {
        return quoted(line, at);
    }
    if let Some(from) = path_start(line, at).or_else(|| folder_start(line, at)) {
        let end = path_end(line, at, from);
        return Some((format!("<path>{}", codes(&line[at..end])), end));
    }
    let inside = at > 0 && is_word(line[at - 1]);
    if inside || !c.is_alphanumeric() && !matches!(c, '{' | ':') {
        return None;
    }
    let found = |instead: &str, end| Some((instead.to_owned(), end));
    let end = run(line, at, |c| {
        !c.is_whitespace() && !"\"'<>()[]|,;`".contains(c)
    });
    let scheme = run(line, at, |c| c.is_ascii_alphanumeric());
    if scheme > at + 1 && starts(line, scheme, "://") || starts(line, at, "www.") {
        return found("<url>", end);
    }
    let sign = line[at..end].iter().position(|c| *c == '@');
    if sign.is_some_and(|i| i > 0 && line[at..end].get(i + 1).is_some_and(|c| is_word(*c))) {
        return found("<email>", end);
    }
    if let Some(end) = guid(line, at) {
        return found("<id>", end);
    }
    if let Some(end) = address(line, at) {
        return found("<ip>", end);
    }
    let end = run(line, at, |c| {
        c.is_ascii_alphanumeric() || matches!(c, '-' | '.')
    });
    if is_domain(&line[at..end]) {
        return found("<host>", end);
    }
    if let Some(end) = secret(line, at) {
        let key: String = line[at..run(line, at, is_word)].iter().collect();
        return Some((format!("{key} <token>"), end));
    }
    let end = run(line, at, |c| {
        c.is_ascii_alphanumeric() || matches!(c, '_' | '-')
    });
    if is_token(&line[at..end]) {
        // The other parts of a web token follow after dots.
        let end = run(line, at, |c| {
            c.is_ascii_alphanumeric() || "_-.=+/~".contains(c)
        });
        return found("<token>", end);
    }
    None
}

/// Our messages have names in quotes, so nothing in quotes stays.
fn quoted(line: &[char], at: usize) -> Option<(String, usize)> {
    let close = |c: &char| *c == '"' || line[at] != '"' && *c == '”';
    let rest = &line[at + 1..];
    let first = rest.iter().position(close)?;
    let clean = first == 0 || placeholder(rest, 0) == Some(first);
    // A name may have quotes too, so the last one closes it.
    let length = if clean {
        first
    } else {
        rest.iter().rposition(close)?
    };
    let (inside, end) = (&line[at + 1..at + 1 + length], at + length + 2);
    let text = if inside.is_empty() {
        String::new()
    } else if placeholder(inside, 0) == Some(inside.len()) {
        inside.iter().collect()
    } else if path_start(inside, 0).is_some() {
        "<path>".into()
    } else {
        "<name>".into()
    };
    Some((format!("\"{text}\"{}", codes(inside)), end))
}

/// A full path starts here; the place from which its end is to be looked for.
fn path_start(line: &[char], at: usize) -> Option<usize> {
    let c = line[at];
    if at > 0 && line[at - 1].is_alphanumeric() {
        return None;
    }
    let slash = |n: usize| matches!(line.get(at + n), Some('\\' | '/'));
    let next = line.get(at + 1).copied();
    if c.is_ascii_alphabetic() && next == Some(':') && slash(2) {
        return Some(at + 2);
    }
    if starts(line, at, "file:") && slash(5) {
        return Some(at + 5);
    }
    if matches!(c, '~' | '.') && slash(1) {
        return Some(at + 1);
    }
    if starts(line, at, "..") && slash(2) {
        return Some(at + 2);
    }
    match c {
        '\\' => next.is_some_and(|c| !c.is_whitespace()).then_some(at),
        '/' => {
            let free = at == 0 || !matches!(line[at - 1], '/' | '.' | ')' | '>');
            let name = next.is_some_and(|c| is_word(c) || matches!(c, '.' | '-' | '/'));
            // The graphics card is no secret and explains many errors.
            (free && name && !starts(line, at, "/dev/dri")).then_some(at)
        }
        _ => None,
    }
}

/// A path without its beginning: `Users\Jan`.
fn folder_start(line: &[char], at: usize) -> Option<usize> {
    if !is_word(line[at]) || at > 0 && is_word(line[at - 1]) {
        return None;
    }
    let end = run(line, at, |c| {
        !c.is_whitespace() && !"\"'<>()|,;=:\\".contains(c)
    });
    (line.get(end) == Some(&'\\')).then_some(end)
}

/// Names have spaces, so a path goes on to a sign that cannot be in it.
fn path_end(line: &[char], start: usize, from: usize) -> usize {
    let before = start.checked_sub(1).map(|b| line[b]);
    let windows = line[start..]
        .iter()
        .take(6)
        .any(|c| matches!(c, '\\' | ':'));
    let mut depth = 0;
    for i in from..line.len() {
        let next = line.get(i + 1).copied();
        match line[i] {
            '"' | '<' | '>' | '|' | '„' | '”' => return i,
            '\'' if before == Some('\'') && next.is_none_or(|c| !c.is_alphanumeric()) => return i,
            ' ' if ["(os error", "(error", "(code", "(0x", "(errno"]
                .iter()
                .any(|t| starts(line, i + 1, t)) =>
            {
                return i;
            }
            '(' => depth += 1,
            ')' if before == Some('(') && depth == 0 => return i,
            ')' => depth -= 1,
            // `\\?\C:\`, or another path right after this one.
            ':' if matches!(next, Some('\\' | '/')) => {}
            ':' if windows => return i,
            ':' if next.is_none_or(|c| c == ' ' || c.is_ascii_digit()) => {
                // A colon may be in a name there, and then more folders follow.
                let rest = line.get(i + 2..).unwrap_or_default();
                let part = rest.iter().position(|c| *c == ':').unwrap_or(rest.len());
                if !rest[..part].contains(&'/') {
                    return i;
                }
            }
            _ => {}
        }
    }
    line.len()
}

/// Codes of errors in a text that is about to be removed.
fn codes(text: &[char]) -> String {
    let mut out = String::new();
    let digits = |from: usize, ok: fn(&char) -> bool| -> String {
        text[from..].iter().take_while(|c| ok(c)).take(9).collect()
    };
    for i in 0..text.len() {
        if starts(text, i, "os error ") {
            let number = digits(i + 9, char::is_ascii_digit);
            if !number.is_empty() {
                out += &format!(" (os error {number})");
            }
        } else if starts(text, i, "0x") {
            let number = digits(i + 2, char::is_ascii_hexdigit);
            if number.len() == 8 {
                out += &format!(" (0x{number})");
            }
        }
    }
    out
}

fn guid(line: &[char], at: usize) -> Option<usize> {
    let bracket = usize::from(line[at] == '{');
    // Sound devices of Windows: {0.0.0.00000000}.{…}
    let start = if starts(line, at, "{0.0.") {
        at + line[at..].windows(3).position(|w| w == ['}', '.', '{'])? + 3
    } else {
        at + bracket
    };
    let mut i = start;
    for (n, length) in [8, 4, 4, 4, 12].into_iter().enumerate() {
        if n > 0 {
            (line.get(i) == Some(&'-')).then_some(())?;
            i += 1;
        }
        let part = line.get(i..i + length)?;
        part.iter().all(char::is_ascii_hexdigit).then_some(())?;
        i += length;
    }
    Some(i + usize::from(bracket == 1 && line.get(i) == Some(&'}')))
}

/// IPv4, IPv6 or the address of a network card.
fn address(line: &[char], at: usize) -> Option<usize> {
    let read = |ok: fn(char) -> bool| {
        let end = run(line, at, ok);
        let text: String = line[at..end].iter().collect();
        (text.trim_end_matches('.').to_owned(), end)
    };
    let (text, _) = read(|c| c.is_ascii_digit() || c == '.');
    let parts: Vec<&str> = text.split('.').collect();
    if parts.len() == 4 && parts.iter().all(|p| p.parse::<u8>().is_ok()) {
        return Some(at + text.len());
    }
    let (text, end) = read(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '.'));
    if line.get(end).is_some_and(|c| is_word(*c)) || !text.contains(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let groups: Vec<&str> = text.split(':').collect();
    let short = groups.iter().all(|g| g.len() <= 4 || g.contains('.'));
    let six = text.contains("::") || groups.len() == 8;
    let card = groups.len() == 6 && groups.iter().all(|g| g.len() == 2);
    (short && (six || card)).then_some(at + text.len())
}

fn is_domain(word: &[char]) -> bool {
    let word: String = word.iter().map(|c| lower(*c)).collect();
    let mut parts = word.trim_end_matches('.').rsplit('.');
    let known = parts.next().is_some_and(|last| DOMAINS.contains(&last));
    let mut rest = parts.peekable();
    known && rest.peek().is_some() && rest.all(|p| !p.is_empty())
}

/// End of the secret in `token=…`, `Bearer …`, `password: …`.
fn secret(line: &[char], at: usize) -> Option<usize> {
    let end = run(line, at, is_word);
    let word: String = line[at..end].iter().map(|c| lower(*c)).collect();
    SECRETS.iter().any(|s| word.ends_with(s)).then_some(())?;
    let sign = line.get(end).copied()?;
    if !matches!(sign, '=' | ':') && !(word == "bearer" && sign == ' ') {
        return None;
    }
    let mut from = run(line, end + 1, |c| c == ' ');
    if starts(line, from, "bearer ") {
        from += 7;
    }
    let end = run(line, from, |c| !c.is_whitespace());
    (end > from).then_some(end)
}

/// Long mixes of letters and digits: keys, sessions, identifiers of accounts.
fn is_token(word: &[char]) -> bool {
    let count = |ok: fn(&char) -> bool| word.iter().filter(|c| ok(c)).count();
    let digits = count(char::is_ascii_digit);
    let upper = count(char::is_ascii_uppercase);
    let small = count(char::is_ascii_lowercase);
    if digits == word.len() {
        // Longer than a time in microseconds: an account of Discord or Steam.
        return digits >= 17;
    }
    let long = word.split(|c| matches!(c, '_' | '-')).any(|part| {
        let digits = part.iter().filter(|c| c.is_ascii_digit()).count();
        // FFmpeg writes addresses in the memory as 16 digits.
        let pointer = part.len() == 16 && part.iter().all(char::is_ascii_hexdigit);
        part.len() >= 16 && digits > 1 && digits < part.len() && !pointer
    });
    long || word.len() >= 32 && digits > 2 && upper > 2 && small > 2
        || word.len() >= 40 && upper > 5 && small > 5
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(text: &str) -> String {
        let mut filter = Filter::default();
        filter.hide("Żaneta", "<user>");
        filter.hide("Jan", "<user>");
        filter.hide("KOMPUTER-ŻANETY", "<computer>");
        filter.clean(text)
    }

    fn check(examples: &[(&str, &str)]) {
        for (text, wanted) in examples {
            assert_eq!(clean(text), *wanted, "{text}");
            assert_eq!(clean(wanted), *wanted, "cleaned twice: {text}");
        }
    }

    #[test]
    fn paths_go_and_the_reason_stays() {
        check(&[
            (
                r"cannot open C:\Users\Jan Nowak\Filmy\klip 1.mp4: Access is denied. (os error 5)",
                "cannot open <path>: Access is denied. (os error 5)",
            ),
            (r"C:\Gry\Mój klip (2).mp4", "<path>"),
            (r"C:/Gry/Mój klip.mp4: gone", "<path>: gone"),
            (
                r"open '\\serwer\udział\Moje gry\a.mkv' failed",
                "open '<path>' failed",
            ),
            (r"\\?\C:\Users\Ktoś\x: no", "<path>: no"),
            (r"\\.\DISPLAY1", "<path>"),
            (r"\Device\HarddiskVolume3\Gry\gra", "<path>"),
            (r"bad file:///C:/Users/Jan%20Nowak/x y.mp4", "bad <path>"),
            (r"file://serwer/x y", "<path>"),
            (r"D:\Gry\Assassin's Creed\a", "<path>"),
            (
                r"input 'D:\Gry\Assassin's Creed\a': no",
                "input '<path>': no",
            ),
            (r"moved (E:\Wideo\Gra (x64)\b) now", "moved (<path>) now"),
            (r"Users\Ktoś\Filmy", "<path>"),
            (r"Moja Gra\Filmy\a b.mp4", "<file>"),
            (r"C:\\Users\\Ktoś\\a b", "<path>"),
            (
                "/home/ktoś/Wideo/Mój klip.mp4: No such file or directory",
                "<path>: No such file or directory",
            ),
            (
                "/home/ktoś/Gra: Dodatek/klip.mkv: Invalid data",
                "<path>: <file>: Invalid data",
            ),
            ("~/Wideo/gra", "<path>"),
            ("see ../../Gry/moje i twoje", "see <path>"),
            (r"C:\a b\c d is locked, os error 32", "<path> (os error 32)"),
            (r"D:\x y HRESULT 0x887A0005 z", "<path> (0x887A0005)"),
            (r"C:\a.mp4;D:\Moje b.mp4", "<path>"),
        ]);
    }

    #[test]
    fn names_of_files_go_without_a_folder_too() {
        check(&[
            (
                "cannot import: Mój klip z wakacji.mp4",
                "cannot import: <file>",
            ),
            ("not found: clip Moja Gra/Tytuł 1.mp4", "not found: <file>"),
            ("Moja Gra (2) x.MKV: broken", "<file>: broken"),
            (
                "window_exe=^Tajna Gra.exe$:max_framerate=60",
                "window_exe=<file>$:max_framerate=60",
            ),
            ("cannot start ffmpeg.exe: 5", "cannot start ffmpeg.exe: 5"),
            ("nvwgf2umx.dll+0x1234", "nvwgf2umx.dll+0x1234"),
        ]);
    }

    #[test]
    fn whatever_is_in_quotes_is_a_name() {
        check(&[
            (
                "album \"Moja kolekcja\" already exists",
                "album \"<name>\" already exists",
            ),
            ("Album „Wakacje” zniknie", "Album \"<name>\" zniknie"),
            (
                r#"path: "C:\\Gry\\x (os error 3)""#,
                "path: \"<path>\" (os error 3)",
            ),
            ("a \"\" b", "a \"\" b"),
            ("clip \"a \"b\" c\" is gone", "clip \"<name>\" is gone"),
            ("\"<path>\" x \"<name>\"", "\"<path>\" x \"<name>\""),
        ]);
    }

    #[test]
    fn addresses_accounts_and_keys_go() {
        check(&[
            (
                "GET https://a.example.com/x?token=abc failed",
                "GET <url> failed",
            ),
            (
                "error (http://localhost:8090/v1): 500",
                "error (<url>): 500",
            ),
            ("www.example.pl/x", "<url>"),
            (
                "mail to jan.nowak+x@example.co.uk now",
                "mail to <email> now",
            ),
            ("żółw@poczta.pl", "<email>"),
            (
                "dns error for fra.cloud.appwrite.io",
                "dns error for <host>",
            ),
            (
                "connect 192.168.1.17:8080 refused",
                "connect <ip>:8080 refused",
            ),
            ("from fe80::1ff:fe23:4567:890a to ::1", "from <ip> to <ip>"),
            ("2001:0db8:85a3:0000:0000:8a2e:0370:7334", "<ip>"),
            ("card 00:1a:2b:3c:4d:5e", "card <ip>"),
            ("user 123456789012345678", "user <token>"),
            ("Bearer abc.def", "Bearer <token>"),
            ("Authorization: Bearer x1", "Authorization <token>"),
            ("refresh_token=1//0gabc x", "refresh_token <token> x"),
            ("password: tajne", "password <token>"),
            (
                "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0In0.abc-DEF",
                "<token>",
            ),
            ("AIzaSyD-9tSrke72PouQMnMX-a7eZSW0jkFMBWY", "<token>"),
            (
                "device {0.0.0.00000000}.{929C73A5-E523-4BB7-A795-11149C5AA804} lost",
                "device <id> lost",
            ),
            ("id 929c73a5-e523-4bb7-a795-11149c5aa804", "id <id>"),
        ]);
    }

    #[test]
    fn the_user_and_the_computer_go_in_every_spelling() {
        check(&[
            ("ŻANETA and żaneta_2", "<user> and <user>_2"),
            ("jan, January", "<user>, January"),
            ("on komputer-żanety!", "on <computer>!"),
        ]);
        let own = Filter::of_this_computer();
        for name in ["USERNAME", "COMPUTERNAME", "USER", "HOME", "USERPROFILE"] {
            let Ok(value) = std::env::var(name) else {
                continue;
            };
            if value.len() < 3 {
                continue;
            }
            for text in [format!("is [{value}] here"), value.to_uppercase()] {
                let text = own.clean(&text).to_lowercase();
                assert!(!text.contains(&value.to_lowercase()), "{name}");
            }
        }
    }

    #[test]
    fn technical_text_stays() {
        for text in [
            "[h264_nvenc @ 0000022fe1c5d180] OpenEncodeSessionEx failed: out of memory (10)",
            "ddagrab → h264_nvenc, 1920x1080, 59.94 fps, 16000000 b/s",
            "exit code: 0xc0000005",
            "-f lavfi -i testsrc2=size=1280x720:rate=60 -c:v libx264 -b:v 16000000 pipe:1",
            "expr:isnan(prev_forced_t)+gte(t,prev_forced_t+2)",
            "ffmpeg version 8.1-full_build, Windows 10.0.26300, driver 32.0.15.9186",
            "12:34:56.789 n/a 3/4 a::b std::io::Error",
            "clip #3 game #1 F8 Ctrl+Shift+F8",
            "Failed to open /dev/dri/renderD128: Permission denied",
            "panicked at slint-1.19.1/src/lib.rs:10:3, crates/engine/src/lib.rs:12:5",
            "hevc_nvenc_10bit main10 yuv420p DXGI_ERROR_DEVICE_REMOVED",
        ] {
            assert_eq!(clean(text), text);
        }
    }

    #[test]
    fn strange_text_is_no_trouble() {
        let odd = [
            "",
            "\"",
            "\\",
            "/",
            ":",
            "C:",
            "C:\\",
            "((((",
            "))))",
            "'",
            ".",
            "..",
            "<",
            "<<path>",
            "@",
            "a@",
            "://",
            "0x",
            "=",
            "{",
            "{0.0.",
            "ß\u{130}\u{0}\u{1b}[31m",
            "os error ",
            "token=",
            "token: ",
            "::",
            "file:/",
            "„",
            "~/",
        ];
        for a in odd {
            for b in ["", " ", "x", "\\", "\"", ".mp4", "0", "/"] {
                for text in [
                    format!("{a}{b}"),
                    format!("{b}{a}{a}"),
                    format!("{b}{a}{b}"),
                ] {
                    let once = clean(&text);
                    assert_eq!(clean(&once), once, "{text}");
                }
            }
        }
        // The other quote is cut off.
        let long = format!("\"{}", "Tajne ".repeat(4000));
        assert!(!clean(&long).contains("Tajne"));
        assert!(!clean("a\nC:\\Tajne x\r\nb").contains("Tajne"));
    }
}
