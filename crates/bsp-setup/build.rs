//! Embeds the Backspin icon, the asInvoker manifest and the version info (Northbyte as the
//! publisher) into `Backspin Setup.exe`: the setup installs per user and never asks for admin
//! rights, and the download, the Apps & Features entry and the file properties show the app's mark.
//! The file name is the shipped one, `bsp_setup::layout::SETUP_EXE`.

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
            .set("FileDescription", "Backspin Setup")
            .set("InternalName", "Backspin Setup")
            .set("OriginalFilename", "Backspin Setup.exe");
        resource.compile().expect("embed the Windows icon resource");
    }
}
