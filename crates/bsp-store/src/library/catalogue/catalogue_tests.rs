//! The catalogue against the disk, alone and beside a second process. A test that needs one starts
//! this same binary with only [`child`] in it and tells it what to be ([`Part`]). The two speak in
//! lines over the child's pipes, so each waits for a word of the other and never for time.

use std::fs;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::PathBuf;
use std::process::{ChildStdin, ChildStdout, Command, Stdio};

use bsp_model::clip::{ClipKind, Sidecar};
use bsp_model::game::GameId;

use super::seams::Moment;
use super::*;
use crate::library::{
    Chosen, Trigger, delete_clips, input, lock, patch_brought_back, picture, rename, scan,
    update_sidecar, write_new,
};
use crate::scratch::{Scratch, copy_of, sidecar, write_clip};

const PART_ENV: &str = "BSP_STORE_CATALOGUE_PART";
const ROOT_ENV: &str = "BSP_STORE_CATALOGUE_ROOT";
/// What the child begins each of its own lines with; its harness writes others.
const SAYS: &str = "child says: ";

/// What a child is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    /// Tags clip 1 when told to.
    Tags,
    /// Renames clip 1 when told to and saves clip 2 under the name it had.
    TakesTheName,
    /// Tags clip 1 and dies after the sidecar, before the row.
    DiesBeforeTheRow,
    /// Tags clip 1 and dies after the row, before the bell.
    DiesBeforeTheBell,
    /// Renames clip 1 and dies after the first file.
    DiesInARename,
    /// Makes a part of clip 1 with its input and dies after the sidecar.
    DiesInAPublish,
    /// Has the catalogue open until it is told to go.
    Holds,
    /// Sleeps until it is rung and then has read the tag of another one.
    Sleeps,
}

impl Part {
    const ALL: [Self; 8] = [
        Self::Tags,
        Self::TakesTheName,
        Self::DiesBeforeTheRow,
        Self::DiesBeforeTheBell,
        Self::DiesInARename,
        Self::DiesInAPublish,
        Self::Holds,
        Self::Sleeps,
    ];
}

/// Regression: a clip that was asked for while it got another name lay whole under neither, and
/// counted as gone. Whoever asks waits for the end of the rename and finds it.
#[test]
fn a_clip_in_the_middle_of_a_rename_is_not_gone() {
    let scratch = Scratch::new("catalogue-find");
    let paths = scratch.paths();
    let video = write_clip(&paths, "a", &sidecar(1, "cs2", ClipKind::Manual, 0), b"video");
    let id = ClipId::from_u128(1);
    let becomes = video.with_file_name("ace.mp4");
    let held = lock::ClipLock::take(id).unwrap();
    fs::rename(&video, &becomes).unwrap();

    let (says, said) = std::sync::mpsc::channel();
    let (asks, own, at) = (says.clone(), paths.clone(), video.clone());
    let asked = std::thread::spawn(move || {
        lock::seam::hears(move |_wait| asks.send(None).unwrap());
        let found = Catalogue::of(&own).find(id, &at).map(|own| own.entry.video_path);
        says.send(Some(found)).unwrap();
    });
    assert_eq!(said.recv().unwrap(), None, "it waits for the lock");
    fs::rename(video.with_extension("json"), becomes.with_extension("json")).unwrap();
    drop(held);
    asked.join().unwrap();
    assert_eq!(said.iter().flatten().next(), Some(Some(becomes.clone())));

    // Only on a copy it is one too, and only the catalogue says that one is gone.
    let library = Catalogue::of(&paths);
    let clip = library.find(id, &video).unwrap().entry;
    let copied = |own: &mut Sidecar| own.copies.push(copy_of(&clip, true));
    update_sidecar(&library, &clip, copied).unwrap();
    fs::remove_file(&becomes).unwrap();
    assert!(library.find(id, &becomes).is_some_and(|own| !own.is_here));
    fs::remove_file(becomes.with_extension("json")).unwrap();
    assert_eq!(library.find(id, &becomes), None);
}

