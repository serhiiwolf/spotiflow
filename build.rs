fn main() {
    println!("cargo:rerun-if-changed=assets/spotiflow.ico");

    #[cfg(target_os = "windows")]
    {
        if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
            let mut res = winres::WindowsResource::new();
            res.set_icon("assets/spotiflow.ico");
            if let Err(err) = res.compile() {
                println!("cargo:warning=Failed to embed Windows icon resource: {err}");
            }
        }
    }
}
