//! A clip is where it goes with every file it has, or it stays where it was (`super::way`, The rule): its
//! video, its picture, its input track and its sidecar, at every kind of place, whatever goes there
//! meanwhile.

use std::fs;
use std::sync::Arc;
use std::sync::mpsc::channel;

use bsp_cloud::beside::{INPUT, PICTURE, SENT_AGAIN, SIDECAR, digest};
use bsp_cloud::target::fake::{Call, FakeTarget};
use bsp_cloud::target::share::ShareTarget;
use bsp_cloud::target::{Problem, Target, TargetError, names, read_whole};
use bsp_cloud::{CloudCopy, Objects};
use bsp_i18n::text;
use bsp_model::clip::Sidecar;
use bsp_model::clip::overlay::films::{FilmId, test_support::picture};
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::clip_move::order::{Goes, Order, Out, Stand};
use bsp_store::library::films::film_path;
use bsp_store::library::{ClipEntry, CopyPatch, patch_copy, update_sidecar};

use super::rig::{Bucket, addon, sidecar};
use super::town::{Files, Town, bytes, y};
use super::{Carrier, Shown};

const VIDEO: &str = "mp4";
const FILES: [&str; 4] = [VIDEO, SIDECAR, PICTURE, INPUT];
const PLACES: [&str; 4] = ["plain", "versions", "ids", "share"];

/// A clip that is only at X, with every file a clip has, and Y, which is a `place` of that kind.
fn clip_at_x(name: &str, place: &str) -> (Town, Arc<dyn Target>) {
    let (town, y) = empty_y(name, place);
    puts_all(&town);
    (town, y)
}

/// X gets what lies beside the clip's video.
fn puts_all(town: &Town) {
    town.puts_beside(0, PICTURE, b"picture");
    town.puts_beside(0, INPUT, b"keys");
    town.puts_beside(0, SIDECAR, sidecar(town.clips[0].0).as_bytes());
}

/// The same clip with its video alone.
fn empty_y(name: &str, place: &str) -> (Town, Arc<dyn Target>) {
    let set_up: fn(&FakeTarget) = match place {
        "versions" => FakeTarget::keep_versions,
        "ids" => FakeTarget::go_by_id,
        _ => |_own| {},
    };
    let town = Town::of(name, 1, set_up);
    let y: Arc<dyn Target> = if place == "share" {
        let root = town.dir.join("nas");
        fs::create_dir_all(&root).unwrap();
        let share = Arc::new(ShareTarget::new(&root.display().to_string(), None).unwrap());
        let (reach, journals) = (Arc::clone(&share), town.dir.join("journals/y"));
        let reach = Box::new(move || Arc::clone(&reach) as _);
        town.board.comes(Arc::new(Bucket::new("y", journals, reach)));
        share
    } else {
        town.comes("y", &town.y);
        Arc::clone(&town.y) as _
    };
    (town, y)
}

fn runs(town: &Town, order: Order) -> Shown {
    let (carrier, _hears) = town.carrier();
    carrier.start(order).unwrap();
    carrier.rest();
    carrier.shown().unwrap()
}

/// What Y has of the clip's file with this `extension`, as the clip's files say.
fn in_y(town: &Town, y: &dyn Target, extension: &str) -> Option<Vec<u8>> {
    let copy = town.copy(0, "y").filter(|own| own.verified)?;
    let own = if extension == VIDEO { copy.video() } else { copy.stored(extension)? };
    read_whole(y, &own.object, 1 << 20).unwrap()
}

/// Y has every file of the clip, with the clip's bytes and the title it has now.
fn is_whole(town: &Town, y: &dyn Target, name: &str) {
    assert_eq!(in_y(town, y, VIDEO), Some(bytes(0)), "{name}");
    assert_eq!(in_y(town, y, PICTURE).as_deref(), Some(&b"picture"[..]), "{name}");
    assert_eq!(in_y(town, y, INPUT).as_deref(), Some(&b"keys"[..]), "{name}");
    let told = in_y(town, y, SIDECAR).unwrap_or_else(|| panic!("{name}: no sidecar"));
    let told: Sidecar = serde_json::from_slice(&told).unwrap();
    assert_eq!(digest(&told), digest(&town.entry(0).sidecar), "{name}");
    let here = fs::read_to_string(town.clips[0].1.with_extension("json")).unwrap();
    let here: serde_json::Value = serde_json::from_str(&here).unwrap();
    // The file here may say an older version; what goes says that it follows every change.
    assert!(told.version >= SENT_AGAIN, "{name}: {}, here {}", told.version, here["version"]);
}

