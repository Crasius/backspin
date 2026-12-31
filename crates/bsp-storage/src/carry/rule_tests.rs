//! What a move lets go and on what that rests (`super::way`, The rule): two PCs with the same clips, clips of
//! two versions, copies that get lost on the way and what lies beside a video.

use std::collections::BTreeMap;
use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::channel;

use bsp_cloud::beside::{SENT_AGAIN, SIDECAR};
use bsp_cloud::target::fake::{Call, FakeTarget};
use bsp_cloud::target::share::ShareTarget;
use bsp_cloud::target::{Problem, Recorded, RemoteRef, Target as _, TargetError, names};
use bsp_cloud::{CloudCopy, Objects, TargetId};
use bsp_i18n::{Kept, kept, text};
use bsp_model::clip::overlay::InputOverlay;
use bsp_model::clip::{Label, Sidecar};
use bsp_model::collection::CollectionId;
use bsp_model::time::{TimeSpan, WallTime};
use bsp_store::library::clip_move::order::{Goes, Order, Out, Stand};
use bsp_store::library::{CopyPatch, patch_copy, read_listed, update_sidecar};

use super::rig::{Bucket, addon, sidecar};
use super::town::{Town, bytes, until, y};
use super::{Carrier, Shown};

/// Another version of the clip `at`: as long, so its bytes alone tell.
fn cut(at: u32) -> Vec<u8> {
    let mut own = bytes(at);
    own.reverse();
    own
}

/// Runs `order` to its end.
fn moved(town: &Town, order: Order) -> Shown {
    let (carrier, _hears) = town.carrier();
    carrier.start(order).unwrap();
    carrier.rest();
    carrier.shown().unwrap()
}

/// Has `carrier` stop right before the next copy in X goes.
fn stops_at_a_delete(town: &Town, carrier: &Arc<Carrier>) {
    let own = Arc::downgrade(carrier);
    town.x.meanwhile(Call::Delete, move |x| {
        own.upgrade().unwrap().stop();
        x.fail_next(Call::Delete, 1, &TargetError::stopped(text!("storage.call.delete")));
    });
}

/// Everything at `target`.
fn all(target: &FakeTarget) -> BTreeMap<String, Vec<u8>> {
    let objects = target.objects().into_iter();
    objects.map(|own| (own.clone(), target.object(&own).unwrap())).collect()
}

/// The file of the clip 0 with this `extension` that its copy at `target` records.
fn beside(town: &Town, (name, target): (&str, &FakeTarget), extension: &str) -> Option<Vec<u8>> {
    let own = town.copy(0, name)?.stored(extension)?;
    target.object(&own.object)
}

/// Whether the copy the clip `at` names on `name` is there with every byte of the clip.
fn is_whole(town: &Town, at: usize, (name, target): (&str, &FakeTarget)) -> bool {
    let own = town.copy(at, name).filter(|own| own.verified);
    let there = own.and_then(|own| target.object(&own.object));
    there == Some(bytes(u32::try_from(at).unwrap()))
}

type Kind = fn(&FakeTarget);
const KINDS: [(&str, Kind); 3] =
    [("plain", |_own| {}), ("versions", FakeTarget::keep_versions), ("ids", FakeTarget::go_by_id)];

/// The moments of a move in which another PC does something: before the call at X or at Y.
const MOMENTS: [(bool, Call); 7] = [
    (true, Call::Stat),
    (true, Call::Read),
    (true, Call::Delete),
    (false, Call::Stat),
    (false, Call::Begin),
    (false, Call::Send),
    (false, Call::Finish),
];

/// Another PC that knows the clip at both places moves it the other way, all of it in one moment of the
/// first one's move, whichever that is. Its new copy at X is whole. This PC has one of its own too when the
/// old one at X was still to be read, for it had been by then or stays there, and else says that the clip did
/// not move; it deletes nothing for that.
#[test]
fn two_pcs_that_move_a_clip_past_each_other_never_lose_it() {
    for (kind, set_up) in KINDS {
        for (at, (is_at_x, call)) in MOMENTS.into_iter().enumerate() {
            let name = format!("{kind}, {call:?} at {}", if is_at_x { "X" } else { "Y" });
            let town = Town::of(&format!("rule-past-{kind}-{at}"), 3, set_up);
            town.comes("y", &town.y);
            town.is_in_both(2, &bytes(2));
            let only = |mut order: Order| {
                order.list.retain(|(clip, _)| *clip == town.clips[2].0);
                order
            };
            let stays = !town.x.retires(&town.copy(2, "x").unwrap().object);
            let other = Arc::new(town.other_pc(&format!("rule-other-{kind}-{at}")));
            let mut back = only(other.order(Goes::Place(addon("x"))));
            back.from = addon("y");
            let theirs = Arc::clone(&other);
            let place = if is_at_x { &town.x } else { &town.y };
            let (tells, told) = channel();
            place.meanwhile(call, move |_place| tells.send(moved(&theirs, back)).unwrap());
            let shown = moved(&town, only(town.order(y())));
            let past = told.try_recv().unwrap();
            assert_eq!((past.done, past.stand), (1, Stand::Ended), "{name}: {:?}", past.failed);
            assert!(other.held(2) == ["x"] && is_whole(&other, 2, ("x", &town.x)), "{name}");
            let had_read_it =
                stays || matches!((is_at_x, call), (true, Call::Delete) | (false, Call::Finish));
            assert_eq!(
                (shown.done == 1, shown.failed.len(), shown.stand),
                (had_read_it, usize::from(!had_read_it), Stand::Ended),
                "{name}: {:?}",
                shown.failed
            );
            if had_read_it {
                assert!(town.held(2) == ["y"] && is_whole(&town, 2, ("y", &town.y)), "{name}");
            }
        }
    }
}

