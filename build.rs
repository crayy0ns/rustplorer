fn main() {
    println!("cargo:rerun-if-changed=assets/rustplorer.ico");

    #[cfg(target_os = "windows")]
    {
        let ico = std::path::Path::new("assets/rustplorer.ico");
        if ico.exists() {
            let mut res = winres::WindowsResource::new();
            res.set_icon("assets/rustplorer.ico")
                .set("ProductName", "Rustplorer")
                .set(
                    "FileDescription",
                    "Rustplorer — Fast Privacy-Focused Rust Browser",
                );
            if let Err(e) = res.compile() {
                println!("cargo:warning=Skipping Windows icon embedding: {e}");
            }
        }
    }
}