/// The paths of a library whose scratch folder is `root`.
fn paths_in(root: &Path) -> AppPaths {
    crate::scratch::paths_in(root)
}

fn say(word: &str) {
    let mut out = io::stdout().lock();
    writeln!(out, "\n{SAYS}{word}").unwrap();
    out.flush().unwrap();
}

fn hear() {
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line).unwrap();
}

/// The half of a test that runs in a second process (module doc).
#[test]
fn child() {
    let Ok(part) = std::env::var(PART_ENV) else { return };
    let part = Part::ALL.into_iter().find(|own| format!("{own:?}") == part).unwrap();
    let paths = paths_in(&PathBuf::from(std::env::var_os(ROOT_ENV).unwrap()));
    let library = Catalogue::of(&paths);
    let clip = library.clip(ClipId::from_u128(1)).unwrap().entry;
    let tag = || update_sidecar(&library, &clip, |own| own.tags.push("child".to_owned())).unwrap();
    let dies_at = |moment| {
        seams::set(move |at| {
            if at == moment {
                say("done");
                std::process::exit(0);
            }
        });
    };
    if part == Part::Sleeps {
        let bell = library.bell(Reader::Host).unwrap();
        let mut mark = library.read(None).mark;
        say("ready");
        let mut tags = Vec::new();
        while tags.is_empty() {
            bell.wait().unwrap();
            let news = library.read(mark);
            mark = news.mark;
            tags.extend(news.clips.into_iter().flat_map(|own| own.entry.sidecar.tags));
        }
        return say("done");
    }
    say("ready");
    hear();
    match part {
        Part::Tags => drop(tag()),
        Part::TakesTheName => {
            rename(&library, &clip, "Another name").unwrap();
            fs::write(&clip.video_path, b"new").unwrap();
            write_new(&library, &sidecar(2, "cs2", ClipKind::Auto, 2_000), &clip.video_path)
                .unwrap();
        }
        Part::DiesBeforeTheRow => {
            dies_at(Moment::Read);
            tag();
        }
        Part::DiesBeforeTheBell => {
            dies_at(Moment::Written);
            tag();
        }
        Part::DiesInARename => {
            dies_at(Moment::Moved);
            rename(&library, &clip, "b").unwrap();
        }
        Part::DiesInAPublish => {
            let mut source = input::Source::of(Arc::clone(&library), clip.id, &clip.video_path);
            assert!(source.track().unwrap().is_some());
            let video = clip.video_path.with_file_name("part.mp4");
            fs::write(&video, b"a part").unwrap();
            let part = input::Part::new(&video).unwrap();
            part.file().write_all(b"keys").unwrap();
            let own =
                Sidecar { source_clip: Some(clip.id), ..sidecar(2, "cs2", ClipKind::Auto, 2_000) };
            dies_at(Moment::Published);
            input::write_new_with(&own, &video, (&mut source, Some(part))).unwrap();
        }
        Part::Holds | Part::Sleeps => {}
    }
    say("done");
    hear();
}

/// A second process at the test's library.
pub(super) struct Second {
    child: std::process::Child,
    tell: Option<ChildStdin>,
    hear: BufReader<ChildStdout>,
}

impl Second {
    /// Starts `part` and waits until it has the library.
    pub fn start(part: Part, scratch: &Scratch) -> Self {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "library::catalogue::tests::child", "--nocapture"])
            .env(PART_ENV, format!("{part:?}"))
            .env(ROOT_ENV, scratch.path())
            .env(lock::tests::SCOPE_ENV, lock::tests::scope())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let hear = BufReader::new(child.stdout.take().unwrap());
        let mut own = Self { tell: child.stdin.take(), child, hear };
        own.until("ready");
        own
    }

    pub fn until(&mut self, word: &str) {
        let mut line = String::new();
        while !line.contains(&format!("{SAYS}{word}")) {
            line.clear();
            assert!(self.hear.read_line(&mut line).unwrap() > 0, "it ended before \"{word}\"");
        }
    }

    /// Has it do its part and waits until it is done.
    pub fn does_it(&mut self) {
        writeln!(self.tell.as_mut().unwrap(), "go").unwrap();
        self.until("done");
    }

    /// Lets it end, or waits until it died.
    pub fn ends(mut self) {
        drop(self.tell.take());
        self.child.wait().unwrap();
    }
}

