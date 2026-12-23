//! Gives the Windows executable its icon and version information.

fn main() {
    println!("cargo::rerun-if-changed=../../assets/uyuflow.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("../../assets/uyuflow.ico").set("ProductName", "uyuflow").set("FileDescription", "uyuflow");
        if let Err(e) = r.compile() {
            println!("cargo::warning=The executable has no icon: {e}");
        }
    }
}