/// One of the version before takes the copy at X for its reason to delete the one at Y, in any moment of this
/// PC's move: the clip is there, for the copy this PC deletes X's for is its own.
#[test]
fn a_pc_of_the_version_before_that_deletes_the_other_copy_meanwhile_loses_nothing() {
    for (at, (is_at_x, call)) in MOMENTS.into_iter().enumerate() {
        let name = format!("{call:?} at {}", if is_at_x { "X" } else { "Y" });
        let town = Town::new(&format!("rule-before-{at}"), 1);
        town.comes("y", &town.y);
        town.is_in_both(0, &bytes(0));
        let (theirs, y_too) = (town.copy(0, "y").unwrap(), Arc::clone(&town.y));
        let place = if is_at_x { &town.x } else { &town.y };
        place.meanwhile(call, move |_place| {
            y_too.delete(&theirs.video()).unwrap();
            y_too.delete(&theirs.stored(SIDECAR).unwrap()).unwrap();
        });
        let shown = moved(&town, town.order(y()));
        assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{name}: {:?}", shown.failed);
        assert!(town.held(0) == ["y"] && is_whole(&town, 0, ("y", &town.y)), "{name}");
        assert_eq!((town.x.objects().len(), town.y.objects().len()), (0, 2), "{name}");
    }
}

/// A clip that was cut at one place alone is two videos, though both are as long: neither goes, whichever
/// way it is moved or copied, and the clip says why.
#[test]
fn a_clip_that_was_cut_at_one_place_alone_keeps_both() {
    for (name, from, delete) in [
        ("moved to the cut", "x", true),
        ("moved to the whole one", "y", true),
        ("copied to the cut", "x", false),
        ("copied to the whole one", "y", false),
    ] {
        for (kind, set_up) in KINDS {
            let town = Town::of(&format!("rule-cut-{from}-{delete}-{kind}"), 1, set_up);
            town.comes("y", &town.y);
            town.is_in_both(0, &cut(0));
            let before = (all(&town.x), all(&town.y));
            let to = Goes::Place(addon(if from == "x" { "y" } else { "x" }));
            let shown = moved(&town, Order { from: addon(from), delete, ..town.order(to) });
            assert_eq!((shown.done, shown.failed.len()), (0, 1), "{name}, {kind}");
            assert_eq!((shown.stand, town.held(0).len()), (Stand::Ended, 2), "{name}, {kind}");
            assert!(town.entry(0).sidecar.moved_from.is_empty(), "{name}, {kind}: X still has it");
            assert_eq!((all(&town.x), all(&town.y)), before, "{name}, {kind}");
        }
    }
}

/// The video on this PC is neither X's nor Y's: it goes nowhere, and X keeps its own. Regression: a copy to
/// this PC said that it was done, and marked the other video as the one that came back.
#[test]
fn another_version_on_this_pc_stops_its_clip_alone() {
    let folder = |town: &Town| {
        let own = town.dir.join("disk");
        fs::create_dir_all(&own).unwrap();
        Goes::Out(Out::Folder(own))
    };
    let goals = ["place", "here", "folder"].map(|goal| [(goal, true), (goal, false)]);
    for (goal, delete) in goals.concat() {
        for (len, own) in [("as long", cut(0)), ("shorter", bytes(0)[..300].to_vec())] {
            let town = Town::new(&format!("rule-here-{goal}-{delete}-{}", own.len()), 2);
            town.comes("y", &town.y);
            fs::write(&town.clips[0].1, &own).unwrap();
            let before = all(&town.x);
            let to = match goal {
                "place" => y(),
                "here" => Goes::THIS_PC,
                _ => folder(&town),
            };
            let shown = moved(&town, Order { delete, ..town.order(to) });
            assert_eq!((shown.done, shown.failed.len()), (1, 1), "{goal}, {len}, {delete}");
            assert_eq!(shown.failed[0].0, town.clips[0].0, "{goal}, {len}");
            assert_eq!(
                (town.held(0), fs::read(&town.clips[0].1).unwrap()),
                (vec!["x".into()], own)
            );
            assert!(!town.entry(0).sidecar.brought_back, "{goal}, {len}, {delete}");
            let object = town.copy(0, "x").unwrap().object;
            let mut there = all(&town.x);
            there.retain(|own, _| delete || *own == object);
            assert_eq!(there, BTreeMap::from([(object.clone(), before[&object].clone())]));
            assert!(!town.dir.join("disk/cs2/clip 0.mp4").exists(), "{goal}, {len}");
            let there = town.y.objects();
            assert!(!there.iter().any(|own| own.contains("clip 0")), "{goal}, {len}: {there:?}");
        }
    }
}