/// The clip moved whole and nothing of it is at X.
fn has_moved(town: &Town, y: &dyn Target, (shown, name): (&Shown, &str)) {
    assert_eq!((shown.done, &shown.stand), (1, &Stand::Ended), "{name}: {:?}", shown.failed);
    is_whole(town, y, name);
    assert_eq!((town.held(0), town.x.objects().len()), (vec!["y".into()], 0), "{name}");
}

/// Somebody deletes the clip's file with this `extension` at Y.
fn goes_at_y(clips: &Files, y: &dyn Target, extension: &str) {
    let copy = clips.copy(0, "y").unwrap();
    let own = if extension == VIDEO { copy.video() } else { copy.stored(extension).unwrap() };
    y.delete(&own).unwrap();
}

/// Has the move stand right before the delete at X, as a program that ended there leaves it.
fn ends_at_the_delete(town: &Town) -> Arc<Carrier> {
    let (carrier, _hears) = town.carrier();
    let carrier = Arc::new(carrier);
    let own = Arc::downgrade(&carrier);
    town.x.meanwhile(Call::Delete, move |x| {
        own.upgrade().unwrap().stop();
        x.fail_next(Call::Delete, 1, &TargetError::stopped(text!("storage.call.delete")));
    });
    carrier.start(town.order(y())).unwrap();
    carrier.rest();
    assert_eq!((carrier.shown().unwrap().stand, town.held(0).len()), (Stand::Stopped, 2));
    carrier
}

/// The clip's own files do not name the new copy, as when the program ended right before they did.
fn forgets_y(town: &Town) {
    let entry = town.entry(0);
    let was = entry.sidecar.copies.iter().find(|own| own.addon == addon("y")).unwrap();
    let forgets = CopyPatch::Remove { was: was.clone() };
    patch_copy(&town.library, &entry.sidecar_path, entry.id, &forgets).unwrap();
}

fn goes_on(carrier: &Carrier) -> Shown {
    carrier.go_on();
    carrier.rest();
    carrier.shown().unwrap()
}

