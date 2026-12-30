//! What a program left that died while another video took the place of a clip's own, and what the next
//! look makes of it.

use std::fs::{self, File};
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::PathBuf;

use bsp_model::clip::ClipKind;
use bsp_model::clip::overlay::films::FilmId;
use bsp_model::time::TimeSpan;

use super::super::{UnderWay, is_note};
use super::*;
use crate::atomic;
use crate::library::catalogue::Catalogue;
use crate::library::catalogue::seams::{self, Moment};
use crate::library::ops::file_name;
use crate::library::{ClipEntry, cut_video, read_entry, rename, scan, update_sidecar};
use crate::scratch::{Scratch, copy_of, films, sidecar, write_clip};

/// How long the clip is, and what is cut of it.
const WHOLE: TimeSpan = TimeSpan::from_secs(30);
const CUT: TimeSpan = TimeSpan::from_secs(4);

/// The clip 1 as "a", with an input track, a copy elsewhere and a film, whose file no swap touches.
fn clip(scratch: &Scratch) -> ClipEntry {
    let overlay = Some(films(&[FilmId::from_u32(0xa)]));
    let own = Sidecar { overlay, ..sidecar(1, "cs2", ClipKind::Auto, 0) };
    let video = write_clip(&scratch.paths(), "a", &own, b"whole video");
    fs::write(input_path(&video), b"whole track").unwrap();
    let entry = read_entry(&video).unwrap();
    let copy = copy_of(&entry, true);
    let library = Catalogue::of(&scratch.paths());
    update_sidecar(&library, &entry, |own| own.copies.push(copy)).unwrap()
}

/// Every file in the folder of `entry` with what is in it, but for the sidecars and the notes.
fn folder(entry: &ClipEntry) -> Vec<(String, String)> {
    let own = fs::read_dir(entry.video_path.parent().unwrap()).unwrap();
    let paths = own.map(|own| own.unwrap().path());
    let mut files: Vec<_> = paths
        .filter(|path| path.extension().is_none_or(|own| !own.eq_ignore_ascii_case("json")))
        .map(|path| (file_name(&path), fs::read_to_string(&path).unwrap()))
        .filter(|(name, _)| !is_note(name))
        .collect();
    files.sort();
    files
}

/// The files of the clips called so, each whole with its video and its track: `which` one it is.
fn whole(clips: &[(&str, &str)]) -> Vec<(String, String)> {
    let files = clips.iter().flat_map(|(name, which)| {
        [("bspinput", "track"), ("mp4", "video")]
            .map(|(kind, what)| (format!("{name}.{kind}"), format!("{which} {what}")))
    });
    let mut files: Vec<_> = files.collect();
    files.sort();
    files
}

/// The clip that stayed beside `entry` is what it was before the change, or what it was to become, and
/// says so.
fn stayed(clips: &[ClipEntry], entry: &ClipEntry, side: Interrupted) {
    let own: Vec<_> = clips.iter().filter(|own| own.id != entry.id).collect();
    let [own] = own.as_slice() else { unreachable!("one more clip: {clips:?}") };
    let duration = if side == Interrupted::After { CUT } else { entry.sidecar.duration };
    let sidecar = &own.sidecar;
    assert_eq!((sidecar.interrupted, sidecar.duration), (Some(side), duration));
    assert_eq!((sidecar.source_clip, sidecar.copies.len()), (Some(entry.id), 0));
    assert!(sidecar.brought_back, "no limit takes it before the user did anything with it");
    assert!(sidecar.films().is_empty(), "their files lie beside the other one");
}

fn look(scratch: &Scratch) -> Vec<ClipEntry> {
    scan(&Catalogue::of(&scratch.paths())).entries
}

/// A swap of the video alone that changes no field of the sidecar, up to where the program died: the
/// new video has its place, or the old one has gone as well. Both have the same time.
fn dies_in_a_silent_swap(entry: &ClipEntry, (words, old_is_gone): (&[u8], bool)) {
    let _lock = lock::ClipLock::take(entry.id).unwrap();
    let video = entry.video_path.as_path();
    let [aside, new] = [(); 2].map(|()| atomic::temp_path(video).unwrap());
    fs::write(&new, words).unwrap();
    let time = fs::metadata(video).unwrap().modified().unwrap();
    File::options().write(true).open(&new).unwrap().set_modified(time).unwrap();
    let version = |lies: &Path, waits: &Path| {
        let noted = Noted::at(lies).unwrap().unwrap();
        Version::new(entry.sidecar.clone(), (waits, noted), None).unwrap()
    };
    let versions = [version(video, &aside), version(&new, &new)];
    let _never_over = UnderWay::replace(entry.id, video, versions).unwrap();
    fs::rename(video, &aside).unwrap();
    fs::rename(&new, video).unwrap();
    if old_is_gone {
        fs::remove_file(&aside).unwrap();
    }
}