pub(super) fn clip_one(paths: &AppPaths) -> ClipEntry {
    let video = write_clip(paths, "a", &sidecar(1, "cs2", ClipKind::Auto, 1_000), b"video");
    crate::library::read_entry(&video).unwrap()
}

/// What the library knows without looking at the folders, by id.
pub(super) fn known(library: &Catalogue) -> Vec<(u128, Sidecar, PathBuf)> {
    let mut own: Vec<_> = library
        .read(None)
        .clips
        .into_iter()
        .map(|own| (own.entry.id.as_u128(), own.entry.sidecar, own.entry.video_path))
        .collect();
    own.sort_by_key(|own| own.0);
    own
}

/// The catalogue says of every clip what the files say.
pub(super) fn says_what_the_disk_says(library: &Catalogue) {
    let by_path = |mut own: Vec<Listed>| {
        own.sort_by(|a, b| a.entry.video_path.cmp(&b.entry.video_path));
        own
    };
    let files = by_path(library.read_the_files().clips);
    assert_eq!(by_path(library.read(None).clips), files);
}

/// Another program tags the clip after this one read its files for the row and before it writes the
/// row. This one's row then holds the tag too: it was read again.
#[test]
fn nobodys_step_hides_another_ones() {
    let scratch = Scratch::new("catalogue-late");
    let paths = scratch.paths();
    let entry = clip_one(&paths);
    let library = Catalogue::of(&paths);
    library.look();
    let mut second = Second::start(Part::Tags, &scratch);
    let (tells, does) = std::sync::mpsc::channel();
    let mut has_waited = false;
    // The change alone is under the clip's lock, so the other one is let in between by hand.
    seams::set(move |moment| {
        if moment == Moment::Read && !has_waited {
            has_waited = true;
            second.does_it();
            tells.send(()).unwrap();
        }
    });
    {
        let _lock = lock::ClipLock::take(entry.id).unwrap();
        lock::change_file(&entry.sidecar_path, entry.id, |own| own.favourite = true).unwrap();
    }
    library.step(&[&entry.video_path]);
    seams::clear();
    does.recv().unwrap();
    let own = known(&library).remove(0).1;
    assert_eq!((own.favourite, own.tags), (true, vec!["child".to_owned()]));
    says_what_the_disk_says(&library);
}

/// A delete by a user who saw the clip under its old name takes that clip where it is now, and not the
/// one that has the name since.
#[test]
fn a_late_delete_takes_the_clip_and_not_the_one_that_took_its_name() {
    let scratch = Scratch::new("catalogue-reused-name");
    let paths = scratch.paths();
    let entry = clip_one(&paths);
    let library = Catalogue::of(&paths);
    library.look();
    let mut second = Second::start(Part::TakesTheName, &scratch);
    let chose = [Chosen::now(entry.clone())];
    second.does_it();
    let outcome = delete_clips(&library, &chose, Trigger::Owner);
    assert_eq!((outcome.deleted, outcome.kept), (vec![entry.id], vec![]));
    assert_eq!(fs::read(&entry.video_path).unwrap(), b"new");
    let names: Vec<_> = known(&library)
        .into_iter()
        .map(|(id, _, video)| (id, video.file_stem().unwrap().to_string_lossy().into_owned()))
        .collect();
    assert_eq!(names, [(2, "a".to_owned())]);
    says_what_the_disk_says(&library);
    second.ends();
}

/// The program dies between the sidecar and its row: the change stands on the disk, and the next
/// look brings it into the catalogue.
#[test]
fn a_change_whose_step_never_came_is_found_by_the_next_look() {
    let scratch = Scratch::new("catalogue-no-row");
    let paths = scratch.paths();
    clip_one(&paths);
    let library = Catalogue::of(&paths);
    library.look();
    let mut second = Second::start(Part::DiesBeforeTheRow, &scratch);
    second.does_it();
    second.ends();
    assert!(known(&library).remove(0).1.tags.is_empty(), "nobody said it");
    library.look();
    assert_eq!(known(&library).remove(0).1.tags, ["child"]);
}

