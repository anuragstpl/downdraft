// Gives the Windows executable its icon and version details. Never fails the build:
// without a Windows resource compiler the app simply has the default icon in Explorer
// (the window and taskbar icon are set at runtime either way).
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    // The *target* decides, so this also works when cross-compiling from Linux with MinGW.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "Slipstream");
        res.set("FileDescription", "Slipstream download manager");
        if let Err(error) = res.compile() {
            println!("cargo:warning=Windows icon not embedded: {error}");
        }
    }
}
