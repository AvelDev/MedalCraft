fn main() {
    #[cfg(feature = "gui")]
    {
        let config = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into());
        slint_build::compile_with_config("ui/app.slint", config).expect("compile Slint UI");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        windows_resources();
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