/// The program dies between the row and the bell. The reader's next bell is the one of any look,
/// and it then reads the step nobody rang for.
#[test]
fn a_step_nobody_rang_for_reaches_the_reader_with_the_next_look() {
    let scratch = Scratch::new("catalogue-no-bell");
    let paths = scratch.paths();
    clip_one(&paths);
    let library = Catalogue::of(&paths);
    library.look();
    let bell = library.bell(Reader::Host).unwrap();
    let mark = library.read(None).mark;
    let mut second = Second::start(Part::DiesBeforeTheBell, &scratch);
    second.does_it();
    second.ends();
    library.look();
    bell.wait().unwrap();
    let news = library.read(mark);
    assert!(!news.is_whole && news.gone.is_empty());
    assert_eq!(news.clips.len(), 1);
    assert_eq!(news.clips[0].entry.sidecar.tags, ["child"]);
}

/// The program dies after the video took its new name and before the sidecar did: the next look
/// gives it back the old one, and the clip is whole again.
#[test]
fn a_rename_that_died_is_taken_back_by_the_next_look() {
    let scratch = Scratch::new("catalogue-rename");
    let paths = scratch.paths();
    let entry = clip_one(&paths);
    let library = Catalogue::of(&paths);
    library.look();
    let mut second = Second::start(Part::DiesInARename, &scratch);
    second.does_it();
    second.ends();
    assert!(!entry.video_path.exists());
    library.look();
    assert_eq!(fs::read(&entry.video_path).unwrap(), b"video");
    let titled = Sidecar { title: Some("b".to_owned()), ..entry.sidecar };
    assert_eq!(known(&library), [(1, titled, entry.video_path)]);
    says_what_the_disk_says(&library);
}

/// Regression: a program that died between the two last files of a part left a clip whose only input
/// the next look deleted as a leftover. The look gives it to the clip.
#[test]
fn a_part_whose_program_died_before_its_input_has_it_after_the_next_look() {
    let scratch = Scratch::new("catalogue-publish");
    let paths = scratch.paths();
    let entry = clip_one(&paths);
    fs::write(input::input_path(&entry.video_path), b"track").unwrap();
    let library = Catalogue::of(&paths);
    library.look();
    let mut second = Second::start(Part::DiesInAPublish, &scratch);
    second.does_it();
    second.ends();
    let video = entry.video_path.with_file_name("part.mp4");
    let track = input::input_path(&video);
    assert!(video.with_extension("json").exists() && !track.exists());

    library.look();
    assert_eq!(fs::read(&track).unwrap(), b"keys");
    assert_eq!(known(&library).len(), 2);
    let cut = |own: &fs::DirEntry| own.path().extension().is_some_and(|own| own == "cut");
    let folder = fs::read_dir(video.parent().unwrap()).unwrap();
    assert_eq!(folder.map(Result::unwrap).filter(cut).count(), 0);
}

/// Every change of this process is one step, read from the caller's mark; what did not change is
/// not in it, and a clip that went is named.
#[test]
fn a_reader_gets_what_changed_since_its_mark_and_nothing_else() {
    let scratch = Scratch::new("catalogue-steps");
    let paths = scratch.paths();
    let entry = clip_one(&paths);
    for id in 2..=4 {
        let own = sidecar(id, "the-finals", ClipKind::Manual, 1_000);
        write_clip(&paths, &format!("clip {id}"), &own, b"other");
    }
    let library = Catalogue::of(&paths);
    let first = library.read(None);
    assert!(first.is_whole, "a library nobody knew is looked at first");
    assert_eq!(first.clips.len(), 4);
    let still = library.read(first.mark);
    assert!(!still.is_whole && still.clips.is_empty() && still.gone.is_empty());

    let entry = update_sidecar(&library, &entry, |own| own.favourite = true).unwrap();
    let entry = rename(&library, &entry, "A new name").unwrap();
    let news = library.read(first.mark);
    assert_eq!(news.clips.len(), 1, "two steps of one clip are one change");
    assert_eq!(news.clips[0].entry, entry);
    let mark = news.mark;
    // Only its case changes: the file answers to both names, and the clip is there once.
    let entry = rename(&library, &entry, "a NEW name").unwrap();
    let news = library.read(mark);
    assert_eq!((news.clips.len(), &news.clips[0].entry), (1, &entry));
    delete_clips(&library, &[Chosen::now(entry.clone())], Trigger::Owner);
    assert_eq!(library.read(news.mark).gone, [entry.id]);
    says_what_the_disk_says(&library);
}

