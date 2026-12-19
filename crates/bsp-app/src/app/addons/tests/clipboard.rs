//! The app reaches Windows' clipboard. Without eframe's `clipboard` feature egui-winit keeps a
//! clipboard inside the process: Ctrl+V reads it (empty), sends no paste and swallows the key, and
//! `copy_text` never leaves the app. That is how every paste into an add-on's field and every copy
//! of the app (a link, a toast's Copy, the activity) failed in the shipped build. egui-winit's
//! clipboard is private, and a test must not touch the user's clipboard, so this reads the build's
//! own records: the workspace asks for the feature, and the resolved graph links egui-winit to
//! arboard, the crate it reaches Windows through.

/// The `[[package]]` block of `name` in `lock`.
fn package<'a>(lock: &'a str, name: &str) -> &'a str {
    let head = format!("[[package]]\nname = \"{name}\"\n");
    let start = lock.find(&head).unwrap_or_else(|| panic!("{name} is in Cargo.lock"));
    let rest = &lock[start + head.len()..];
    rest.find("[[package]]").map_or(rest, |end| &rest[..end])
}

#[test]
fn the_app_links_egui_winit_to_the_windows_clipboard() {
    let manifest = include_str!("../../../../../../Cargo.toml");
    let eframe = manifest.lines().find(|line| line.starts_with("eframe = ")).unwrap();
    assert!(eframe.contains("\"clipboard\""), "eframe's clipboard feature: {eframe}");
    let lock = include_str!("../../../../../../Cargo.lock").replace("\r\n", "\n");
    let winit = package(&lock, "egui-winit");
    assert!(winit.contains("\"arboard\""), "egui-winit links arboard:\n{winit}");
}
