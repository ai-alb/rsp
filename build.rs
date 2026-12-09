// Windows: put the icon and the exe description into rsmus.exe (Explorer / taskbar). Other targets: nothing to do.
fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/rsmus.ico");
        res.set("FileDescription", "rsmus");
        res.set("ProductName", "rsmus");
        res.set("OriginalFilename", "rsmus.exe");
        if let Err(e) = res.compile() {
            println!("cargo:warning=embedding the icon failed: {e}");
        }
    }
}