/// What another program does to the folders is found by a look, and it reads only that.
#[test]
fn a_look_reads_only_the_clips_whose_files_changed() {
    let scratch = Scratch::new("catalogue-look");
    let paths = scratch.paths();
    let entry = clip_one(&paths);
    let rest: Vec<PathBuf> = (2..=5)
        .map(|id| {
            let own = sidecar(id, "cs2", ClipKind::Manual, 1_000);
            write_clip(&paths, &format!("clip {id}"), &own, b"other")
        })
        .collect();
    let library = Catalogue::of(&paths);
    assert_eq!(look::at_folders(&library).unwrap().parsed, 5);
    let quiet = look::at_folders(&library).unwrap();
    assert_eq!((quiet.parsed, quiet.has_changed), (0, false));

    let mut by_hand = entry.sidecar.clone();
    by_hand.title = Some("By hand".to_owned());
    fs::write(&entry.sidecar_path, serde_json::to_vec_pretty(&by_hand).unwrap()).unwrap();
    fs::write(&rest[0], b"a longer video").unwrap();
    fs::remove_file(&rest[1]).unwrap();
    fs::remove_file(rest[2].with_extension("json")).unwrap();
    fs::rename(rest[3].with_extension("json"), rest[3].with_file_name("CLIP 5.json")).unwrap();
    let look = look::at_folders(&library).unwrap();
    assert_eq!(look.parsed, 4, "the sidecar, both videos and the name in another case");
    let clips: Vec<u128> = known(&library).into_iter().map(|own| own.0).collect();
    assert_eq!(clips, [1, 2, 5]);
    says_what_the_disk_says(&library);
    assert_eq!(look::at_folders(&library).unwrap().parsed, 0, "also the one it spells two ways");
}

/// A drive pulled out while its folders are listed takes no clip with it, and neither does one
/// that is out for a while: the clips are none of the library's until it is back, and then they
/// are, without a file read again.
#[test]
fn a_drive_that_is_out_takes_no_clip_with_it() {
    let scratch = Scratch::new("catalogue-out");
    let paths = scratch.paths();
    let entry = clip_one(&paths);
    let library = Catalogue::of(&paths);
    library.look();
    let mark = library.read(None).mark;

    let (folder, out) = (paths.clips_dir().to_owned(), scratch.path().join("out"));
    let (from, to) = (folder.clone(), out.clone());
    seams::set(move |moment| {
        if moment == Moment::RootListed && from.exists() {
            fs::rename(&from, &to).unwrap();
        }
    });
    library.look();
    seams::clear();
    library.step(&[&entry.video_path]);
    assert!(library.read(None).clips.is_empty(), "nothing to play is there");
    fs::rename(&out, &folder).unwrap();
    assert_eq!(look::at_folders(&library).unwrap().parsed, 0, "it knew them all the time");
    let back = library.read(mark);
    assert!(back.is_whole, "which clips are the library's changed for every reader");
    assert_eq!(back.clips.len(), 1);
    assert_eq!(back.clips[0].entry, entry);
}