/// A copy that was in Y before is enough for a mere copy, and its video is not sent; a move makes its own beside
/// it. The older one goes last when this library sent it; one that another PC may count on stays, and the
/// clip names it on.
#[test]
fn a_copy_that_was_there_before_is_enough_for_a_copy_alone() {
    a_copy_was_there("cs2/clip 0.mp4", true);
    a_copy_was_there(&names::once("cs2/clip 0.mp4").unwrap(), false);
}

fn a_copy_was_there(object: &str, stays: bool) {
    let town = Town::new(&format!("rule-there-{stays}"), 1);
    town.comes("y", &town.y);
    let stored = town.y.put_object(object, &bytes(0));
    town.y.put_object(&object.replace("mp4", "json"), sidecar(town.clips[0].0).as_bytes());
    let copy = CloudCopy { target: TargetId::new("y").unwrap(), ..town.copy(0, "x").unwrap() };
    town.records(0, "y", CloudCopy { object: stored.object, etag: stored.stat.etag, ..copy });
    let before = town.copy(0, "y").unwrap();
    let shown = moved(&town, Order { delete: false, ..town.order(y()) });
    assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{:?}", shown.failed);
    assert_eq!(town.copy(0, "y").unwrap().video(), before.video(), "it was not sent again");
    assert!(beside(&town, ("y", &town.y), "json").is_some(), "the clip knows its sidecar there");
    let shown = moved(&town, town.order(y()));
    assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{:?}", shown.failed);
    let now = town.copy(0, "y").unwrap();
    assert!(now.object != before.object && is_whole(&town, 0, ("y", &town.y)));
    let left: Vec<_> = now.left.iter().map(|own| (&*own.object, own.objects.stays)).collect();
    assert_eq!(left, if stays { vec![(&*before.object, true)] } else { Vec::new() });
    assert_eq!(town.y.object(&before.object).is_some(), stays);
    let twice = if stays { vec![town.clips[0].0] } else { Vec::new() };
    assert_eq!(*shown.twice, twice, "the user hears of it");
    let (carrier, _hears) = town.carrier();
    assert_eq!(*carrier.shown().unwrap().twice, twice, "also after a restart");
    assert_eq!((town.held(0), town.x.objects().len()), (vec!["y".into()], 0));
}

/// Somebody deletes the new copy right before X's would go: the clip goes once more.
#[test]
fn a_new_copy_that_is_gone_before_the_delete_is_made_again() {
    let town = Town::new("rule-lost", 1);
    town.comes("y", &town.y);
    let x = town.end("x", &town.x);
    let gone = Arc::clone(&town.y);
    x.before_delete(move || {
        let is_video = |own: &String| gone.object(own) == Some(bytes(0));
        for object in gone.objects().into_iter().filter(is_video) {
            let stat = gone.stat(&RemoteRef::named(object.clone())).unwrap();
            gone.delete(&Recorded { object, stat }).unwrap();
        }
    });
    town.board.comes(Arc::new(x));
    let shown = moved(&town, town.order(y()));
    assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{:?}", shown.failed);
    assert!(town.held(0) == ["y"] && is_whole(&town, 0, ("y", &town.y)));
    assert_eq!((town.x.objects().len(), town.y.sent_parts().len()), (0, 4), "both files twice");
}

