use std::cell::RefCell;
use std::fs;
use std::io::Write as _;
use std::os::windows::fs::{FileTimesExt as _, OpenOptionsExt as _};
use std::rc::Rc;
use std::time::Duration;

use bsp_model::clip::{ClipKind, InputOverlay};

use super::*;
use crate::library::catalogue::seams::{self, Moment};
use crate::library::{CopyPatch, cut_video, patch_copy, read_entry, scan, update_sidecar};
use crate::scratch::{Scratch, copy_of, sidecar, write_clip};

/// A clip with an input track and an overlay of its own.
fn clip(scratch: &Scratch) -> ClipEntry {
    let video = write_clip(
        &scratch.paths(),
        "Ace",
        &sidecar(1, "cs2", ClipKind::Manual, 1_000),
        b"the whole video",
    );
    fs::write(input_path(&video), b"track").unwrap();
    let own = Some(InputOverlay { on: true, ..InputOverlay::default() });
    update_sidecar(&Catalogue::of(&scratch.paths()), &read_entry(&video).unwrap(), |sidecar| {
        sidecar.overlay = own;
    })
    .unwrap()
}

/// Regression: a copy brought the track back that the user had removed, as if it were lost.
#[test]
fn a_removed_track_never_comes_back_and_a_lost_one_does() {
    let scratch = Scratch::new("input-removed");
    let entry = clip(&scratch);
    let track = input_path(&entry.video_path);
    assert!(!put_back(&entry, b"another").unwrap(), "it has its own");
    fs::remove_file(&track).unwrap();
    assert!(put_back(&entry, b"track").unwrap());

    let removed = remove_input(&Catalogue::of(&scratch.paths()), &entry).unwrap();
    assert!(removed.sidecar.input_removed && !track.exists());
    assert_eq!(removed.sidecar.overlay, None);
    assert_eq!(read_entry(&entry.video_path).unwrap(), removed);
    assert!(!put_back(&entry, b"track").unwrap(), "though the caller read the clip before");
    assert!(!track.exists());
}

/// A track a program holds cannot go: the clip stays as it was, overlay and all.
#[test]
fn a_removal_that_fails_leaves_the_clip_as_it_was() {
    let scratch = Scratch::new("input-held");
    let entry = clip(&scratch);
    let track = input_path(&entry.video_path);
    let held = fs::OpenOptions::new().read(true).share_mode(1).open(&track).unwrap();
    assert!(remove_input(&Catalogue::of(&scratch.paths()), &entry).is_err());
    drop(held);
    assert_eq!(read_entry(&entry.video_path).unwrap(), entry);
    assert!(track.exists());
}

/// The process died after it wrote the mark: a cut makes no track of the clip from the file that stayed.
#[test]
fn a_removal_that_died_brings_no_track_back() {
    let scratch = Scratch::new("input-died");
    let entry = clip(&scratch);
    let track = input_path(&entry.video_path);
    let marked = update_sidecar(&Catalogue::of(&scratch.paths()), &entry, |sidecar| {
        sidecar.input_removed = true;
    })
    .unwrap();
    let new = entry.video_path.with_file_name("new.tmp");
    fs::write(&new, b"shorter").unwrap();
    let part = Part::new(&marked.video_path).unwrap();
    let staged = part.path().to_owned();
    let cut =
        cut_video(&Catalogue::of(&scratch.paths()), &marked, (&new, Some(part)), |_| {}).unwrap();
    assert!(cut.sidecar.input_removed && !track.exists() && !staged.exists());
}

