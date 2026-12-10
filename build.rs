// Embeds the icon and version details in the exe (regenerate the icon with
// `cargo run --example make_icons`).
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("FileDescription", "DCS Tablet Kneeboard");
        res.set("ProductName", "DCS Tablet Kneeboard");
        if let Err(e) = res.compile() {
            println!("cargo:warning=couldn't embed the icon: {e}");
        }
    }
}