/// The title another PC gave the clip at X goes along when nothing was changed here since; when both were
/// changed the copy stays; and what was changed here alone goes as it is.
#[test]
fn what_another_pc_changed_of_a_clip_is_not_deleted_unread() {
    let titled = |town: &Town, title: &str| {
        let own = sidecar(town.clips[0].0);
        own.replace(r#""version":3,"#, &format!(r#""version":3,"title":"{title}","#))
    };
    for (there, here, wanted) in [
        (Some("There"), None, Some("There")),
        (None, Some("Here"), Some("Here")),
        (Some("There"), Some("Here"), None),
    ] {
        let name = format!("{there:?}, {here:?}");
        let town = Town::new(&format!("rule-title-{}-{}", there.is_some(), here.is_some()), 1);
        town.comes("y", &town.y);
        let own = town.puts_beside(0, "json", sidecar(town.clips[0].0).as_bytes());
        if let Some(title) = there {
            town.x.put_object(&own.object, titled(&town, title).as_bytes());
        }
        if let Some(title) = here {
            let title = Some(title.to_owned());
            update_sidecar(&town.library, &town.entry(0), |own| own.title = title).unwrap();
        }
        let before = all(&town.x);
        let shown = moved(&town, town.order(y()));
        let Some(wanted) = wanted else {
            assert_eq!((shown.done, shown.failed.len(), town.held(0)), (0, 1, vec!["x".into()]));
            assert_eq!((all(&town.x), town.y.objects().len()), (before, 0), "{name}");
            continue;
        };
        assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{name}: {:?}", shown.failed);
        assert_eq!(town.entry(0).sidecar.title.as_deref(), Some(wanted), "{name}");
        let sent = beside(&town, ("y", &town.y), "json").unwrap();
        let sent: Sidecar = serde_json::from_slice(&sent).unwrap();
        assert_eq!((sent.title.as_deref(), town.x.objects().len()), (Some(wanted), 0), "{name}");
    }
}

/// A copy that says nothing of what was sent is from before 0.8.0. A sidecar there of that time went once,
/// with the video, and what the clip got here since is newer. One of today follows every change, so it may
/// be another PC's word: when the user would lose a title the clip stays, and when both say the same it goes.
#[test]
fn a_sidecar_nobody_noted_counts_by_the_version_that_sent_it() {
    for (version, there, goes) in [
        (3, "There", true),
        (SENT_AGAIN - 1, "There", true),
        (SENT_AGAIN, "There", false),
        (SENT_AGAIN, "Here", true),
    ] {
        let name = format!("{version}, {there}");
        let town = Town::new(&format!("rule-noted-{version}-{there}"), 1);
        town.comes("y", &town.y);
        let own = sidecar(town.clips[0].0);
        // Not the very same file either way: an add-on of the other PC wrote something down.
        let says = format!(r#""version":{version},"title":"{there}","ext":{{"other/a":"YQ=="}},"#);
        let object = town.puts_beside(0, SIDECAR, own.as_bytes()).object;
        town.x.put_object(&object, own.replace(r#""version":3,"#, &says).as_bytes());
        let mut copy = town.copy(0, "x").unwrap();
        (copy.sent, copy.objects.beside) = (BTreeMap::new(), BTreeMap::new());
        town.records(0, "x", copy);
        let titled = |own: &mut Sidecar| own.title = Some("Here".to_owned());
        update_sidecar(&town.library, &town.entry(0), titled).unwrap();
        let before = all(&town.x);
        let shown = moved(&town, town.order(y()));
        assert_eq!(town.entry(0).sidecar.title.as_deref(), Some("Here"), "{name}");
        if goes {
            assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{name}: {:?}", shown.failed);
            assert_eq!((town.held(0), town.x.objects().len()), (vec!["y".into()], 0), "{name}");
        } else {
            assert_eq!(*shown.failed, [(town.clips[0].0, text!("carry.two_details").into())]);
            assert_eq!((town.held(0), all(&town.x)), (vec!["x".into()], before), "{name}");
        }
    }
}

/// What a PC writes into a clip's sidecar.
type Change = fn(&mut Sidecar);

/// Regression: of what two PCs changed of a clip only the title, the tags and the favourite counted. Anything
/// else another PC had written went with X's sidecar, and Y never had it. What an add-on wrote keeps no clip:
/// a fact that is missing here comes along, and one that is here stays as it is.
#[test]
fn what_another_pc_wrote_beside_the_title_is_not_deleted_unread() {
    let facts = |own: &mut Sidecar| {
        own.ext = [("own/note", "dGhlcmU="), ("other/note", "dGhlcmU=")]
            .map(|(name, fact)| (name.to_owned(), fact.to_owned()))
            .into();
    };
    let changes: [(&str, Change); 5] = [
        ("overlay", |own| own.overlay = Some(InputOverlay::default())),
        ("collection", |own| own.collections = vec![CollectionId::from_u128(7)]),
        ("label", |own| own.labels = vec![Label::Kept]),
        ("input", |own| own.input_removed = true),
        ("facts", facts),
    ];
    for (name, changes) in changes {
        let town = Town::new(&format!("rule-details-{name}"), 1);
        town.comes("y", &town.y);
        let own = sidecar(town.clips[0].0);
        let object = town.puts_beside(0, SIDECAR, own.as_bytes()).object;
        let mut theirs: Sidecar = serde_json::from_str(&own).unwrap();
        theirs.version = SENT_AGAIN;
        changes(&mut theirs);
        town.x.put_object(&object, &serde_json::to_vec(&theirs).unwrap());
        // Something was changed here since too, and nothing the user wrote.
        let notes = |own: &mut Sidecar| {
            own.ext.insert("own/note".to_owned(), "aGVyZQ==".to_owned());
        };
        update_sidecar(&town.library, &town.entry(0), notes).unwrap();
        let before = all(&town.x);
        let shown = moved(&town, town.order(y()));
        if name != "facts" {
            assert_eq!(*shown.failed, [(town.clips[0].0, text!("carry.two_details").into())]);
            assert_eq!((town.held(0), all(&town.x)), (vec!["x".into()], before), "{name}");
            continue;
        }
        assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{:?}", shown.failed);
        let sent = beside(&town, ("y", &town.y), SIDECAR).unwrap();
        for own in [town.entry(0).sidecar, serde_json::from_slice(&sent).unwrap()] {
            let facts: Vec<_> = own.ext.iter().map(|(name, fact)| (&**name, &**fact)).collect();
            assert_eq!(facts, [("other/note", "dGhlcmU="), ("own/note", "aGVyZQ==")]);
        }
    }
}

/// Regression: the title another PC gave the clip took the place of the one the user gave it here in the moment
/// in which X was asked. That is a clip that was changed on both.
#[test]
fn a_title_given_while_x_is_asked_stays() {
    let town = Town::new("rule-title-asked", 1);
    town.comes("y", &town.y);
    let own = sidecar(town.clips[0].0);
    let object = town.puts_beside(0, SIDECAR, own.as_bytes()).object;
    let theirs = own.replace(r#""version":3,"#, r#""version":8,"title":"There","#);
    town.x.put_object(&object, theirs.as_bytes());
    let (library, pc) = (Arc::clone(&town.library), town.reads());
    town.x.meanwhile(Call::Read, move |_x| {
        let titled = |own: &mut Sidecar| own.title = Some("Here".to_owned());
        update_sidecar(&library, &pc.entry(0), titled).unwrap();
    });
    let before = all(&town.x);
    let (carrier, hears) = town.carrier();
    carrier.start(town.order(y())).unwrap();
    // It is tried once more after a rest.
    until(&hears, |shown| shown.waits.is_some() && shown.under_way.is_empty());
    town.steps.advance(TimeSpan::from_secs(30));
    carrier.rest();
    let shown = carrier.shown().unwrap();
    assert_eq!(town.entry(0).sidecar.title.as_deref(), Some("Here"));
    assert_eq!(*shown.failed, [(town.clips[0].0, text!("carry.two_details").into())]);
    assert_eq!((town.held(0), all(&town.x)), (vec!["x".into()], before));
}

/// Regression: the clip was marked as one that left X as soon as Y had it. A move that ended there for good
/// left the mark, and X never took the clip again by itself. It is not marked either while Y is looked at once
/// more, which takes a while where a file has to go again.
#[test]
fn a_clip_counts_as_gone_from_x_only_once_its_copy_goes() {
    let town = Town::new("rule-marked", 1);
    town.comes("y", &town.y);
    let (x, pc) = (town.end("x", &town.x), town.reads());
    let ((tells, told), (says, said)) = (channel(), channel());
    let too = town.reads();
    let (y_too, looks) = (Arc::clone(&town.y), town.reads());
    x.before_delete(move || {
        let tells_too = tells.clone();
        y_too.meanwhile(Call::Stat, move |_y| {
            let sidecar = looks.entry(0).sidecar;
            tells_too.send((sidecar.copies.len(), sidecar.moved_from)).unwrap();
        });
        let sidecar = pc.entry(0).sidecar;
        tells.send((sidecar.copies.len(), sidecar.moved_from)).unwrap();
    });
    town.board.comes(Arc::new(x));
    town.x.meanwhile(Call::Delete, move |_x| {
        says.send(too.entry(0).sidecar.moved_from).unwrap();
    });
    let shown = moved(&town, town.order(y()));
    assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{:?}", shown.failed);
    for when in ["before the look", "in it"] {
        assert_eq!(told.try_recv().unwrap(), (2, Vec::new()), "{when}: Y has it, and X still does");
    }
    assert_eq!(said.try_recv().unwrap(), [addon("x")]);
}

/// The program ended once X's copy was gone and before the clip left the library, and X's own look forgot the
/// copy meanwhile. The clip is in the folder with all it has, and the move counts it as one that went.
#[test]
fn a_clip_that_is_in_its_folder_alone_has_arrived() {
    let town = Town::new("rule-ghost", 1);
    let folder = town.dir.join("disk");
    fs::create_dir_all(&folder).unwrap();
    let to = || Goes::Out(Out::Folder(folder.clone()));
    assert_eq!(moved(&town, Order { delete: false, ..town.order(to()) }).done, 1);
    let entry = town.entry(0);
    let forgets = CopyPatch::Remove { was: entry.sidecar.copies[0].clone() };
    patch_copy(&town.library, &entry.sidecar_path, entry.id, &forgets).unwrap();
    let shown = moved(&town, town.order(to()));
    assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{:?}", shown.failed);
    assert!(read_listed(&town.clips[0].1).is_err(), "it is no clip of the library any more");
    assert_eq!(fs::read(folder.join("cs2/clip 0.mp4")).unwrap(), bytes(0));
    assert!(folder.join("cs2/clip 0.json").exists());
}

/// Regression: the storage X led to another bucket before, and that one still has the clip too. The sidecar
/// in the folder forgot it with the copy that went.
#[test]
fn a_copy_in_the_bucket_before_is_still_named_in_the_folder() {
    let town = Town::new("rule-before-bucket", 1);
    let target = TargetId::new("before").unwrap();
    town.records(0, "x", CloudCopy { target, ..town.copy(0, "x").unwrap() });
    let folder = town.dir.join("disk");
    fs::create_dir_all(&folder).unwrap();
    let shown = moved(&town, town.order(Goes::Out(Out::Folder(folder.clone()))));
    assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{:?}", shown.failed);
    let there = fs::read(folder.join("cs2/clip 0.json")).unwrap();
    let there: Sidecar = serde_json::from_slice(&there).unwrap();
    let named =
        |own: &Sidecar| -> Vec<_> { own.copies.iter().map(|own| own.target.clone()).collect() };
    assert_eq!(named(&there), ["before"]);
    assert_eq!(named(&town.entry(0).sidecar), ["before"], "and in the library");
}

/// Regression: a drive that keeps coarser times than Windows gave the video another one than the copy
/// records, and the clip that had just come was taken for another version. No drive keeps this one.
#[test]
fn a_video_comes_here_though_the_drive_cannot_keep_its_time() {
    let town = Town::new("rule-coarse", 1);
    let mut copy = town.copy(0, "x").unwrap();
    copy.file_modified = WallTime::from_unix_millis(-1);
    town.records(0, "x", copy);
    let shown = moved(&town, town.order(Goes::THIS_PC));
    assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{:?}", shown.failed);
    assert_eq!((fs::read(&town.clips[0].1).unwrap(), town.x.objects().len()), (bytes(0), 0));
}

/// An input track that only X has goes along. One X names and cannot give keeps the copy there.
#[test]
fn an_input_track_that_only_x_has_goes_along_or_keeps_the_copy() {
    for is_there in [true, false] {
        let town = Town::new(&format!("rule-input-{is_there}"), 1);
        town.comes("y", &town.y);
        let track = town.puts_beside(0, "bspinput", b"keys");
        if !is_there {
            town.x.delete(&track).unwrap();
        }
        let before = all(&town.x);
        let shown = moved(&town, town.order(y()));
        if is_there {
            assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{:?}", shown.failed);
            assert_eq!(beside(&town, ("y", &town.y), "bspinput").unwrap(), b"keys");
            assert_eq!((town.held(0), town.x.objects().len()), (vec!["y".into()], 0));
        } else {
            assert_eq!((shown.done, shown.failed.len(), town.held(0)), (0, 1, vec!["x".into()]));
            assert_eq!(all(&town.x), before);
        }
    }
}

/// The program ended between the new copy and X's delete, and meanwhile the new copy's sidecar went: nobody
/// but this PC would find the clip there, so it is made again before X's goes.
#[test]
fn a_copy_without_its_sidecar_does_not_count_after_a_restart() {
    let town = Town::new("rule-no-json", 1);
    town.comes("y", &town.y);
    let (carrier, _hears) = town.carrier();
    let carrier = Arc::new(carrier);
    stops_at_a_delete(&town, &carrier);
    carrier.start(town.order(y())).unwrap();
    carrier.rest();
    assert_eq!((carrier.shown().unwrap().stand, town.held(0).len()), (Stand::Stopped, 2));
    town.y.delete(&town.copy(0, "y").unwrap().stored("json").unwrap()).unwrap();
    carrier.go_on();
    carrier.rest();
    let shown = carrier.shown().unwrap();
    assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{:?}", shown.failed);
    assert!(is_whole(&town, 0, ("y", &town.y)) && beside(&town, ("y", &town.y), "json").is_some());
    assert_eq!(town.x.objects().len(), 0);
}

/// Has `place` delete the first object and none after it; `counts` how many it was asked for.
fn deletes_one(place: &FakeTarget, counts: Arc<AtomicU32>) {
    place.meanwhile(Call::Delete, move |place| {
        if counts.fetch_add(1, Ordering::SeqCst) > 0 {
            place.fail_next(Call::Delete, 1, &TargetError::new(Problem::Rejected, "locked"));
        }
        deletes_one(place, counts);
    });
}

/// What the place will not delete is told with the clip that went, asked for once and never again.
#[test]
fn a_file_the_place_never_deletes_ends_no_move_and_is_not_asked_for_forever() {
    let town = Town::new("rule-refused", 1);
    town.comes("y", &town.y);
    let track = town.puts_beside(0, "bspinput", b"keys");
    let asked = Arc::default();
    deletes_one(&town.x, Arc::clone(&asked));
    let shown = moved(&town, town.order(y()));
    assert_eq!((shown.done, shown.failed.len(), shown.stand), (1, 0, Stand::Ended));
    let why = kept!("carry.left", why = Kept::from("locked"));
    assert_eq!(*shown.left_there, [(town.clips[0].0, why)]);
    assert_eq!(asked.load(Ordering::SeqCst), 2, "the video, and the track once");
    assert_eq!(town.x.objects(), [track.object], "it is still named by the clip");
    assert_eq!(town.held(0), ["y"]);
    assert!(!town.copy(0, "x").unwrap().verified, "and stands for nothing");
}

/// The user set up another account while the move stood: it waits and says so, no clip counts as arrived in a
/// place it never went to, and it goes on by itself with the account it began with.
#[test]
fn a_move_goes_on_only_between_the_places_it_began_with() {
    let town = Town::new("rule-account", 2);
    town.comes("y", &town.y);
    let (carrier, hears) = town.carrier();
    let carrier = Arc::new(carrier);
    stops_at_a_delete(&town, &carrier);
    carrier.start(town.order(y())).unwrap();
    carrier.rest();
    let before = all(&town.x);
    let another = Arc::new(FakeTarget::new());
    town.board.comes(Arc::new(town.end("y", &another).at("another")));
    carrier.go_on();
    let waits = until(&hears, |shown| shown.waits.is_some()).waits.unwrap();
    assert_eq!(waits, kept!("carry.other_place", name = "y"));
    assert_eq!((all(&town.x), another.objects().len()), (before, 0));
    town.comes("y", &town.y);
    carrier.rest();
    let shown = carrier.shown().unwrap();
    assert_eq!((shown.done, shown.stand), (2, Stand::Ended), "{:?}", shown.failed);
    assert!((0..2).all(|at| is_whole(&town, at, ("y", &town.y))));
}

/// A share with the clip 0 in it, as the clip's files say, in the place of X.
fn share_as_x(town: &Town) -> Arc<ShareTarget> {
    let root = town.dir.join("share");
    fs::create_dir_all(root.join("cs2")).unwrap();
    fs::write(root.join("cs2/clip 0.mp4"), bytes(0)).unwrap();
    fs::write(root.join("cs2/clip 0.json"), sidecar(town.clips[0].0)).unwrap();
    let share = Arc::new(ShareTarget::new(&root.display().to_string(), None).unwrap());
    let mut copy = town.copy(0, "x").unwrap();
    copy.object = "cs2/clip 0.mp4".to_owned();
    let stat = share.stat(&RemoteRef::named(copy.object.clone())).unwrap();
    (copy.etag, copy.crc64nvme, copy.objects.version) = (stat.etag, stat.crc64nvme, stat.version);
    town.records(0, "x", copy);
    let reach = Arc::clone(&share);
    let journals = town.dir.join("journals/x");
    town.board.comes(Arc::new(Bucket::new(
        "x",
        journals,
        Box::new(move || Arc::clone(&reach) as _),
    )));
    share
}

/// The folder the clips are to go to is the share they are on, or lies around it or in it: the file that
/// is there is X's own, and the move does not begin.
#[test]
fn clips_do_not_go_into_the_folder_they_are_in() {
    let town = Town::new("rule-folder", 1);
    drop(share_as_x(&town));
    for folder in ["share", ".", "share/cs2"] {
        let to = Goes::Out(Out::Folder(town.dir.join(folder)));
        let shown = moved(&town, town.order(to));
        assert!(matches!(shown.stand, Stand::Holds(_)), "{folder}: {shown:?}");
        assert_eq!(fs::read(town.dir.join("share/cs2/clip 0.mp4")).unwrap(), bytes(0), "{folder}");
        assert_eq!(town.held(0), ["x"], "{folder}");
    }
}

/// What a share has on its disk is read back before X's copy goes: a byte that is another one there is
/// found, though the share still takes the file for the recorded one, and the clip goes once more.
#[test]
fn a_share_shows_its_own_bytes_before_the_copy_goes() {
    let town = Town::new("rule-share", 1);
    let root = town.dir.join("nas");
    fs::create_dir_all(&root).unwrap();
    let share = Arc::new(ShareTarget::new(&root.display().to_string(), None).unwrap());
    let looks = Arc::clone(&share);
    let end =
        Bucket::new("y", town.dir.join("journals/y"), Box::new(move || Arc::clone(&share) as _));
    town.board.comes(Arc::new(end));
    let x = town.end("x", &town.x);
    let folder = root.join("cs2");
    let (tells, told) = channel();
    x.before_delete(move || {
        let video = fs::read_dir(&folder).unwrap().flatten().map(|own| own.path());
        let video = video.into_iter().find(|own| own.extension().is_some_and(|own| own == "mp4"));
        let video = video.unwrap();
        let object = format!("cs2/{}", video.file_name().unwrap().to_string_lossy());
        let stat = looks.stat(&RemoteRef { object: object.clone(), etag: None, version: None });
        bsp_cloud::damage(&video, 300).unwrap();
        let held = looks.hold(&Recorded { object, stat: stat.unwrap() }).unwrap();
        tells.send(held.is_some()).unwrap();
    });
    town.board.comes(Arc::new(x));
    let shown = moved(&town, town.order(y()));
    assert_eq!(told.try_recv(), Ok(true), "the share takes the damaged file for the recorded one");
    assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{:?}", shown.failed);
    let own = town.copy(0, "y").unwrap();
    assert_eq!(fs::read(root.join(own.object)).unwrap(), bytes(0));
    assert_eq!((town.held(0), town.x.objects().len()), (vec!["y".into()], 0));
}

/// A clip that this PC found at X, where another one sent it, goes to Y: the user asked for that. The other PC
/// loses only the old place, and the whole clip is at Y.
#[test]
fn a_clip_of_another_pc_moves_and_only_its_old_place_is_gone() {
    for (kind, set_up) in KINDS {
        let town = Town::of(&format!("rule-found-{kind}"), 1, set_up);
        town.comes("y", &town.y);
        town.puts_beside(0, "bspinput", b"keys");
        let other = town.other_pc(&format!("rule-found-other-{kind}"));
        let mut found = town.copy(0, "x").unwrap();
        found.objects.stays = true;
        town.records(0, "x", found);
        let shown = moved(&town, town.order(y()));
        assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{kind}: {:?}", shown.failed);
        assert!(town.held(0) == ["y"] && is_whole(&town, 0, ("y", &town.y)), "{kind}");
        assert_eq!(beside(&town, ("y", &town.y), "bspinput").as_deref(), Some(&b"keys"[..]));
        assert!(!town.copy(0, "y").unwrap().objects.stays, "{kind}: this PC sent it");
        assert_eq!((other.held(0), town.x.objects().len()), (vec!["x".to_owned()], 0), "{kind}");
    }
}

/// What X's copy came in the place of never went to Y. One that another PC may have as its only copy stays
/// there, the clip names it on, and the user hears of it; one that this library sent goes along.
#[test]
fn an_older_copy_that_another_pc_may_have_does_not_go_with_a_move() {
    let town = Town::new("rule-before-it", 1);
    town.comes("y", &town.y);
    let mut copy = town.copy(0, "x").unwrap();
    let before = |object: &str| {
        let stored = town.x.put_object(object, &cut(0));
        let objects = Objects { version: stored.stat.version, ..Objects::default() };
        CloudCopy { object: stored.object, etag: stored.stat.etag, objects, ..copy.clone() }
    };
    let theirs = before("cs2/theirs.mp4");
    let ours = before(&names::once("cs2/ours.mp4").unwrap());
    copy.left = vec![theirs.clone(), ours];
    town.records(0, "x", copy);
    let shown = moved(&town, town.order(y()));
    assert_eq!((shown.done, shown.stand), (1, Stand::Ended), "{:?}", shown.failed);
    assert_eq!(town.held(0), ["y"]);
    assert_eq!(all(&town.x), BTreeMap::from([(theirs.object.clone(), cut(0))]));
    let named = town.copy(0, "x").unwrap();
    assert!(named.objects.gone && named.left.iter().any(|own| own.object == theirs.object));
    let left: Vec<_> = shown.left_there.iter().map(|(clip, _)| *clip).collect();
    assert_eq!(left, [town.clips[0].0], "the user hears of it");
}