/// A new video without a track says so where the old one's may still lie on a copy, and stays
/// silent for a clip that never had one; a cut track is the clip's.
#[test]
fn a_new_video_without_a_track_takes_none_of_the_old_one() {
    let scratch = Scratch::new("input-trim");
    let entry = clip(&scratch);
    let new = entry.video_path.with_file_name("new.tmp");
    let replace = |entry: &ClipEntry, track: Option<&[u8]>| {
        fs::write(&new, b"shorter").unwrap();
        let part = track.map(|track| {
            let part = Part::new(&entry.video_path).unwrap();
            part.file().write_all(track).unwrap();
            part
        });
        cut_video(&Catalogue::of(&scratch.paths()), entry, (&new, part), |_| {}).unwrap()
    };
    let cut = replace(&entry, Some(b"a part"));
    assert!(!cut.sidecar.input_removed);
    assert_eq!(fs::read(input_path(&entry.video_path)).unwrap(), b"a part");

    fs::remove_file(input_path(&entry.video_path)).unwrap();
    let plain = replace(&cut, None);
    assert!(!plain.sidecar.input_removed, "nothing could bring one back");
    patch_copy(
        &Catalogue::of(&scratch.paths()),
        &entry.sidecar_path,
        entry.id,
        &CopyPatch::Record(copy_of(&plain, true)),
    )
    .unwrap();
    let copied = replace(&plain, None);
    assert!(copied.sidecar.input_removed, "the copy may have the old one");

    let other = update_sidecar(&Catalogue::of(&scratch.paths()), &copied, |sidecar| {
        sidecar.input_removed = false;
    })
    .unwrap();
    fs::write(input_path(&entry.video_path), b"track").unwrap();
    assert!(replace(&other, None).sidecar.input_removed, "it had one");
    assert!(!put_back(&entry, b"track").unwrap());
}

/// The parts of a recording, each made as a split does it.
struct Split<'a> {
    scratch: &'a Scratch,
    clip: &'a ClipEntry,
    source: Source,
}

impl<'a> Split<'a> {
    /// The split of `clip`, whose first part asked for the track already.
    fn of(scratch: &'a Scratch, clip: &'a ClipEntry) -> Self {
        let library = Catalogue::of(&scratch.paths());
        let mut source = Source::of(library, clip.id, &clip.video_path);
        assert!(source.track().unwrap().is_some());
        Self { scratch, clip, source }
    }

    /// The part `number`; whether it has a track. `meanwhile` happens while that is cut.
    fn part(&mut self, number: u128, meanwhile: impl FnOnce()) -> bool {
        let video = self.scratch.paths().clips_dir().join("cs2").join(format!("part {number}.mp4"));
        fs::write(&video, b"a part").unwrap();
        let part = self.source.track().unwrap().map(|_| Part::new(&video).unwrap());
        if let Some(part) = &part {
            part.file().write_all(b"keys").unwrap();
        }
        meanwhile();
        let mut own = sidecar(number, "cs2", ClipKind::Auto, 2_000);
        own.overlay = self.clip.sidecar.overlay.clone();
        let made = write_new_with(own, &video, (&mut self.source, part)).unwrap();
        let has_track = input_path(&video).exists();
        assert_eq!(made.sidecar.overlay.is_some(), has_track, "nothing is drawn of no track");
        assert_eq!(read_entry(&video).unwrap(), made);
        has_track
    }

    /// Whether another part may read the track.
    fn may_read(&mut self) -> bool {
        self.source.track().unwrap().is_some()
    }
}

