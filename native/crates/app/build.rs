//! Windows: the stack size, and the icon, name and version that Explorer, the
//! task manager and the taskbar show for the executable.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // The main thread draws the whole window, and a nested answer (a table in a
    // list in a message) goes deeper than the 1 MB that Windows gives it.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/STACK:{}", 8 * 1024 * 1024);
    }
    #[cfg(windows)]
    windows_resource();
}

#[cfg(windows)]
fn windows_resource() {
    const ICON: &str = "../../../src-tauri/icons/icon.ico";
    println!("cargo:rerun-if-changed={ICON}");
    println!("cargo:rerun-if-env-changed=DENI_AI_CHANNEL");
    let canary = std::env::var("DENI_AI_CHANNEL").as_deref() == Ok("canary");
    // The same names as `Flavor::product_name` in desktop-shell.
    let name = if canary { "Deni AI Canary" } else { "Deni AI" };
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon(ICON)
        .set("ProductName", name)
        .set("FileDescription", name)
        .set("CompanyName", "deniai")
        .set("LegalCopyright", "Deni AI contributors, MIT License");
    // Without the Windows SDK's rc.exe the app still builds, only without an icon.
    if let Err(error) = resource.compile() {
        println!("cargo:warning=no icon and version info in the executable: {error}");
    }
}
