#[cfg(feature = "gui")]
slint::slint! {
    export component MainWindow inherits Window {
        title: "MedalCraft";
        width: 560px;
        height: 200px;
        Text {
            text: "MedalCraft — szkielet aplikacji\nNagrywanie i chmura: w przygotowaniu";
            horizontal-alignment: center;
            vertical-alignment: center;
        }
    }
}
#[cfg(feature = "gui")]
fn main() -> Result<(), slint::PlatformError> {
    MainWindow::new()?.run()
}
#[cfg(not(feature = "gui"))]
fn main() {
    println!("GUI: cargo run -p medalcraft-desktop --features gui");
}