/// Another volume under the same letter holds other clips, also where a name, a length and a time
/// are the same: nothing known of the one before counts for it.
#[test]
fn another_volume_under_the_same_letter_is_read_anew() {
    let scratch = Scratch::new("catalogue-volume");
    let paths = scratch.paths();
    let entry = clip_one(&paths);
    let library = Catalogue::of(&paths);
    seams::set_volume(|_| Some(1));
    library.look();
    let written = fs::metadata(&entry.sidecar_path).unwrap().modified().unwrap();
    let mut other = entry.sidecar.clone();
    other.id = ClipId::from_u128(7);
    fs::write(&entry.sidecar_path, serde_json::to_vec(&other).unwrap()).unwrap();
    let file = fs::File::options().write(true).open(&entry.sidecar_path).unwrap();
    file.set_modified(written).unwrap();
    drop(file);
    library.look();
    assert_eq!(known(&library).remove(0).0, 1, "the same name, length and time are the same file");
    seams::set_volume(|_| Some(2));
    library.look();
    assert_eq!(known(&library).remove(0).0, 7);
    seams::clear();
}

/// Regression (review of 30 December): the clips folder was one game's, and the user set it to the
/// folder above. The game's clips stayed the ones of the folder before, so the library listed none
/// of them any more, however often it looked.
#[test]
fn a_clips_folder_moved_up_and_down_again_keeps_its_clips() {
    let scratch = Scratch::new("catalogue-up");
    let up = scratch.paths();
    let entry = clip_one(&up);
    let game = entry.video_path.parent().unwrap().to_owned();
    let down = AppPaths::new(up.config_dir().to_owned(), up.local_dir().to_owned(), game);
    for (paths, place) in [(&down, "the game's"), (&up, "above"), (&up, "still"), (&down, "back")] {
        let clips = scan(&Catalogue::of(paths)).entries;
        assert_eq!(clips, std::slice::from_ref(&entry), "{place}");
    }
}

/// A first clip makes the clips folder: the look before found none, so the step looks again.
#[test]
fn the_first_clip_of_a_library_is_known_with_its_step() {
    let scratch = Scratch::new("catalogue-first");
    let paths = scratch.paths();
    let library = Catalogue::of(&paths);
    let empty = library.read(None);
    assert!(empty.is_whole && empty.clips.is_empty());
    let folder = paths.game_dir(&GameId::new("cs2")).unwrap();
    let video = folder.join("first.mp4");
    fs::write(&video, b"video").unwrap();
    let entry = write_new(&library, &sidecar(1, "cs2", ClipKind::Auto, 1_000), &video).unwrap();
    let news = library.read(empty.mark);
    assert_eq!(news.clips.iter().map(|own| &own.entry).collect::<Vec<_>>(), [&entry]);
    let taken = write_new(&library, &sidecar(2, "cs2", ClipKind::Auto, 1_000), &video).unwrap_err();
    assert_eq!(taken.kind(), io::ErrorKind::AlreadyExists, "and nobody takes its place");
}

/// A storage puts a clip's video back and then sets a mark that stands already: the clip is here
/// all the same. Before that it is only on its copy, and it is asked for no picture.
#[test]
fn a_video_that_came_back_is_here_though_nothing_else_changed() {
    let scratch = Scratch::new("catalogue-back");
    let paths = scratch.paths();
    let entry = clip_one(&paths);
    let library = Catalogue::of(&paths);
    let entry = update_sidecar(&library, &entry, |own| {
        own.copies.push(copy_of(&entry, true));
        own.brought_back = true;
    })
    .unwrap();
    let away = scratch.path().join("away.mp4");
    fs::rename(&entry.video_path, &away).unwrap();
    library.look();
    assert!(!library.clip(entry.id).unwrap().is_here);
    assert_eq!(library.without_picture(None, 9).clips, []);
    fs::rename(&away, &entry.video_path).unwrap();
    assert!(!patch_brought_back(&library, &entry.sidecar_path, entry.id, true).unwrap());
    assert!(library.clip(entry.id).unwrap().is_here);
    assert_eq!(library.without_picture(None, 9).clips.len(), 1);
}