fn notes_of(entry: &ClipEntry) -> Vec<PathBuf> {
    let files = fs::read_dir(entry.video_path.parent().unwrap()).unwrap();
    files.map(|own| own.unwrap().path()).filter(|own| is_note(&file_name(own))).collect()
}

/// A sidecar that both videos have says nothing. The old video is the one that was the user's, so it
/// comes back as long as it is there. Regression (Astra, 30 December): the note was there once more, for
/// a program died before it went or a sync program brought it back. The next look took the old video,
/// which was as long as the new one, for that one and threw it away. It makes no second clip either. As
/// long as the old video is nowhere, the note waits for it.
#[test]
fn a_swap_whose_sidecar_says_nothing_gives_the_old_video_its_place() {
    for old_is_gone in [false, true] {
        let scratch = Scratch::new("swap-silent");
        let entry = clip(&scratch);
        dies_in_a_silent_swap(&entry, (b"other video", old_is_gone));
        let note = notes_of(&entry).remove(0);
        let words = fs::read(&note).unwrap();
        let mut files = vec![("a.bspinput".to_owned(), "whole track".to_owned())];
        if old_is_gone {
            files.push(("a.mp4".to_owned(), "other video".to_owned()));
        } else {
            files.insert(0, ("a (2).mp4".to_owned(), "other video".to_owned()));
            files.push(("a.mp4".to_owned(), "whole video".to_owned()));
        }
        for look_number in 0..2 {
            if look_number == 1 {
                fs::write(&note, &words).unwrap();
            }
            look(&scratch);
            assert_eq!(
                (folder(&entry), notes_of(&entry).len()),
                (files.clone(), usize::from(old_is_gone)),
                "{look_number}"
            );
        }
    }
}

/// The fields the swap changed tell the versions apart, and no other. One that has some of each is of
/// neither, so nobody moves a video by it.
#[test]
fn a_sidecar_is_of_the_version_whose_fields_it_has() {
    let was = Sidecar { title: Some("whole".to_owned()), ..sidecar(1, "cs2", ClipKind::Auto, 0) };
    let becomes = Sidecar { duration: CUT, title: None, ..was.clone() };
    let version = |own: &Sidecar| {
        let noted = Noted { len: 1, written: 1 };
        Version::new(own.clone(), (Path::new("hidden.tmp"), noted), None).unwrap()
    };
    let swap = |to| Swap::new(Path::new("a.mp4"), [version(&was), version(to)]).unwrap();
    let starred = |own: &Sidecar| Sidecar { favourite: true, ..own.clone() };
    let mixed = Sidecar { duration: CUT, ..was.clone() };
    let other =
        Sidecar { duration: TimeSpan::ZERO, title: Some("other".to_owned()), ..was.clone() };
    for (own, is_of) in [
        (starred(&was), [true, false]),
        (starred(&becomes), [false, true]),
        (mixed, [false, false]),
        (other, [false, false]),
    ] {
        assert_eq!(swap(&becomes).is_of(&own).unwrap(), is_of);
        assert_eq!(swap(&was).is_of(&own).unwrap(), [true, true], "it changed nothing");
    }
}

