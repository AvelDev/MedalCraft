fn main() {
    #[cfg(feature = "gui")]
    {
        let config = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into());
        slint_build::compile_with_config("ui/app.slint", config).expect("compile Slint UI");
    }
    version_for_logs();
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        windows_resources();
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