/// A clip needs a picture until one of its video as it is now lies beside it. That it has one is no
/// news for whoever lists the clips, and a step that read the clip before it is told all the same.
#[test]
fn a_clip_needs_a_picture_until_it_has_the_right_one() {
    let scratch = Scratch::new("catalogue-picture");
    let paths = scratch.paths();
    let entry = clip_one(&paths);
    let library = Catalogue::of(&paths);
    let bell = library.bell(Reader::App).unwrap();
    library.look();
    assert!(bell.has_rung());
    let mark = library.read(None).mark;
    let needs = || !library.without_picture(None, 9).clips.is_empty();
    assert!(needs());
    let jpeg = picture::encode(2, 2, &[90; 16], picture::Stamp::of(&entry)).unwrap();
    // The picture lands between a step's read of the clip and its row.
    let beside = std::sync::Once::new();
    let (own, video) = (Arc::clone(&library), entry.video_path.clone());
    seams::set(move |at| {
        if at == Moment::Read {
            beside.call_once(|| {
                picture::write_picture(&own, entry.id, &video, &jpeg).map(drop).unwrap();
            });
        }
    });
    library.step(&[&entry.video_path]);
    seams::clear();
    assert!(!needs());
    let news = library.read(mark);
    assert_eq!((news.is_whole, news.clips.len(), news.gone.len()), (false, 0, 0));
    assert!(!bell.has_rung());
    fs::write(&entry.video_path, b"a cut video").unwrap();
    library.look();
    assert!(needs(), "it is of the video before");
}

/// The clips without a picture come newest first and in parts, with a catalogue and without one.
#[test]
fn the_clips_without_a_picture_come_in_parts() {
    let scratch = Scratch::new("catalogue-parts");
    let paths = scratch.paths();
    for id in 1..=5 {
        // Two of one moment.
        let created = 1_000 * i64::try_from(id.min(4)).unwrap();
        let own = sidecar(id, "cs2", ClipKind::Auto, created);
        write_clip(&paths, &format!("clip {id}"), &own, b"video");
    }
    let parts = |library: &Catalogue| {
        let (mut parts, mut last) = (Vec::new(), None);
        loop {
            let part = library.without_picture(last, 2);
            parts.push(part.clips.iter().map(|own| own.id.as_u128()).collect::<Vec<_>>());
            last = part.behind;
            if last.is_none() {
                return parts;
            }
        }
    };
    let library = Catalogue::of(&paths);
    library.look();
    assert_eq!(parts(&library), [vec![5, 4], vec![3, 2], vec![1]]);

    // Where no catalogue can be made.
    let (config, clips) = (paths.config_dir().into(), paths.clips_dir().into());
    let without = AppPaths::new(config, scratch.path().join("no"), clips);
    fs::create_dir_all(without.catalogue_file()).unwrap();
    assert_eq!(parts(&Catalogue::of(&without)), [[5, 4, 3, 2, 1]], "from the files at once");
}

/// Regression: Windows' SQLite read the ids of the whole library for the news of one clip: 69 ms at
/// 20,000 clips, 237 ms at 50,000.
#[test]
fn a_question_about_some_clips_finds_them_by_their_index() {
    let scratch = Scratch::new("catalogue-plan");
    let library = Catalogue::of(&scratch.paths());
    let plan = |question: &str| {
        let mut steps = Vec::new();
        let asked = format!("EXPLAIN QUERY PLAN {question}");
        let read = library.with(|own| {
            own.prepare(&asked)?.rows(&[], |row| {
                steps.push(row.text(3).to_owned());
                Ok::<(), Error>(())
            })
        });
        assert!(read.is_some(), "{question}");
        steps
    };
    let questions =
        [rows::CHANGED_IDS, rows::WITHOUT_PICTURE, &rows::of_clip_rows(), &rows::of_folder_rows()];
    for question in questions {
        let plan = plan(question);
        assert!(plan.iter().any(|step| step.starts_with("SEARCH files")), "{plan:?}");
        assert!(!plan.iter().any(|step| step.starts_with("SCAN")), "{plan:?}");
    }
}