/// A sync program brings the note back, and the file that became a clip since. That makes no second clip,
/// and the one whose note it is is as free as ever. Regression (Astra, 30 December): the user had given
/// the clip it became another name, and it became one more with the same id. So it did when another program
/// had written the ending of its sidecar in capitals.
#[test]
fn what_became_a_clip_becomes_no_second_one() {
    for (name, ending) in [("a (2)", "json"), ("z", "json"), ("z", "JSON")] {
        let scratch = Scratch::new("swap-again");
        let library = Catalogue::of(&scratch.paths());
        let entry = clip(&scratch);
        dies_in_a_silent_swap(&entry, (b"other video", false));
        let note = notes_of(&entry).remove(0);
        let words = fs::read(&note).unwrap();
        let beside = look(&scratch).into_iter().find(|own| own.id != entry.id).unwrap();
        let beside = rename(&library, &beside, name).unwrap().sidecar_path;
        fs::rename(&beside, beside.with_extension(ending)).unwrap();
        let mut files = folder(&entry);
        let own: serde_json::Value = serde_json::from_slice(&words).unwrap();
        let hidden = note.with_file_name(own["replace"]["new"]["video"][0].as_str().unwrap());
        fs::write(&note, &words).unwrap();
        fs::write(&hidden, b"other video").unwrap();
        assert_eq!(look(&scratch).len(), 2);
        files.insert(0, (file_name(&hidden), "other video".to_owned()));
        assert_eq!((folder(&entry), notes_of(&entry)), (files, vec![]), "{name}");
        rename(&library, &entry, "b").unwrap();
    }
}

/// Regression (Astra, 30 December): the clip that the other video becomes could not have a name like the
/// one it was of, because that of its sidecar would be longer than Windows takes. The video lay hidden and
/// nothing could be done with the clip, for good.
#[test]
fn a_video_whose_name_would_be_too_long_becomes_a_clip_called_by_its_id() {
    let scratch = Scratch::new("swap-long");
    let stem = "a".repeat(242 - std::process::id().to_string().len());
    let own = sidecar(1, "cs2", ClipKind::Auto, 0);
    let video = write_clip(&scratch.paths(), &stem, &own, b"whole video");
    let entry = read_entry(&video).unwrap();
    dies_in_a_silent_swap(&entry, (b"cut video", false));
    let clips = look(&scratch);
    let beside = clips.iter().find(|own| own.id != entry.id).unwrap();
    assert_eq!(file_name(&beside.video_path), format!("{}.mp4", beside.id));
    assert_eq!(fs::read(&beside.video_path).unwrap(), b"cut video");
    assert_eq!((fs::read(&video).unwrap(), notes_of(&entry)), (b"whole video".into(), vec![]));
}

/// Somebody deleted the clip while its old video waited under a hidden name: that video is all there is of
/// it. Or a Backspin of before renamed the clip, and it gets its old video under the new name.
#[test]
fn an_old_video_whose_clip_is_gone_becomes_a_clip() {
    for is_renamed in [false, true] {
        let scratch = Scratch::new("swap-gone");
        let entry = clip(&scratch);
        dies_in_a_silent_swap(&entry, (b"cut video", false));
        for kind in ["mp4", "json", "bspinput"] {
            let from = entry.video_path.with_extension(kind);
            if is_renamed {
                fs::rename(&from, from.with_file_name(format!("b.{kind}"))).unwrap();
            } else {
                fs::remove_file(from).unwrap();
            }
        }
        let clips = look(&scratch);
        let videos: &[_] = if is_renamed {
            &[("b (2).mp4", "cut video"), ("b.bspinput", "whole track"), ("b.mp4", "whole video")]
        } else {
            &[("a.mp4", "whole video")]
        };
        let videos = videos.iter().map(|(name, what)| ((*name).to_owned(), (*what).to_owned()));
        assert_eq!(folder(&entry), videos.collect::<Vec<_>>());
        let side = if is_renamed { Interrupted::After } else { Interrupted::Before };
        let own = clips.iter().find(|own| own.id != entry.id).unwrap();
        assert_eq!((own.sidecar.interrupted, own.sidecar.brought_back), (Some(side), true));
    }
}

/// A track whose video is nowhere waits for it, and stops nobody: other work on the clip gives the note a
/// name the user sees, and the library tells of it.
#[test]
fn a_track_without_its_video_stays_and_stops_nobody() {
    let scratch = Scratch::new("swap-track");
    let entry = clip(&scratch);
    let video = entry.video_path.as_path();
    let [old, new] = [(); 2].map(|()| atomic::temp_path(video).unwrap());
    let track = atomic::temp_path(&input_path(video)).unwrap();
    let noted = Noted::at(video).unwrap().unwrap();
    let version =
        |waits: &Path, track| Version::new(entry.sidecar.clone(), (waits, noted), track).unwrap();
    let versions = [version(&old, Some((track.as_path(), noted))), version(&new, None)];
    drop(UnderWay::replace(entry.id, video, versions).unwrap());
    fs::rename(input_path(video), &track).unwrap();
    fs::write(input_path(video), b"another's").unwrap();
    let library = Catalogue::of(&scratch.paths());
    assert_eq!((scan(&library).notes, notes_of(&entry).len()), (vec![], 1));
    let renamed = rename(&library, &entry, "b").unwrap();
    assert_eq!(fs::read(&track).unwrap(), b"whole track");
    let told = scan(&library);
    assert_eq!((told.entries.len(), told.notes.len()), (1, 1), "{told:?}");
    fs::remove_file(&told.notes[0].path).unwrap();
    assert_eq!(scan(&library).notes, []);
    assert!(renamed.video_path.exists());
}

