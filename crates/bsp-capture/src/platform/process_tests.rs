use super::{ImageQuery, image_path, map_device, resolve, table_path};

/// A drive letter remapped since the cache was read: the cached hit no longer names its device,
/// so the cache is read again and the path takes the drive that names the device now.
#[test]
fn a_remapped_drive_letter_refreshes_the_device_cache() {
    let device = |d: &str| d.to_owned();
    let mut devices = vec![("X:".to_owned(), device(r"\Device\HarddiskVolume5"))];
    let now = [("X:", r"\Device\HarddiskVolume7"), ("Y:", r"\Device\HarddiskVolume5")];
    let one = |drive: &str| now.iter().find(|(d, _)| *d == drive).map(|(_, v)| device(v));
    let all = || now.iter().map(|(d, v)| (device(d), device(v))).collect();
    let nt = r"\Device\HarddiskVolume5\Games\x.exe";
    assert_eq!(resolve(&mut devices, nt, one, all).as_deref(), Some(r"Y:\Games\x.exe"));
    assert_eq!(devices.len(), 2, "the cache was read again");
    let mut calls = 0;
    let path = resolve(&mut devices, nt, one, || {
        calls += 1;
        Vec::new()
    });
    assert_eq!((path.as_deref(), calls), (Some(r"Y:\Games\x.exe"), 0), "a valid hit keeps it");
}

/// A device path becomes the drive path whose device it starts with, compared without case and
/// only at a separator; a device without a drive letter maps to nothing.
#[test]
fn an_nt_path_maps_to_the_drive_whose_device_it_starts_with() {
    let devices = [
        ("C:".to_owned(), r"\Device\HarddiskVolume3".to_owned()),
        ("D:".to_owned(), r"\Device\HarddiskVolume31".to_owned()),
    ];
    let cases = [
        (r"\Device\HarddiskVolume3\Games\x.exe", Some(r"C:\Games\x.exe")),
        (r"\device\harddiskvolume31\SteamLibrary\a.exe", Some(r"D:\SteamLibrary\a.exe")),
        (r"\Device\HarddiskVolume4\a.exe", None),
        (r"\Device\Mup\server\share\a.exe", None),
    ];
    for (nt, expected) in cases {
        assert_eq!(map_device(&devices, nt).as_deref(), expected, "{nt}");
    }
}

/// The process table names this test's own executable without a handle, as the limited open
/// names it (rule `testing`, Platform FFI; the handle count is `tools/ac-proof`'s).
#[test]
#[ignore = "platform: reads the kernel's process table and opens this test's own process"]
fn the_process_table_names_this_process_as_the_limited_open_does() {
    let pid = std::process::id();
    let nt = table_path(pid).expect("the process table names this process");
    assert!(nt.starts_with(r"\Device\"), "{nt}");
    let ImageQuery::Path(path) = image_path(pid) else { panic!("a path") };
    let ImageQuery::Path(opened) = super::opened_path(pid) else { panic!("a path") };
    assert!(path.eq_ignore_ascii_case(&opened), "{path} against {opened}");
    assert_eq!(table_path(u32::MAX - 3), None, "no such process");
}