/// Regression: a split read the track from the file it had open, and only looked whether some file
/// has its name, or later one of its length and times. A recording whose input the user removed gave
/// its keys to the parts all the same, and each later part was cut from them once more.
#[test]
fn a_part_has_no_input_the_user_removed_whatever_has_the_name_by_then() {
    // The track goes while a part is cut, and nothing reads it for the parts after it.
    let scratch = Scratch::new("input-part-removed");
    let entry = clip(&scratch);
    let mut split = Split::of(&scratch, &entry);
    assert!(split.part(2, || {}));
    assert!(split.may_read());
    assert!(
        !split.part(3, || drop(remove_input(&Catalogue::of(&scratch.paths()), &entry).unwrap()))
    );
    assert!(!split.may_read());
    assert!(!split.part(4, || {}));

    // The recording has another name, no input, and another clip with input its old name.
    let scratch = Scratch::new("input-part-renamed");
    let entry = clip(&scratch);
    let mut split = Split::of(&scratch, &entry);
    let renamed =
        crate::library::rename(&Catalogue::of(&scratch.paths()), &entry, "Knife").unwrap();
    remove_input(&Catalogue::of(&scratch.paths()), &renamed).unwrap();
    let other = sidecar(9, "cs2", ClipKind::Manual, 3_000);
    let other = write_clip(&scratch.paths(), "Ace", &other, b"another");
    assert_eq!(other, entry.video_path);
    fs::write(input_path(&other), b"track").unwrap();
    assert!(!split.may_read());
    assert!(!split.part(2, || {}));

    // The program that removed it died before it deleted the file.
    let scratch = Scratch::new("input-part-died");
    let entry = clip(&scratch);
    let mut split = Split::of(&scratch, &entry);
    update_sidecar(&Catalogue::of(&scratch.paths()), &entry, |sidecar| {
        sidecar.input_removed = true;
    })
    .unwrap();
    assert!(input_path(&entry.video_path).exists());
    assert!(!split.may_read());
    assert!(!split.part(2, || {}));

    // Another track has the name, of the same length and the same times: nobody knows whose the
    // open one is.
    let scratch = Scratch::new("input-part-other");
    let entry = clip(&scratch);
    let mut split = Split::of(&scratch, &entry);
    let (track, away) = (input_path(&entry.video_path), scratch.path().join("away"));
    let swaps = || {
        fs::rename(&track, &away).unwrap();
        let other = File::create(&track).unwrap();
        (&other).write_all(b"other").unwrap();
        let was = fs::metadata(&away).unwrap();
        let times = fs::FileTimes::new().set_modified(was.modified().unwrap());
        other.set_times(times.set_created(was.created().unwrap())).unwrap();
        let now = fs::metadata(&track).unwrap();
        let stamps = |own: &fs::Metadata| (own.len(), own.modified().ok(), own.created().ok());
        assert_eq!(stamps(&now), stamps(&was));
    };
    assert!(!split.part(2, swaps));
    assert!(!split.may_read());
}

/// Regression: the parts of a recording that got another name while it was split were left without
/// their input, for nobody looked where it is by then.
#[test]
fn the_parts_of_a_clip_that_is_renamed_meanwhile_keep_their_input() {
    let scratch = Scratch::new("input-part-follows");
    let entry = clip(&scratch);
    let mut split = Split::of(&scratch, &entry);
    assert!(split.part(2, || drop(
        crate::library::rename(&Catalogue::of(&scratch.paths()), &entry, "Knife").unwrap()
    )));
    let other = sidecar(9, "cs2", ClipKind::Manual, 3_000);
    write_clip(&scratch.paths(), "Ace", &other, b"another");
    assert!(split.part(3, || {}));
}

/// A clip that never had a track may have an overlay all the same: some of what add-ons draw needs
/// none. One that lost it before anybody opened it has none to draw of, but what is off stays off: a
/// clip with an overlay burnt into its picture would show its game's over that.
#[test]
fn a_part_keeps_the_overlay_of_a_clip_that_never_had_a_track() {
    for (is_removed, is_on) in [(false, true), (true, true), (false, false), (true, false)] {
        let scratch = Scratch::new("input-part-overlay");
        let entry = clip(&scratch);
        if is_removed {
            remove_input(&Catalogue::of(&scratch.paths()), &entry).unwrap();
        } else {
            fs::remove_file(input_path(&entry.video_path)).unwrap();
        }
        let library = Catalogue::of(&scratch.paths());
        let mut source = Source::of(library, entry.id, &entry.video_path);
        assert!(source.track().unwrap().is_none());
        let video = entry.video_path.with_file_name("part.mp4");
        fs::write(&video, b"a part").unwrap();
        let mut own = sidecar(2, "cs2", ClipKind::Auto, 2_000);
        own.overlay = Some(InputOverlay { on: is_on, ..InputOverlay::default() });
        let made = write_new_with(own, &video, (&mut source, None)).unwrap();
        let kept = made.sidecar.overlay.map(|own| own.on);
        assert_eq!(kept, (!is_removed || !is_on).then_some(is_on), "{is_removed} {is_on}");
    }
}

/// A part that got no sidecar is no clip, and leaves nothing of its track.
#[test]
fn a_part_without_a_sidecar_leaves_nothing() {
    let scratch = Scratch::new("input-part-none");
    let entry = clip(&scratch);
    let mut split = Split::of(&scratch, &entry);
    let video = entry.video_path.with_file_name("part.mp4");
    fs::write(&video, b"a part").unwrap();
    fs::create_dir(video.with_extension("json")).unwrap();
    let part = Part::new(&video).unwrap();
    let own = sidecar(2, "cs2", ClipKind::Auto, 2_000);
    write_new_with(own, &video, (&mut split.source, Some(part))).unwrap_err();
    let names = fs::read_dir(video.parent().unwrap()).unwrap().map(|own| own.unwrap().file_name());
    let mut names: Vec<_> = names.map(|own| own.into_string().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["Ace.bspinput", "Ace.json", "Ace.mp4", "part.json", "part.mp4"]);
}