/// Without a file for the catalogue a save succeeds all the same and the library is what the files
/// say, each time it is asked.
#[test]
fn without_a_catalogue_saves_stand_and_the_files_answer() {
    let scratch = Scratch::new("catalogue-none");
    let paths = scratch.paths();
    fs::create_dir_all(paths.catalogue_file()).unwrap();
    let entry = clip_one(&paths);
    let library = Catalogue::of(&paths);
    let entry = update_sidecar(&library, &entry, |own| own.favourite = true).unwrap();
    let reading = library.read(None);
    assert_eq!((reading.mark, reading.is_whole), (None, true));
    assert_eq!(reading.clips.iter().map(|own| &own.entry).collect::<Vec<_>>(), [&entry]);
    assert_eq!(scan(&Catalogue::of(&paths)).entries, [entry]);
}

/// A damaged file is made anew by whoever has it alone. While another program has it open it stays,
/// and this one answers from the files.
#[test]
fn a_damaged_catalogue_is_made_anew_once_nobody_has_it_open() {
    let scratch = Scratch::new("catalogue-damaged");
    let paths = scratch.paths();
    clip_one(&paths);
    let library = Catalogue::of(&paths);
    library.look();
    let known_mark = library.read(None).mark;
    let second = Second::start(Part::Holds, &scratch);
    library.with(|own| own.run("PRAGMA wal_checkpoint(TRUNCATE)")).unwrap();
    library.rest();
    let damage = || {
        let length = fs::metadata(paths.catalogue_file()).unwrap().len();
        let mut file = fs::File::options().write(true).open(paths.catalogue_file()).unwrap();
        file.write_all(&vec![b'x'; usize::try_from(length).unwrap()]).unwrap();
    };
    damage();
    let beside = library.read(known_mark);
    assert_eq!((beside.mark, beside.clips.len()), (None, 1), "from the files");
    assert!(paths.catalogue_file().exists(), "the other one has it open");
    second.ends();

    let anew = library.read(known_mark);
    assert!(anew.is_whole && anew.mark.is_some() && anew.mark != known_mark);
    assert_eq!(anew.clips.len(), 1);
}

/// Who is further behind than the clips that left are remembered reads the library anew.
#[test]
fn a_reader_too_far_behind_reads_anew() {
    let scratch = Scratch::new("catalogue-behind");
    let paths = scratch.paths();
    clip_one(&paths);
    let library = Catalogue::of(&paths);
    let mark = library.read(None).mark;
    library
        .with(|own| {
            own.run(
                "WITH RECURSIVE own(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM own LIMIT 20001)
                 INSERT INTO left_behind SELECT randomblob(16), 100 + n FROM own;
                 UPDATE library SET seq = 100 + 20001",
            )
        })
        .unwrap();
    assert!(!library.read(mark).is_whole, "all of them are remembered");
    library.look();
    let anew = library.read(mark);
    assert!(anew.is_whole);
    assert_eq!((anew.clips.len(), anew.gone.len()), (1, 0));
    assert!(!library.read(anew.mark).is_whole);
}

/// Regression (Astra, 30 December): two programs looked at a library that many clips had left. The first
/// one forgot the oldest, and the second had counted them before: it found no oldest one and failed.
#[test]
fn a_look_that_was_not_the_first_to_forget_the_oldest_comes_to_its_end() {
    let scratch = Scratch::new("catalogue-forgets");
    let paths = scratch.paths();
    clip_one(&paths);
    let library = Catalogue::of(&paths);
    library.look();
    let many = "WITH RECURSIVE own(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM own LIMIT 20001)
                INSERT INTO left_behind SELECT randomblob(16), 100 + n FROM own;
                UPDATE library SET seq = 100 + 20001";
    library.with(|own| own.run(many)).unwrap();
    let other = Catalogue::of(&paths);
    seams::set(move |moment| {
        if moment == Moment::Counted {
            let forgets =
                "DELETE FROM left_behind WHERE seq <= (SELECT max(seq) - 9999 FROM left_behind)";
            other.with(|own| own.run(forgets)).unwrap();
        }
    });
    let look = library.looked();
    seams::clear();
    assert!(look.is_some());
}
