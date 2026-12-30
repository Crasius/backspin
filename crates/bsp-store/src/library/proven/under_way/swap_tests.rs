//! What a program left that died while another video took the place of a clip's own, and what the next
//! look makes of it.

use std::cell::RefCell;
use std::fs::{self, File};
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::PathBuf;
use std::rc::Rc;

use bsp_model::clip::ClipKind;
use bsp_model::time::TimeSpan;

use super::super::{UnderWay, is_note};
use super::*;
use crate::library::catalogue::Catalogue;
use crate::library::catalogue::seams::{self, Moment};
use crate::library::ops::file_name;
use crate::library::{ClipEntry, cut_video, read_entry, rename, scan, update_sidecar};
use crate::scratch::{Scratch, sidecar, write_clip};
use crate::{atomic, platform};

const CUT: TimeSpan = TimeSpan::from_secs(4);

/// The clip 1 as "a", with an input track.
fn clip(scratch: &Scratch) -> ClipEntry {
    let video =
        write_clip(&scratch.paths(), "a", &sidecar(1, "cs2", ClipKind::Auto, 0), b"whole video");
    fs::write(input_path(&video), b"whole track").unwrap();
    read_entry(&video).unwrap()
}

/// Every file in the folder of `entry` with what is in it, but for the sidecars.
fn folder(entry: &ClipEntry) -> Vec<(String, String)> {
    let own = fs::read_dir(entry.video_path.parent().unwrap()).unwrap();
    let paths = own.map(|own| own.unwrap().path());
    let mut files: Vec<_> = paths
        .filter(|path| path.extension().is_none_or(|own| own != "json"))
        .map(|path| (file_name(&path), fs::read_to_string(&path).unwrap()))
        .collect();
    files.sort();
    files
}

/// The folder of the clip whose video is called `name` when it is whole: `which` it is, and no more.
fn whole(name: &str, which: &str) -> Vec<(String, String)> {
    ["bspinput", "mp4"]
        .into_iter()
        .zip(["track", "video"])
        .map(|(kind, what)| (format!("{name}.{kind}"), format!("{which} {what}")))
        .collect()
}

fn look(scratch: &Scratch) -> Vec<ClipEntry> {
    scan(&Catalogue::of(&scratch.paths())).entries
}

/// A swap of the video alone that changes no field of the sidecar, up to where the program died: the
/// new video has its place, or the old one has gone as well.
fn dies_in_a_silent_swap(entry: &ClipEntry, old_is_gone: bool) {
    let _lock = lock::ClipLock::take(entry.id).unwrap();
    let video = entry.video_path.as_path();
    let [aside, new] = [(); 2].map(|()| atomic::temp_path(video).unwrap());
    fs::write(&new, b"cut video").unwrap();
    let [was, becomes] = [video, &new].map(|own| FileIdentity::at(own).unwrap());
    let own = Swapped::new(Some((&aside, was)), Some((&new, becomes))).unwrap();
    let _never_over = UnderWay::replace(entry.id, video, (own, None), Change::new()).unwrap();
    platform::replace_file(video, &new, &aside).unwrap();
    if old_is_gone {
        fs::remove_file(&aside).unwrap();
    }
}

/// A sidecar that both videos have says nothing. The old video is the one that was the user's, so it
/// comes back as long as it is there.
#[test]
fn a_swap_whose_sidecar_says_nothing_keeps_the_old_video_while_it_is_there() {
    for (old_is_gone, video) in [(false, "whole video"), (true, "cut video")] {
        let scratch = Scratch::new("swap-silent");
        let entry = clip(&scratch);
        dies_in_a_silent_swap(&entry, old_is_gone);
        assert_eq!(look(&scratch).len(), 1, "{video}");
        assert_eq!(fs::read_to_string(&entry.video_path).unwrap(), video);
        assert_eq!(folder(&entry).len(), 2, "{video}: no leftover: {:?}", folder(&entry));
    }
}

