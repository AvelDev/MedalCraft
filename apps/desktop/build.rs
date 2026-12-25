fn main() {
    #[cfg(feature = "gui")]
    {
        let config = slint_build::CompilerConfiguration::new()
            .with_style("fluent-dark".into())
            .with_bundled_translations(TRANSLATIONS)
            .with_default_translation_context(slint_build::DefaultTranslationContext::None);
        slint_build::compile_with_config("ui/app.slint", config).expect("compile Slint UI");
        translations_for_rust();
    }
    version_for_logs();
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        windows_resources();
    }
}

#[cfg(feature = "gui")]
const TRANSLATIONS: &str = "lang";

/// The same files that Slint reads, as a table for the texts made in Rust. Every language has
/// a list in the order of `KEYS`; an empty entry has no translation.
#[cfg(feature = "gui")]
fn translations_for_rust() {
    use std::{collections::BTreeMap, fmt::Write, path::Path};
    println!("cargo:rerun-if-changed={TRANSLATIONS}");
    let mut folders: Vec<_> = std::fs::read_dir(TRANSLATIONS)
        .expect("read the translations")
        .map(|entry| entry.expect("read the translations").path())
        .collect();
    folders.sort();
    let mut keys: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut languages = Vec::new();
    for folder in folders {
        let file = folder.join("LC_MESSAGES/medalcraft-desktop.po");
        println!("cargo:rerun-if-changed={}", file.display());
        let catalog = rspolib::pofile(file.as_path()).expect("read a translation");
        let mut texts = BTreeMap::new();
        for e in catalog.entries.iter().filter(|e| !e.obsolete) {
            let key = (e.msgctxt.clone().unwrap_or_default(), e.msgid.clone());
            keys.insert(key.clone(), 0);
            let forms = if e.msgid_plural.is_some() {
                e.msgstr_plural.clone()
            } else {
                e.msgstr.iter().cloned().collect()
            };
            if forms.iter().all(|f| !f.is_empty()) {
                texts.insert(key, forms);
            }
        }
        let code = folder.file_name().expect("a folder").to_string_lossy();
        let rule = catalog.metadata.get("Plural-Forms").and_then(|h| {
            h.split_once("plural=")?
                .1
                .split(';')
                .next()
                .map(str::to_owned)
        });
        languages.push((code.into_owned(), rule.expect("Plural-Forms"), texts));
    }
    let mut out = String::from("pub const KEYS: &[(&str, &str)] = &[\n");
    for (ctx, id) in keys.keys() {
        writeln!(out, "    ({ctx:?}, {id:?}),").expect("write");
    }
    out.push_str("];\n\npub const CATALOGS: &[Catalog] = &[\n");
    for (code, rule, texts) in &languages {
        let plural = rust_rule(rule);
        writeln!(
            out,
            "Catalog {{ code: {code:?}, plural: |n| {plural}, texts: &["
        )
        .expect("write");
        for key in keys.keys() {
            let forms = texts.get(key).map_or(&[][..], Vec::as_slice);
            writeln!(out, "    &{forms:?},").expect("write");
        }
        out.push_str("] },\n");
    }
    out.push_str("];\n");
    let to = std::env::var("OUT_DIR").expect("OUT_DIR");
    std::fs::write(Path::new(&to).join("lang.rs"), out).expect("write the translations");
}

/// `a ? 0 : b ? 1 : 2` of the header, without other nesting, as an expression in Rust.
#[cfg(feature = "gui")]
fn rust_rule(rule: &str) -> String {
    match rule.split_once('?') {
        Some((condition, rest)) => {
            let (yes, no) = rest.split_once(':').expect("a plural rule");
            format!("if {condition} {{ {yes} }} else {{ {} }}", rust_rule(no))
        }
        None if rule.contains('n') => format!("usize::from({rule})"),
        None => format!("{{ let _ = n; {rule} }}"),
    }
}

/// Which code this is. Without git, such as in an archive with the sources, nobody knows.
fn version_for_logs() {
    use std::process::Command;
    let git = |args: &[&str]| {
        let out = Command::new("git").args(args).output().ok()?;
        let text = String::from_utf8(out.stdout).ok()?.trim().to_owned();
        (out.status.success() && !text.is_empty()).then_some(text)
    };
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=MEDALCRAFT_COMMIT");
    let given = std::env::var("MEDALCRAFT_COMMIT").ok();
    let commit = given.filter(|c| !c.is_empty()).or_else(|| {
        // Changes with every commit and every change of the branch.
        let log = git(&["rev-parse", "--git-path", "logs/HEAD"])?;
        if std::path::Path::new(&log).exists() {
            println!("cargo:rerun-if-changed={log}");
        }
        git(&["rev-parse", "--short=10", "HEAD"])
    });
    let commit = commit.unwrap_or_else(|| "unknown".into());
    println!("cargo:rustc-env=MEDALCRAFT_COMMIT={commit}");
    for name in ["TARGET", "PROFILE"] {
        let value = std::env::var(name).unwrap_or_default();
        println!("cargo:rustc-env=MEDALCRAFT_{name}={value}");
    }
}

/// The icon and what the properties of the file say; the version comes from Cargo.toml.
fn windows_resources() {
    // Made by assets/icon/make.py
    const ICON: &str = "../../assets/icon/medalcraft.ico";
    println!("cargo:rerun-if-changed={ICON}");
    println!("cargo:rerun-if-changed=build.rs");
    winresource::WindowsResource::new()
        .set_icon(ICON)
        .set("FileDescription", "MedalCraft")
        .set("ProductName", "MedalCraft")
        .set("OriginalFilename", "medalcraft-desktop.exe")
        .set("LegalCopyright", "GPL-3.0-or-later")
        .compile()
        .expect("compile Windows resources");
}
