fn main() {
    slint_build::compile("ui/app.slint").expect("ui/app.slint");

    // Pe Windows: iconița din Explorer / bara de activități și detaliile din Proprietăți
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icons/nexusdeck.ico");
        res.set("ProductName", "NexusDeck");
        res.set("FileDescription", "NexusDeck Game Launcher");
        res.set("CompanyName", "NexusDeck");
        res.set("OriginalFilename", "nexusdeck.exe");
        if let Err(e) = res.compile() {
            panic!("winresource: {e}");
        }
    }
}