/// Somebody took the clip's files elsewhere while its old video waited under a hidden name: that is all
/// there is of it, and nobody knows whose it is.
#[test]
fn an_old_video_whose_clip_is_gone_stays() {
    let scratch = Scratch::new("swap-gone");
    let entry = clip(&scratch);
    dies_in_a_silent_swap(&entry, false);
    let elsewhere = scratch.path().join("elsewhere.json");
    fs::rename(&entry.sidecar_path, &elsewhere).unwrap();
    look(&scratch);
    assert!(folder(&entry).iter().any(|(_, what)| what == "whole video"), "{:?}", folder(&entry));
    // It is back.
    fs::rename(&elsewhere, &entry.sidecar_path).unwrap();
    look(&scratch);
    assert_eq!(folder(&entry), whole("a", "whole"));
}

/// The old video is in use when it should go: the cut stands, and the old one goes with a later look.
#[test]
fn an_old_video_that_is_in_use_goes_when_it_is_free() {
    let scratch = Scratch::new("swap-in-use");
    let entry = clip(&scratch);
    let new = atomic::temp_path(&entry.video_path).unwrap();
    fs::write(&new, b"cut video").unwrap();
    let reader = Rc::new(RefCell::new(None));
    let (reads, clip) = (Rc::clone(&reader), entry.clone());
    seams::set(move |moment| {
        let hidden = folder(&clip).into_iter().find(|(name, what)| {
            name != "a.mp4" && what == "whole video" && moment == Moment::Moved
        });
        if let Some((name, _)) = hidden {
            let path = clip.video_path.with_file_name(name);
            *reads.borrow_mut() = File::options().read(true).share_mode(1).open(path).ok();
        }
    });
    let library = Catalogue::of(&scratch.paths());
    cut_video(&library, &entry, (&new, None), |own| own.duration = CUT).unwrap();
    seams::clear();
    let cut = vec![("a.mp4".to_owned(), "cut video".to_owned())];
    for is_in_use in [true, false] {
        if !is_in_use {
            assert!(reader.borrow_mut().take().is_some());
        }
        assert_eq!(look(&scratch).len(), 1);
        assert_eq!(folder(&entry) == cut, !is_in_use, "{:?}", folder(&entry));
    }
}

/// Where the file system gives no numbers, a file is told by its looks, and Windows gives the new video
/// the time of creation of the old one.
#[test]
fn a_video_in_the_place_of_another_is_known_by_its_looks() {
    let scratch = Scratch::new("swap-looks");
    let looks = |path: &Path| {
        let own = platform::file_facts(&platform::open_to_ask(path).unwrap()).unwrap();
        let platform::FileFacts { volume, len, created, written, .. } = own;
        FileIdentity::Looks { volume, len, created, written }
    };
    let [old, new, aside] = ["a.mp4", "new", "aside"].map(|name| scratch.path().join(name));
    fs::write(&old, b"whole video").unwrap();
    fs::write(&new, b"cut video").unwrap();
    let (was, becomes) = (looks(&old), looks(&new));
    platform::replace_file(&old, &new, &aside).unwrap();
    assert!(looks(&old).is_replacing(becomes) && !looks(&old).is_replacing(was));
    assert!(looks(&aside).is_replacing(was));
}

/// OS-bound (rule `testing`, OS-bound tests): the program that dies is a real one that is killed at each
/// step of a cut, and the time is that of its starts.
mod os_bound {
    use std::io::Write as _;

    use bsp_testkit::killed::{at_work, killed_at_work, part, work_dir};

    use super::*;
    use crate::library::input::Part;
    use crate::library::lock::tests::{SCOPE_ENV, scope};
    use crate::scratch::paths_in;

    /// The step of the cut at which the program dies.
    const STEP: &str = "BSP_STORE_SWAP_STEP";
    /// The first one with the new video in its place, and the first one with the new sidecar.
    const SWAPPED: usize = 1;
    const WRITTEN: usize = 4;
    /// The old video and the old track are gone, and only the note is there.
    const LAST: usize = 6;

    #[test]
    #[ignore = "a part of the tests after it, which start it"]
    fn cuts_a_clip_until_it_is_killed() {
        let library = Catalogue::of(&paths_in(&work_dir()));
        let entry = scan(&library).entries.remove(0);
        let new = atomic::temp_path(&entry.video_path).unwrap();
        fs::write(&new, b"cut video").unwrap();
        let track = Part::new(&entry.video_path).unwrap();
        track.file().write_all(b"cut track").unwrap();
        let mut left: usize = std::env::var(STEP).unwrap().parse().unwrap();
        seams::set(move |moment| {
            if moment == Moment::Moved {
                if left == 0 {
                    at_work();
                }
                left -= 1;
            }
        });
        cut_video(&library, &entry, (&new, Some(track)), |own| own.duration = CUT).unwrap();
    }

