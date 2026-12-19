// The app's icon as resource 1: GPUI gives it to every window, and the tray loads it too.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let dir = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico = dir.join("assets/icon.ico").canonicalize().expect("assets/icon.ico");
    println!("cargo:rerun-if-changed={}", ico.display());
    let rc = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("app.rc");
    // rc takes forward slashes; a "\\?\" prefix it does not.
    let path = ico.display().to_string().trim_start_matches(r"\\?\").replace('\\', "/");
    std::fs::write(&rc, format!("1 ICON \"{path}\"\n")).unwrap();
    embed_resource::compile(&rc, embed_resource::NONE).manifest_optional().unwrap();
}