/// Regression: a program that died while it cut a track left the keys in a hidden file of the clips
/// folder that nobody ever looked at again, also after the user removed them from the clip.
#[test]
fn what_a_program_that_died_left_of_a_cut_goes_at_the_next_look() {
    let scratch = Scratch::new("input-part-left");
    let entry = clip(&scratch);
    let video = entry.video_path.with_file_name("part.mp4");
    let living = Part::new(&video).unwrap();
    // As it lies there when nobody has it open any more.
    let dead = Part::new(&video).unwrap();
    let left = dead.path().to_owned();
    drop(dead);
    fs::write(&left, b"keys").unwrap();

    assert_eq!(scan(&Catalogue::of(&scratch.paths())).entries, [entry]);
    assert!(!left.exists());
    assert!(living.path().exists(), "somebody writes it");
    living.file().write_all(b"keys").unwrap();
}

/// Regression: a look deleted every hidden file of the clips folder whose name only looked like the
/// one of a part.
#[test]
fn a_look_leaves_the_files_nobody_here_made() {
    let scratch = Scratch::new("input-part-foreign");
    let entry = clip(&scratch);
    let names = [
        ".mine.cut",
        ".demo.bspinput.backup.cut",
        ".demo.bspinput..cut",
        ".demo.bspinput.1.cut",
        ".demo.bspinput.1-.cut",
        ".demo.bspinput.01-1.cut",
        ".demo.bspinput.1-1.CUT",
        "..bspinput.1-1.cut",
        ".bspinput.1-1.cut",
        "demo.bspinput.1-1.cut",
        ".demo.jpg.1-1.cut",
    ];
    let files = names.map(|name| entry.video_path.with_file_name(name));
    for own in &files {
        fs::write(own, b"the user's").unwrap();
    }
    let made = staged_path(&entry.video_path).unwrap();
    assert!(part_of(made.file_name().unwrap().to_str().unwrap()).is_some());

    scan(&Catalogue::of(&scratch.paths()));
    let gone: Vec<_> = files.iter().filter(|own| !own.exists()).collect();
    assert_eq!(gone, Vec::<&PathBuf>::new());
}

/// Another program looks between the sidecar of a part and its input track: the part is left to the
/// one that publishes it. Regression (review of 30 December): in that moment anybody could change the
/// new clip. A track that was removed then came back a moment later.
#[test]
fn nobody_touches_a_part_that_is_being_published() {
    let scratch = Scratch::new("input-part-seen");
    let entry = clip(&scratch);
    let mut split = Split::of(&scratch, &entry);
    let looks = Rc::new(RefCell::new(0));
    let (own, paths) = (Rc::clone(&looks), scratch.paths());
    seams::set(move |moment| {
        if moment == Moment::Published {
            assert_eq!(scan(&Catalogue::of(&paths)).entries.len(), 2, "the part is a clip already");
            let is_free =
                || ClipLock::take_within(ClipId::from_u128(2), Some(Duration::ZERO)).is_ok();
            assert!(!std::thread::spawn(is_free).join().unwrap(), "nobody changes it yet");
            *own.borrow_mut() += 1;
        }
    });
    assert!(split.part(2, || {}));
    seams::clear();
    assert_eq!(*looks.borrow(), 1);
}

