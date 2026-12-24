//! Embeds the Backspin icon, the asInvoker manifest and the version info (Northbyte as the
//! publisher) into the Backspin Cloud add-on's program, as the recorder and the app
//! do: Task Manager and the file properties show the app's mark and the add-on's name. The
//! file name is the shipped one, `exe` in `addon.json`.

fn main() {
    const ICON: &str = "../../assets/icon/backspin.ico";
    const MANIFEST: &str = "../../assets/icon/backspin.manifest";
    // The publisher in the file properties: Northbyte, no person's name.
    const COPYRIGHT: &str = "\u{a9} 2026 Northbyte. Licensed under FSL-1.1-ALv2.";
    println!("cargo:rerun-if-changed={ICON}");
    println!("cargo:rerun-if-changed={MANIFEST}");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon(ICON)
            .set_manifest_file(MANIFEST)
            .set("ProductName", "Backspin")
            .set("CompanyName", "Northbyte")
            .set("LegalCopyright", COPYRIGHT)
            .set("FileDescription", "Backspin Cloud Storage")
            .set("InternalName", "Backspin Cloud Storage")
            .set("OriginalFilename", "Backspin Cloud Storage.exe");
        resource.compile().expect("embed the Windows icon resource");
    }
}