/// OS-bound (rule `testing`, OS-bound tests): the program that dies is a real one that is killed at each
/// step of a cut, and the time is that of its starts.
mod os_bound {
    use std::io::Write as _;
    use std::panic::{self, AssertUnwindSafe};

    use bsp_testkit::killed::{at_work, killed_at_work, part, work_dir};

    use super::*;
    use crate::library::input::Part;
    use crate::scratch::paths_in;

    /// The step of the cut at which the program dies.
    const STEP: &str = "BSP_STORE_SWAP_STEP";
    /// The first one with the new video in its place, and the one with the new sidecar, the last.
    const SWAPPED: usize = 2;
    const WRITTEN: usize = 5;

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
        part.env(STEP, step.to_string());
        killed_at_work(&mut part, || {
            // It is at work, so nobody ends it.
            let before = folder(&entry);
            look(scratch);
            assert_eq!(folder(&entry), before, "{step}");
        });
        assert_eq!(notes_of(&entry).len(), 1, "{step}");
        entry
    }

    /// Regression (lane H, 30 December): a program that died while it cut a clip left the whole video
    /// under a hidden name for good, and the cut one with the sidecar of the whole one. What somebody
    /// else changed of the clip since says nothing of the video.
    #[test]
    fn a_cut_that_died_is_ended_wherever_it_stood() {
        for step in 0..=WRITTEN {
            let scratch = Scratch::new("swap-killed");
            let entry = dies_in_a_cut(&scratch, step);
            update_sidecar(&Catalogue::of(&scratch.paths()), &entry, |own| own.favourite = true)
                .unwrap();
            let clips = look(&scratch);
            let is_cut = step == WRITTEN;
            let names = if is_cut { CUT_STAYS } else { BOTH };
            assert_eq!((folder(&entry), notes_of(&entry)), (whole(&names), vec![]), "{step}");
            let own = &clips.iter().find(|own| own.id == entry.id).unwrap().sidecar;
            let duration = if is_cut { CUT } else { entry.sidecar.duration };
            assert_eq!((own.duration, own.favourite), (duration, true), "{step}");
            assert!(!own.brought_back, "{step}: it is what it was, and so are its limits");
            stayed(&clips, &entry, SIDES[usize::from(is_cut)]);
        }
    }

    /// The clip as it was, and the cut beside it.
    const BOTH: [(&str, &str); 2] = [("a", "whole"), ("a (2)", "cut")];
    /// The clip as it is cut, and what it was beside it.
    const CUT_STAYS: [(&str, &str); 2] = [("a", "cut"), ("a (2)", "whole")];

    /// Regression (Astra, 30 December): the hidden old video of a cut that died came with a sync program
    /// after the pair and the note. The look before that took the cut for all there is, the note went, and
    /// nobody saw the old video any more. Until it is there no storage limit takes the clip, whose sidecar
    /// is not that of its video.
    #[test]
    fn an_old_video_that_comes_late_is_waited_for() {
        for (step, names) in [(SWAPPED, BOTH), (WRITTEN, CUT_STAYS)] {
            let scratch = Scratch::new("swap-late");
            let entry = dies_in_a_cut(&scratch, step);
            let (late, out) = (hidden(&entry.video_path), scratch.path().join("out"));
            fs::rename(&late, &out).unwrap();
            let library = Catalogue::of(&scratch.paths());
            for _ in 0..2 {
                let told = scan(&library);
                assert_eq!((told.notes, notes_of(&entry).len()), (vec![], 1), "{step}");
                let is_kept = told.entries[0].sidecar.brought_back;
                assert_eq!(is_kept, step == SWAPPED, "{step}");
            }
            fs::rename(&out, &late).unwrap();
            stayed(&look(&scratch), &entry, SIDES[usize::from(step == WRITTEN)]);
            assert_eq!((folder(&entry), notes_of(&entry)), (whole(&names), vec![]), "{step}");
        }
    }

    /// What stays beside the clip when its cut was not through, and when it was.
    const SIDES: [Interrupted; 2] = [Interrupted::After, Interrupted::Before];

    /// The old video while it waits for the clip at `video`.
    fn hidden(video: &Path) -> PathBuf {
        let files = fs::read_dir(video.parent().unwrap()).unwrap();
        let mut files = files.map(|own| own.unwrap().path());
        files.find(|own| fs::read(own).is_ok_and(|is| is == b"whole video")).unwrap()
    }

    /// Regression (Astra, 30 December): a Backspin of before renamed the clip, whose cut had died, or somebody
    /// deleted it, and another clip got its name. That one got the track of the cut.
    #[test]
    fn a_clip_that_has_the_name_since_gets_no_track_of_another_one() {
        for is_renamed in [true, false] {
            let scratch = Scratch::new("swap-name-taken");
            let entry = dies_in_a_cut(&scratch, SWAPPED);
            for kind in ["mp4", "json", "bspinput"] {
                let from = entry.video_path.with_extension(kind);
                if is_renamed {
                    fs::rename(&from, from.with_file_name(format!("c.{kind}"))).unwrap();
                } else {
                    fs::remove_file(&from).unwrap();
                }
            }
            let own = sidecar(9, "cs2", ClipKind::Auto, 0);
            write_clip(&scratch.paths(), "a", &own, b"another's");
            look(&scratch);
            let mut files = if is_renamed {
                whole(&[("c", "whole"), ("c (2)", "cut")])
            } else {
                vec![("a (2).mp4".to_owned(), "whole video".to_owned())]
            };
            files.push(("a.mp4".to_owned(), "another's".to_owned()));
            files.sort();
            let mut now = folder(&entry);
            // The track of the cut waits for its video.
            now.retain(|(name, _)| !name.starts_with('.'));
            assert_eq!(now, files);
            assert_eq!(notes_of(&entry).len(), usize::from(!is_renamed));
        }
    }

    /// Regression (Astra, 30 December): the program that ended the swap died too, between the files of the
    /// clip that stayed. The next look found no old video any more: it lay beside without a sidecar, for
    /// nobody to see. Wherever that one dies, the one after it makes the same two clips, and no third. The
    /// same where both tracks look alike: the one in the clip's place was taken for the other one's.
    #[test]
    fn a_look_that_dies_while_it_ends_a_swap_is_gone_on_with() {
        for (step, names, is_alike) in
            [(SWAPPED + 2, BOTH, false), (WRITTEN, CUT_STAYS, false), (WRITTEN, CUT_STAYS, true)]
        {
            let dead = Scratch::new("swap-dies-twice");
            let entry = dies_in_a_cut(&dead, step);
            let from = entry.video_path.parent().unwrap();
            let mut files = whole(&names);
            if is_alike {
                looks_like_the_cut_one(&entry);
                files[0].1 = "old track".to_owned();
            }
            let mut deaths = 0;
            loop {
                let scratch = Scratch::new("swap-again");
                let paths = scratch.paths();
                let to = paths.game_dir(&entry.sidecar.game).unwrap();
                for file in fs::read_dir(from).unwrap() {
                    let file = file.unwrap();
                    fs::copy(file.path(), to.join(file.file_name())).unwrap();
                }
                let mut left = deaths;
                seams::set(move |moment| {
                    if moment == Moment::Moved {
                        left = usize::checked_sub(left, 1).expect("it dies here");
                    }
                });
                let look_once = || look(&scratch).len();
                let ended = panic::catch_unwind(AssertUnwindSafe(look_once));
                seams::clear();
                let clips = look(&scratch);
                let own = read_entry(&to.join("a.mp4")).unwrap();
                assert_eq!(
                    (folder(&own), notes_of(&own)),
                    (files.clone(), vec![]),
                    "{step} {deaths}"
                );
                assert_eq!(clips.len(), 2, "{step} {deaths}");
                if ended.is_ok() {
                    break;
                }
                deaths += 1;
            }
            assert!(deaths >= 3, "{step}: {deaths}");
        }
    }

    /// The old track of the clip, which waits, is another one, as long as the cut one and with its time, and
    /// so it was noted.
    fn looks_like_the_cut_one(entry: &ClipEntry) {
        let note = notes_of(entry).remove(0);
        let mut words: serde_json::Value =
            serde_json::from_slice(&fs::read(&note).unwrap()).unwrap();
        let cut = words["replace"]["new"]["track"][1].clone();
        let old = &mut words["replace"]["old"]["track"];
        let track = note.with_file_name(old[0].as_str().unwrap());
        old[1] = cut;
        fs::write(&note, serde_json::to_vec(&words).unwrap()).unwrap();
        fs::write(&track, b"old track").unwrap();
        let time = fs::metadata(input_path(&entry.video_path)).unwrap().modified().unwrap();
        File::options().write(true).open(&track).unwrap().set_modified(time).unwrap();
    }

    /// What somebody does to the clip's folder, by the path of its video.
    type Does<'d> = &'d dyn Fn(&Path);

    /// Regression (Astra, 30 December): between the death of the program and the next look somebody wrote
    /// into the file in the clip's place, or into the old one that waited: a sync program that keeps the
    /// file and its number, or a backup. Or they took one away, or wrote the sidecar as they had read it
    /// before the cut. The look took each file for the one that was noted, and threw away the only whole
    /// video there was. A clip whose video is not the one its sidecar is of is kept from the limits too: it
    /// may be the only one that plays.
    #[test]
    fn nothing_that_somebody_did_since_costs_anybody_a_video() {
        let rewrites = |path: &Path, words: &[u8]| {
            let mut file = File::options().write(true).truncate(true).open(path).unwrap();
            file.write_all(words).unwrap();
        };
        let (video, track): (Does<'_>, Does<'_>) =
            (&|video| rewrites(video, b"brought back"), &|video| {
                rewrites(&input_path(video), b"brought back");
            });
        let (no_video, no_track): (Does<'_>, Does<'_>) =
            (&|video| fs::remove_file(video).unwrap(), &|video| {
                fs::remove_file(input_path(video)).unwrap();
            });
        let old: Does<'_> = &|video| rewrites(&hidden(video), b"who");
        let sidecar: Does<'_> = &|video| {
            let mut own = read_entry(video).unwrap().sidecar;
            own.duration = WHOLE;
            fs::write(video.with_extension("json"), serde_json::to_vec(&own).unwrap()).unwrap();
        };
        let (whole, cut) = (("whole track", "whole video"), ("cut track", "cut video"));
        let came = "brought back";
        let cases = [
            (SWAPPED, "video", video, (cut.0, came), whole, true),
            (SWAPPED, "old", old, cut, (whole.0, "who"), true),
            (WRITTEN, "video", video, (cut.0, came), whole, true),
            (WRITTEN, "old", old, cut, (whole.0, "who"), false),
            (WRITTEN, "no video", no_video, (cut.0, ""), whole, false),
            (WRITTEN, "track", track, (came, cut.1), whole, false),
            (WRITTEN, "no track", no_track, ("", cut.1), whole, false),
            (WRITTEN, "sidecar", sidecar, whole, cut, false),
        ];
        for (step, what, does, clip, beside, is_kept) in cases {
            let scratch = Scratch::new("swap-rewritten");
            let entry = dies_in_a_cut(&scratch, step);
            assert_eq!(entry.sidecar.duration, WHOLE);
            does(&entry.video_path);
            let clips = look(&scratch);
            let files = [
                ("a (2).bspinput", beside.0),
                ("a (2).mp4", beside.1),
                ("a.bspinput", clip.0),
                ("a.mp4", clip.1),
            ];
            let files = files.map(|(name, own)| (name.to_owned(), own.to_owned()));
            let files: Vec<_> = files.into_iter().filter(|(_, own)| !own.is_empty()).collect();
            assert_eq!(folder(&entry), files, "{step} {what}");
            // The cut one may still come.
            assert_eq!(notes_of(&entry).len(), usize::from(what == "no video"), "{step} {what}");
            let side = if beside == cut { Interrupted::After } else { Interrupted::Before };
            stayed(&clips, &entry, side);
            assert_eq!(clips.len(), 1 + usize::from(!clip.1.is_empty()), "{step} {what}");
            let own = clips.iter().find(|own| own.id == entry.id);
            assert_eq!(own.is_some_and(|own| own.sidecar.brought_back), is_kept, "{step} {what}");
        }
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
        assert_eq!(folder(&renamed), whole(&[("a (2)", "cut"), ("b", "whole")]));
        assert_eq!(renamed.sidecar.duration, entry.sidecar.duration);
    }
}