/// Regression (Astra, 30 December): something failed after the new clip stood there with its sidecar. Who
/// made it heard that there is none, and took its video away.
#[test]
fn a_clip_that_stands_there_was_made_whatever_fails_after_that() {
    let scratch = Scratch::new("input-part-stands");
    let entry = clip(&scratch);
    let library = Catalogue::of(&scratch.paths());
    let mut source = Source::of(Arc::clone(&library), entry.id, &entry.video_path);
    let video = entry.video_path.with_file_name("part.mp4");
    fs::write(&video, b"a part").unwrap();
    source.track().unwrap();
    let part = Part::new(&video).unwrap();
    part.file().write_all(b"its track").unwrap();
    let (track, reader) = (input_path(&video), Rc::new(RefCell::new(None)));
    let (place, own) = (track.clone(), Rc::clone(&reader));
    seams::set(move |moment| {
        if moment == Moment::Published {
            // Its track finds no place, and nobody can take the sidecar back.
            fs::write(&place, b"another").unwrap();
            let sidecar = place.with_extension("json");
            let held = fs::OpenOptions::new().read(true).share_mode(1).open(sidecar);
            *own.borrow_mut() = Some(held.unwrap());
        }
    });
    let new = sidecar(2, "cs2", ClipKind::Auto, 2_000);
    let made = write_new_with(new, &video, (&mut source, Some(part))).unwrap();
    seams::clear();
    reader.borrow_mut().take();
    assert_eq!(read_entry(&made.video_path).unwrap().id, made.id);
    library.look();
    assert_eq!(fs::read(track).unwrap(), b"another");
    let aside = video.with_file_name("Input track of part.bspinput");
    assert_eq!(fs::read(aside).unwrap(), b"its track", "it is there for the user");
}

/// Regression: a part waited two seconds for another writer of the recording. A rename on a slow
/// drive took longer, and the split stopped, or a copy came without its input.
#[test]
fn whoever_makes_something_of_a_clip_waits_until_nobody_writes_to_it() {
    let scratch = Scratch::new("input-part-waits");
    let entry = clip(&scratch);
    let mut source = Source::of(Catalogue::of(&scratch.paths()), entry.id, &entry.video_path);
    let video = entry.video_path.with_file_name("part.mp4");
    fs::write(&video, b"a part").unwrap();
    let waits = Rc::new(RefCell::new(Vec::new()));
    let own = Rc::clone(&waits);
    lock::seam::hears(move |wait| own.borrow_mut().push(wait));
    source.video().unwrap();
    assert!(source.track().unwrap().is_some());
    let part = Some(Part::new(&video).unwrap());
    write_new_with(sidecar(2, "cs2", ClipKind::Auto, 2_000), &video, (&mut source, part)).unwrap();
    assert_eq!(*waits.borrow(), [None; 4]);
}

/// Regression: a clip that has another name since Explorer gave it one is looked for in all folders,
/// and nobody else could write to it for that long.
#[test]
fn nobody_waits_for_a_clip_that_is_looked_for() {
    let scratch = Scratch::new("input-part-looked-for");
    let entry = clip(&scratch);
    let library = Catalogue::of(&scratch.paths());
    library.look();
    let mut source = Source::of(Arc::clone(&library), entry.id, &entry.video_path);
    let in_explorer = |from: &Path, to: &str| {
        let to = from.with_file_name(to);
        for own in ["mp4", "json", EXTENSION] {
            fs::rename(from.with_extension(own), to.with_extension(own)).unwrap();
        }
        to
    };
    let free = Rc::new(RefCell::new(Vec::new()));
    let (own, id) = (Rc::clone(&free), entry.id);
    seams::set(move |moment| {
        if moment == Moment::RootListed {
            let other = move || ClipLock::take_within(id, Some(Duration::ZERO)).is_ok();
            own.borrow_mut().push(std::thread::spawn(other).join().unwrap());
        }
    });

    let second = in_explorer(&entry.video_path, "second.mp4");
    assert_eq!(library.find(entry.id, &entry.video_path).unwrap().entry.video_path, second);
    let third = in_explorer(&second, "third.mp4");
    assert_eq!(source.video().unwrap().1, third);
    let fourth = in_explorer(&third, "fourth.mp4");
    assert!(source.track().unwrap().is_some());
    in_explorer(&fourth, "fifth.mp4");
    let video = entry.video_path.with_file_name("part.mp4");
    fs::write(&video, b"a part").unwrap();
    let part = Some(Part::new(&video).unwrap());
    write_new_with(sidecar(2, "cs2", ClipKind::Auto, 2_000), &video, (&mut source, part)).unwrap();
    seams::clear();
    assert!(input_path(&video).exists());
    let free = free.borrow();
    assert!(free.len() >= 4 && free.iter().all(|own| *own), "{free:?}");
}
