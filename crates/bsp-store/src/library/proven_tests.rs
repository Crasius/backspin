//! Files that are held, and whose they are.

use std::fs;
use std::io::Write as _;
use std::time::Duration;

use bsp_model::clip::ClipKind;

use super::*;
use crate::library::rename;
use crate::scratch::{Scratch, copy_of, sidecar, write_clip};

#[test]
fn a_held_file_is_read_by_others_and_changed_by_nobody() {
    let scratch = Scratch::new("held-file");
    let (path, other) = (scratch.path().join("a.mp4"), scratch.path().join("b.mp4"));
    fs::write(&path, b"proven").unwrap();
    fs::write(&other, b"another").unwrap();
    let held = HeldFile::open(&path).unwrap();
    fs::rename(&other, &path).unwrap_err();
    fs::rename(&path, scratch.path().join("c.mp4")).unwrap_err();
    fs::remove_file(&path).unwrap_err();
    fs::write(&path, b"new").unwrap_err();
    assert_eq!(fs::read(&path).unwrap(), b"proven");
    drop(held);
    fs::rename(&other, &path).unwrap();

    // One that somebody writes proves nothing.
    let written = File::options().append(true).open(&path).unwrap();
    HeldFile::open(&path).unwrap_err();
    drop(written);
    HeldFile::open(&path).unwrap();
}

/// What a download needs: the file it writes is the file that gets the name, and a file that came
/// there meanwhile stays.
#[test]
fn a_held_file_gets_a_free_name_and_never_another_ones() {
    let scratch = Scratch::new("held-rename");
    let folder = scratch.path().join("deep".repeat(30)).join("deeper".repeat(30));
    fs::create_dir_all(&folder).unwrap();
    let (temp, video) = (folder.join(".a.tmp"), folder.join("a.mp4"));
    assert!(video.as_os_str().len() > 260, "longer than Windows takes without being told");
    let mut own = HeldFile::open_to_write(&temp, File::options().create_new(true)).unwrap();
    own.file().write_all(b"fetched").unwrap();
    HeldFile::open_to_write(&temp, File::options().create_new(true)).unwrap_err();
    fs::rename(&temp, &video).unwrap_err();
    let identity = own.identity().unwrap();

    fs::write(&video, b"came meanwhile").unwrap();
    let taken = own.rename(&video).unwrap_err();
    assert_eq!(taken.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(
        (fs::read(&video).unwrap().as_slice(), own.path()),
        (&b"came meanwhile"[..], &*temp)
    );

    fs::remove_file(&video).unwrap();
    own.rename(&video).unwrap();
    assert_eq!((own.path(), temp.exists()), (&*video, false));
    drop(own);
    assert_eq!(fs::read(&video).unwrap(), b"fetched");
    assert_eq!(FileIdentity::at(&video).unwrap(), identity, "it is the same one under each name");
    fs::copy(&video, &temp).unwrap();
    assert_ne!(FileIdentity::at(&temp).unwrap(), identity, "and a copy is another one");
    let written_down = serde_json::to_string(&identity).unwrap();
    assert_eq!(serde_json::from_str::<FileIdentity>(&written_down).unwrap(), identity);
}

#[test]
fn held_files_go_together_or_not_at_all() {
    let scratch = Scratch::new("held-delete");
    let paths = ["a.mp4", "a.json", "a.jpg"].map(|name| scratch.path().join(name));
    for path in &paths {
        fs::write(path, b"x").unwrap();
    }
    // Readers do not keep a file, and neither does its mark that it is only to be read.
    let reader = File::open(&paths[0]).unwrap();
    let mut only_read = fs::metadata(&paths[1]).unwrap().permissions();
    only_read.set_readonly(true);
    fs::set_permissions(&paths[1], only_read).unwrap();
    let held = || paths.iter().map(|path| HeldFile::open(path).unwrap()).collect::<Vec<_>>();
    HeldFile::delete_all(held()).unwrap();
    assert!(!paths.iter().any(|path| path.exists()));
    drop(reader);

    // Windows deletes no program that runs; so nothing goes.
    let runs = scratch.path().join("runs.exe");
    let system = std::env::var_os("SystemRoot").unwrap();
    fs::copy(PathBuf::from(system).join("System32").join("findstr.exe"), &runs).unwrap();
    let mut program = std::process::Command::new(&runs);
    program.arg("x").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null());
    let mut program = program.spawn().unwrap();
    fs::write(&paths[0], b"x").unwrap();
    let both = [&paths[0], &runs].map(|path| HeldFile::open(path).unwrap());
    HeldFile::delete_all(Vec::from(both)).unwrap_err();
    assert!(paths[0].exists() && runs.exists());
    drop(program.stdin.take());
    program.wait().unwrap();
}