    /// A clip whose cut died at `step`.
    fn dies_in_a_cut(scratch: &Scratch, step: usize) -> ClipEntry {
        let entry = clip(scratch);
        let test =
            "library::proven::under_way::swap::tests::os_bound::cuts_a_clip_until_it_is_killed";
        let mut part = part(test, scratch.path());
        part.env(STEP, step.to_string()).env(SCOPE_ENV, scope());
        killed_at_work(&mut part, || {
            // It is at work, so nobody ends it.
            let before = folder(&entry);
            look(scratch);
            assert_eq!(folder(&entry), before, "{step}");
        });
        assert_eq!(folder(&entry).iter().filter(|(name, _)| is_note(name)).count(), 1, "{step}");
        entry
    }

    /// Regression (lane H, 30 December): a program that died while it cut a clip left the whole video
    /// under a hidden name for good, and the cut one with the sidecar of the whole one. What somebody
    /// else changed of the clip since says nothing of the video.
    #[test]
    fn a_cut_that_died_is_ended_wherever_it_stood() {
        for step in 0..=LAST {
            let scratch = Scratch::new("swap-killed");
            let entry = dies_in_a_cut(&scratch, step);
            let now = read_entry(&entry.video_path).unwrap();
            update_sidecar(&Catalogue::of(&scratch.paths()), &now, |own| own.favourite = true)
                .unwrap();
            let clips = look(&scratch);
            let is_cut = step >= WRITTEN;
            assert_eq!(folder(&entry), whole("a", if is_cut { "cut" } else { "whole" }), "{step}");
            let [now] = clips.as_slice() else { unreachable!("{step}: {clips:?}") };
            let duration = if is_cut { CUT } else { entry.sidecar.duration };
            assert_eq!((now.sidecar.duration, now.sidecar.favourite), (duration, true), "{step}");
        }
    }

    /// Windows takes the old video aside first and gives the new one its place then: in between the clip
    /// has none.
    #[test]
    fn a_clip_without_any_video_in_its_place_gets_the_old_one_back() {
        let scratch = Scratch::new("swap-between");
        let entry = dies_in_a_cut(&scratch, SWAPPED);
        fs::remove_file(&entry.video_path).unwrap();
        assert_eq!(look(&scratch).len(), 1);
        assert_eq!(folder(&entry), whole("a", "whole"));
    }

    /// The clip is the new one already, and its video is gone: the old one is the last there is.
    #[test]
    fn the_old_video_stays_while_the_new_one_is_not_in_its_place() {
        let scratch = Scratch::new("swap-last");
        let entry = dies_in_a_cut(&scratch, WRITTEN);
        let elsewhere = scratch.path().join("elsewhere.mp4");
        fs::rename(&entry.video_path, &elsewhere).unwrap();
        look(&scratch);
        let files = folder(&entry);
        assert!(files.iter().any(|(_, what)| what == "whole video"), "{files:?}");
        fs::rename(&elsewhere, &entry.video_path).unwrap();
        look(&scratch);
        assert_eq!(folder(&entry), whole("a", "cut"));
    }

    /// A clip is used before anybody looked at its folder: what was left of it is ended first, or the
    /// clip stays as it is.
    #[test]
    fn work_on_the_clip_ends_what_was_left_of_it_first() {
        let scratch = Scratch::new("swap-work");
        let entry = dies_in_a_cut(&scratch, SWAPPED);
        let library = Catalogue::of(&scratch.paths());
        let open: PathBuf = {
            let hidden = folder(&entry).into_iter().find(|(_, what)| what == "whole video");
            entry.video_path.with_file_name(hidden.unwrap().0)
        };
        let held = File::options().read(true).share_mode(1).open(&open).unwrap();
        let before = folder(&entry);
        rename(&library, &entry, "b").unwrap_err();
        look(&scratch);
        assert_eq!(folder(&entry), before, "nobody can end it now");
        drop(held);
        let renamed = rename(&library, &entry, "b").unwrap();
        assert_eq!(folder(&renamed), whole("b", "whole"));
        assert_eq!(renamed.sidecar.duration, entry.sidecar.duration);
    }
}