/// `looks` at a clip at X for each kind of place that is Y and each file that gets lost there.
fn each(name: &str, looks: impl Fn((&Town, &Arc<dyn Target>), &'static str, &str) + Sync) {
    std::thread::scope(|scope| {
        for place in PLACES {
            let looks = &looks;
            scope.spawn(move || {
                for gone in FILES {
                    let (town, at_y) = clip_at_x(&format!("whole-{name}-{place}-{gone}"), place);
                    looks((&town, &at_y), gone, &format!("{gone} at {place}"));
                }
            });
        }
    });
}

/// Whichever file of the clip somebody deletes at Y right before X's copy goes, it goes there again first.
#[test]
fn a_file_that_y_lost_goes_again_before_the_copy_in_x_goes() {
    each("before", |(town, at_y), gone, name| {
        let x = town.end("x", &town.x);
        let ((pc, too), (tells, told)) = ((town.reads(), Arc::clone(at_y)), channel());
        x.before_delete(move || {
            goes_at_y(&pc, too.as_ref(), gone);
            tells.send(()).unwrap();
        });
        town.board.comes(Arc::new(x));
        let shown = runs(town, town.order(y()));
        told.try_recv().unwrap();
        has_moved(town, at_y.as_ref(), (&shown, name));
    });
}

/// A file that came along, and that somebody then deleted here and at Y, is nowhere but at X: the clip stays
/// there with it, and is not marked as one that left.
#[test]
fn a_file_that_is_left_at_x_alone_keeps_the_clip_unmarked() {
    for extension in [PICTURE, INPUT] {
        let (town, at_y) = clip_at_x(&format!("whole-alone-{extension}"), "plain");
        let (x, before) = (town.end("x", &town.x), town.x.objects());
        let (pc, here) = (town.reads(), town.clips[0].1.with_extension(extension));
        x.before_delete(move || {
            goes_at_y(&pc, at_y.as_ref(), extension);
            fs::remove_file(here).unwrap();
        });
        town.board.comes(Arc::new(x));
        let shown = runs(&town, town.order(y()));
        assert_eq!((shown.done, shown.failed.len()), (0, 1), "{extension}");
        assert_eq!(town.x.objects(), before, "{extension}");
        assert_eq!(town.entry(0).sidecar.moved_from, Vec::new(), "{extension}");
    }
}

/// Regression: Y's video was looked at once, and then what lacked beside it went there, for as long as that
/// took. X's copy was deleted because of a video that was gone by then. A share holds its file meanwhile.
#[test]
fn a_video_that_y_lost_while_another_file_went_goes_again() {
    for place in ["plain", "versions", "ids"] {
        let (town, at_y) = clip_at_x(&format!("whole-while-{place}"), place);
        let (x, pc) = (town.end("x", &town.x), town.reads());
        let (library, y_too) = (Arc::clone(&town.library), Arc::clone(&town.y));
        let (tells, told) = channel();
        x.before_delete(move || {
            let gives = |own: &mut Sidecar| own.title = Some("Ace".to_owned());
            update_sidecar(&library, &pc.entry(0), gives).unwrap();
            // The sidecar goes once more.
            y_too.meanwhile(Call::Send, move |y| {
                goes_at_y(&pc, y, VIDEO);
                tells.send(()).unwrap();
            });
        });
        town.board.comes(Arc::new(x));
        let shown = runs(&town, town.order(y()));
        told.try_recv().unwrap();
        has_moved(&town, at_y.as_ref(), (&shown, place));
    }
}

/// The same when it went after the program ended there.
#[test]
fn a_file_that_y_lost_while_the_program_was_down_goes_again() {
    each("after", |(town, at_y), gone, name| {
        let carrier = ends_at_the_delete(town);
        goes_at_y(&town.reads(), at_y.as_ref(), gone);
        has_moved(town, at_y.as_ref(), (&goes_on(&carrier), name));
    });
}

/// The same when the program ended before the clip's own files named the new copy: only the journal of the
/// upload says that the file is there, and that is no proof.
#[test]
fn a_file_that_only_the_journal_names_goes_again() {
    each("journal", |(town, at_y), gone, name| {
        let carrier = ends_at_the_delete(town);
        goes_at_y(&town.reads(), at_y.as_ref(), gone);
        forgets_y(town);
        has_moved(town, at_y.as_ref(), (&goes_on(&carrier), name));
    });
}

/// The same with nothing lost: what the journal names is looked at and not sent again.
#[test]
fn what_only_the_journal_names_is_not_sent_again() {
    for place in ["plain", "versions", "ids"] {
        let (town, at_y) = clip_at_x(&format!("whole-noted-{place}"), place);
        let carrier = ends_at_the_delete(&town);
        forgets_y(&town);
        let sent = town.y.sent_parts();
        has_moved(&town, at_y.as_ref(), (&goes_on(&carrier), place));
        assert_eq!(town.y.sent_parts(), sent, "{place}");
    }
}

/// The title the clip has when X's copy goes is the one Y has: also one it got while it went, here or, after
/// this program ended, on another PC.
#[test]
fn a_title_given_on_the_way_is_in_y_before_the_copy_in_x_goes() {
    for place in PLACES {
        let name = format!("here, {place}");
        let (town, at_y) = clip_at_x(&format!("whole-title-here-{place}"), place);
        let (x, pc) = (town.end("x", &town.x), town.reads());
        let library = Arc::clone(&town.library);
        x.before_delete(move || {
            let gives = |own: &mut Sidecar| own.title = Some("Ace".to_owned());
            update_sidecar(&library, &pc.entry(0), gives).unwrap();
        });
        town.board.comes(Arc::new(x));
        let shown = runs(&town, town.order(y()));
        has_moved(&town, at_y.as_ref(), (&shown, &name));
        assert_eq!(town.entry(0).sidecar.title.as_deref(), Some("Ace"), "{name}");
    }
    let (town, at_y) = clip_at_x("whole-title-there", "plain");
    let carrier = ends_at_the_delete(&town);
    let there =
        sidecar(town.clips[0].0).replace(r#""version":3,"#, r#""version":8,"title":"Ace","#);
    let object = town.copy(0, "x").unwrap().stored(SIDECAR).unwrap().object;
    town.x.put_object(&object, there.as_bytes());
    has_moved(&town, at_y.as_ref(), (&goes_on(&carrier), "there"));
    assert_eq!(town.entry(0).sidecar.title.as_deref(), Some("Ace"));
}

/// X's video lies under a name that was given once.
fn is_given_once(town: &Town) {
    let copy = town.copy(0, "x").unwrap();
    town.x.delete(&copy.video()).unwrap();
    let stored = town.x.put_object(&names::once(&copy.object).unwrap(), &bytes(0));
    let objects = Objects { version: stored.stat.version, ..Objects::default() };
    let (object, etag) = (stored.object, stored.stat.etag);
    town.records(0, "x", CloudCopy { object, etag, objects, ..copy });
}

/// A file that X records and does not give now keeps the clip there, moved or copied, and it says so. One
/// that another PC put in its place goes along as it is under a name that was given once, where nobody but
/// this clip has files; under any other name it may be another clip's, and the clip stays.
#[test]
fn a_file_that_does_not_come_along_keeps_the_clip() {
    let refused = TargetError::new(Problem::Rejected, "unreadable");
    for delete in [true, false] {
        for extension in [PICTURE, INPUT] {
            let name = format!("{extension}, {delete}");
            let (town, _y) = clip_at_x(&format!("whole-kept-{delete}-{extension}"), "plain");
            // The other one is here.
            let other = if extension == PICTURE { INPUT } else { PICTURE };
            fs::write(town.clips[0].1.with_extension(other), b"here").unwrap();
            town.x.fail_next(Call::Read, 1, &refused);
            let before = town.x.objects();
            let shown = runs(&town, Order { delete, ..town.order(y()) });
            assert_eq!((shown.done, shown.failed.len()), (0, 1), "{name}");
            assert_eq!((town.held(0), town.x.objects()), (vec!["x".into()], before), "{name}");
        }
        let newer = |is_once: bool| {
            let (town, at_y) = empty_y(&format!("whole-newer-{delete}-{is_once}"), "plain");
            if is_once {
                is_given_once(&town);
            }
            puts_all(&town);
            let own = town.copy(0, "x").unwrap().stored(PICTURE).unwrap();
            town.x.put_object(&own.object, b"a newer picture");
            let shown = runs(&town, Order { delete, ..town.order(y()) });
            (town, at_y, shown)
        };
        let (town, _y, shown) = newer(false);
        assert_eq!((shown.done, shown.failed.len()), (0, 1), "moved: {delete}");
        assert_eq!((town.held(0), town.x.objects().len()), (vec!["x".into()], 4));
        let (town, at_y, shown) = newer(true);
        assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{:?}", shown.failed);
        let picture = in_y(&town, at_y.as_ref(), PICTURE);
        assert_eq!(picture.as_deref(), Some(&b"a newer picture"[..]), "moved: {delete}");
        assert_eq!(town.x.objects().len(), if delete { 0 } else { 4 });
    }
}

/// A copy ends with the same look as a move: a video that was at Y before gets what is missing beside it, and
/// is not sent again.
#[test]
fn a_copy_is_done_once_every_file_is_there() {
    for place in PLACES {
        let (town, at_y) = clip_at_x(&format!("whole-copy-{place}"), place);
        let copies = || Order { delete: false, ..town.order(y()) };
        let shown = runs(&town, copies());
        assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{place}: {:?}", shown.failed);
        is_whole(&town, at_y.as_ref(), place);
        for gone in [SIDECAR, PICTURE, INPUT] {
            goes_at_y(&town.reads(), at_y.as_ref(), gone);
        }
        let (video, before) = (town.copy(0, "y").unwrap().video(), town.y.sent_parts().len());
        let shown = runs(&town, copies());
        assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{place}: {:?}", shown.failed);
        is_whole(&town, at_y.as_ref(), place);
        assert_eq!(
            town.copy(0, "y").unwrap().video(),
            video,
            "{place}: the video did not go again"
        );
        let sent = town.y.sent_parts().len() - before;
        assert_eq!(sent, if place == "share" { 0 } else { 3 }, "{place}");
        assert_eq!((town.held(0).len(), town.x.objects().len()), (2, 4), "{place}");
    }
}

/// The user lays the film `id` over the clip of `entry`; its file holds its id.
fn lays_over(library: &Catalogue, entry: &ClipEntry, id: FilmId) {
    fs::write(film_path(&entry.video_path, id), id.to_string()).unwrap();
    let film = picture(id, "Logo");
    let lays = |own: &mut Sidecar| own.overlay.get_or_insert_default().films.add(film);
    update_sidecar(library, entry, lays).unwrap();
}

/// Regression: a film whose file lay beside the clip before its sidecar named it was deleted with the clip that
/// left the library, and the folder did not have it. The user may lay one over the clip until it leaves.
#[test]
fn a_film_that_was_just_laid_over_the_clip_goes_along_into_the_folder() {
    let (town, _y) = clip_at_x("whole-film", "plain");
    let folder = town.dir.join("disk");
    fs::create_dir_all(&folder).unwrap();
    let [before, last] = [1, 2].map(|id| film_path(&town.clips[0].1, FilmId::from_u32(id)));
    fs::write(&before, b"before").unwrap();
    let too = last.clone();
    town.x.meanwhile(Call::Delete, move |_x| fs::write(too, b"last").unwrap());
    let shown = runs(&town, town.order(Goes::Out(Out::Folder(folder.clone()))));
    assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{:?}", shown.failed);
    for (here, bytes) in [(before, b"before".to_vec()), (last, b"last".to_vec())] {
        let there = folder.join("cs2").join(here.file_name().unwrap());
        assert_eq!((fs::read(there).unwrap(), here.exists()), (bytes, false), "{}", here.display());
    }
}

/// What the clip got while it went into a folder is there before X's copy goes, whether the clip stays in
/// the library or not. So are the films over it, which are only on this PC.
#[test]
fn a_folder_has_what_the_clip_got_on_the_way_before_the_copy_in_x_goes() {
    for is_here in [true, false] {
        let (town, _y) = clip_at_x(&format!("whole-folder-{is_here}"), "plain");
        if is_here {
            fs::write(&town.clips[0].1, bytes(0)).unwrap();
        }
        let folder = town.dir.join("disk");
        fs::create_dir_all(&folder).unwrap();
        let (x, pc) = (town.end("x", &town.x), town.reads());
        let library = Arc::clone(&town.library);
        lays_over(&library, &pc.entry(0), FilmId::from_u32(1));
        x.before_delete(move || {
            let gives = |own: &mut Sidecar| own.title = Some("Ace".to_owned());
            update_sidecar(&library, &pc.entry(0), gives).unwrap();
            lays_over(&library, &pc.entry(0), FilmId::from_u32(2));
        });
        town.board.comes(Arc::new(x));
        let there = folder.join("cs2/clip 0.json");
        let (tells, told) = channel();
        town.x.meanwhile(Call::Delete, move |_x| tells.send(fs::read(there).unwrap()).unwrap());
        let shown = runs(&town, town.order(Goes::Out(Out::Folder(folder.clone()))));
        assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{:?}", shown.failed);
        let told: Sidecar = serde_json::from_slice(&told.try_recv().unwrap()).unwrap();
        assert_eq!(told.title.as_deref(), Some("Ace"), "the video is here: {is_here}");
        for (extension, own) in [(PICTURE, &b"picture"[..]), (INPUT, b"keys"), (VIDEO, &bytes(0))] {
            let there = folder.join("cs2/clip 0").with_extension(extension);
            assert_eq!(fs::read(there).unwrap(), own, "{extension}, {is_here}");
        }
        for film in [1, 2].map(FilmId::from_u32) {
            let there = film_path(&folder.join("cs2/clip 0.mp4"), film);
            assert_eq!(fs::read(there).unwrap(), film.to_string().as_bytes(), "{is_here}");
            assert_eq!(
                film_path(&town.clips[0].1, film).exists(),
                is_here,
                "it goes with its clip"
            );
        }
        assert_eq!(town.x.objects().len(), 0);
    }
}