/// The three answers: yes, no and "cannot tell".
#[test]
fn a_clip_is_held_only_when_its_files_say_that_it_is_the_one() {
    let scratch = Scratch::new("held-clip");
    let paths = scratch.paths();
    let id = ClipId::from_u128(1);
    let video = write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Auto, 0), b"video");
    let clip = HeldClip::of(id, &video).unwrap();
    let entry = clip.entry().clone();
    assert_eq!(entry, crate::library::read_entry(&video).unwrap());
    let own = clip.video().unwrap().identity().unwrap();
    drop(clip);

    let renamed = rename(&entry, "Ace").unwrap();
    assert!(matches!(HeldClip::of(id, &video), Err(NotProven::NotThere)));
    let clip = HeldClip::of(id, &renamed.video_path).unwrap();
    assert_eq!(clip.video().unwrap().identity().unwrap(), own, "its video by another name");
    drop(clip);

    fs::write(&video, b"being saved").unwrap();
    assert!(matches!(HeldClip::of(id, &video), Err(NotProven::Anothers)));
    write_clip(&paths, "a", &sidecar(2, "cs2", ClipKind::Auto, 0), b"another");
    assert!(matches!(HeldClip::of(id, &video), Err(NotProven::Anothers)));
    fs::write(video.with_extension("json"), b"{").unwrap();
    assert!(matches!(HeldClip::of(id, &video), Err(NotProven::CannotTell(_))));
    let written = File::options().append(true).open(&renamed.video_path).unwrap();
    assert!(matches!(HeldClip::of(id, &renamed.video_path), Err(NotProven::CannotTell(_))));
    drop(written);

    // Only on a copy, and nowhere at all.
    let standing = |s: &mut Sidecar| s.copies.push(copy_of(&renamed, true));
    crate::library::update_sidecar(&renamed, standing).unwrap();
    fs::remove_file(&renamed.video_path).unwrap();
    let clip = HeldClip::of(id, &renamed.video_path).unwrap();
    assert!(clip.video().is_none());
    assert_eq!(clip.entry().size, renamed.size);
    drop(clip);
    crate::library::update_sidecar(&renamed, |s| s.copies.clear()).unwrap();
    let clip = HeldClip::of(id, &renamed.video_path).unwrap();
    assert_eq!(clip.entry().size, ByteSize::ZERO);
}

/// Who reads a clip's files gets those of that clip, or none; and nobody renames or cuts it meanwhile.
#[test]
fn what_is_read_while_it_stays_is_the_clips() {
    let scratch = Scratch::new("while-it-stays");
    let paths = scratch.paths();
    let id = ClipId::from_u128(1);
    let video = write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Auto, 0), b"video");
    // A player that has the video open, and lets nobody change it, is in nobody's way.
    let player = OpenOptions::new().read(true).share_mode(1).open(&video).unwrap();
    let read = |clip: ClipId| {
        while_it_stays(clip, &video, |(bytes, own), placed| {
            assert_eq!(bytes, fs::read(video.with_extension("json")).unwrap());
            let other = move || ClipLock::take_within(clip, Some(Duration::ZERO)).is_ok();
            assert!(!std::thread::spawn(other).join().unwrap(), "it is held");
            (own.id, placed.map(|(size, _)| size.as_bytes()))
        })
    };
    assert_eq!(read(id).unwrap(), (id, Some(5)));
    assert!(matches!(read(ClipId::from_u128(2)), Err(NotProven::Anothers)));
    drop(player);
    fs::remove_file(&video).unwrap();
    assert_eq!(read(id).unwrap(), (id, None));
    fs::write(video.with_extension("json"), b"{").unwrap();
    assert!(matches!(read(id), Err(NotProven::CannotTell(_))));
    fs::remove_file(video.with_extension("json")).unwrap();
    assert!(matches!(read(id), Err(NotProven::NotThere)));
}
