//! Embeds the Backspin icon, the asInvoker manifest and the version info into `Backspin.exe`, so
//! Explorer, the taskbar, shortcuts and the file properties show them, with Northbyte as the
//! publisher. `tools/render-icon` renders the icon from `assets/icon/backspin.svg`. The file name
//! is the shipped one, `bsp_model::exe::APP`.
//!
//! The app's manifest is the shared one plus the segment heap: Windows' newer heap kept the app's
//! private bytes lower through the memory tour (measured on the memory tour). The recorder keeps
//! the default heap; nobody measured its recording path on the other. The composed manifest is
//! embedded from a file in `OUT_DIR`: winresource writes an inline manifest line by line with a
//! space before each, and XML wants its declaration as the file's first bytes.
//!
//! The build's commit and date: `scripts/ship.ps1` and `ci/build-release.sh` set `BSP_BUILD_COMMIT`
//! (the short hash, `+` after it when the tree had changes) and `BSP_BUILD_DATE` (`YYYY-MM-DD`,
//! UTC); this script checks their form and hands them to the code, which reads them with
//! `option_env!` (`app::parts::about`). A check, test or `cargo run` sets neither, and the
//! settings' About then says "Local build".
//!
//! The build's channel: `BSP_CHANNEL=store` makes the store build, which shows no tip link
//! (`ui_settings::Channel`); unset or `direct` is the direct download. `ci/build-release.sh` sets
//! it for the store folder; any other value stops the build.

/// What only the app adds to the shared manifest, before its closing tag.
const SEGMENT_HEAP: &str = r#"  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <heapType xmlns="http://schemas.microsoft.com/SMI/2020/WindowsSettings">SegmentHeap</heapType>
    </windowsSettings>
  </application>
"#;

fn main() {
    const ICON: &str = "../../assets/icon/backspin.ico";
    const MANIFEST: &str = "../../assets/icon/backspin.manifest";
    // The publisher in the file properties: Northbyte, no person's name.
    const COPYRIGHT: &str = "\u{a9} 2026 Northbyte. Licensed under FSL-1.1-ALv2.";
    const END: &str = "</assembly>";
    println!("cargo:rerun-if-changed={ICON}");
    println!("cargo:rerun-if-changed={MANIFEST}");
    build_data();
    channel();
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        let shared = std::fs::read_to_string(MANIFEST).expect("read the shared manifest");
        assert!(shared.contains(END), "the shared manifest ends with {END}");
        let manifest = shared.replacen(END, &format!("{SEGMENT_HEAP}{END}"), 1);
        assert!(manifest.starts_with("<?xml"), "the manifest starts with its XML declaration");
        let out_dir = std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR");
        let composed = std::path::Path::new(&out_dir).join("backspin.manifest");
        std::fs::write(&composed, manifest).expect("write the app's manifest");
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon(ICON)
            .set_manifest_file(composed.to_str().expect("OUT_DIR is UTF-8"))
            .set("ProductName", "Backspin")
            .set("CompanyName", "Northbyte")
            .set("LegalCopyright", COPYRIGHT)
            .set("FileDescription", "Backspin")
            .set("InternalName", "Backspin")
            .set("OriginalFilename", "Backspin.exe");
        resource.compile().expect("embed the Windows icon resource");
    }
}

/// Hands `BSP_BUILD_COMMIT` and `BSP_BUILD_DATE` to the code when they are set (module doc); a
/// value of another form stops the build, so a ship never shows a wrong line.
fn build_data() {
    const COMMIT: &str = "BSP_BUILD_COMMIT";
    const DATE: &str = "BSP_BUILD_DATE";
    println!("cargo:rerun-if-env-changed={COMMIT}");
    println!("cargo:rerun-if-env-changed={DATE}");
    if let Ok(commit) = std::env::var(COMMIT) {
        let hash = commit.strip_suffix('+').unwrap_or(&commit);
        let is_hash = (7..=40).contains(&hash.len()) && hash.bytes().all(|b| b.is_ascii_hexdigit());
        assert!(is_hash, "{COMMIT} is a short commit hash, maybe with +: {commit:?}");
        println!("cargo:rustc-env={COMMIT}={commit}");
    }
    if let Ok(date) = std::env::var(DATE) {
        let digits = date.bytes().enumerate().all(|(at, b)| match at {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        });
        assert!(date.len() == 10 && digits, "{DATE} is YYYY-MM-DD: {date:?}");
        println!("cargo:rustc-env={DATE}={date}");
    }
}

/// Hands `BSP_CHANNEL` to the code when it is set (module doc); a value other than `store` or
/// `direct` stops the build, so a typo never ships a store build that asks for tips.
fn channel() {
    const CHANNEL: &str = "BSP_CHANNEL";
    println!("cargo:rerun-if-env-changed={CHANNEL}");
    if let Ok(channel) = std::env::var(CHANNEL) {
        assert!(
            matches!(channel.as_str(), "store" | "direct"),
            "{CHANNEL} is store or direct: {channel:?}"
        );
        println!("cargo:rustc-env={CHANNEL}={channel}");
    }
}
