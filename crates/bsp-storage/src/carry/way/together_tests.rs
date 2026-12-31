use std::sync::Arc;
use std::sync::mpsc::channel;

use bsp_cloud::target::fake::{Call, FakeTarget};
use bsp_cloud::target::{ErrorClass, Problem, Recorded};
use bsp_cloud::{Objects, TargetId};
use bsp_model::time::WallTime;

use super::*;
use crate::deletes::Deleted;

/// A copy of the clip `at` that records its video and its sidecar.
fn copy_at(place: &FakeTarget, at: u128) -> (ClipId, CloudCopy) {
    let put = |extension: &str| place.put_object(&format!("clips/{at}.{extension}"), b"bytes");
    let Recorded { object, stat } = put("mp4");
    let beside = BTreeMap::from([("json".to_owned(), put("json"))]);
    let copy = CloudCopy {
        target: TargetId::new("main").unwrap(),
        object,
        beside: BTreeMap::new(),
        sent: BTreeMap::new(),
        objects: Objects { version: stat.version, beside, ..Objects::default() },
        size: stat.size,
        file_modified: WallTime::from_unix_millis(1),
        etag: stat.etag,
        crc64nvme: stat.crc64nvme,
        uploaded: WallTime::from_unix_millis(1),
        verified: true,
        left: Vec::new(),
    };
    (ClipId::from_u128(at), copy)
}

type Came = Result<Option<Answer>, TargetError>;

/// [`ends`] of clips none of which breaks off.
fn leave(
    place: &Arc<FakeTarget>,
    count: u128,
    how: (&Arc<StopSignal>, impl FnOnce()),
    looks: impl Fn(u128) -> Result<bool, TargetError> + Copy + Send + 'static,
) -> Vec<Came> {
    ends(place, count, how, looks).into_iter().map(Option::unwrap).collect()
}

/// What `count` clips come to that leave `place` at once, while the call of the first of them is held
/// until all others wait and `meanwhile` happened. `looks` says of each whether it is where it goes. `None` for
/// one whose thread broke off.
fn ends(
    place: &Arc<FakeTarget>,
    count: u128,
    (stop, meanwhile): (&Arc<StopSignal>, impl FnOnce()),
    looks: impl Fn(u128) -> Result<bool, TargetError> + Copy + Send + 'static,
) -> Vec<Option<Came>> {
    let together = Arc::new(Together::default());
    let ((begun, begins), (go, goes)) = (channel(), channel());
    place.meanwhile(Call::Delete, move |_place| {
        begun.send(()).unwrap();
        goes.recv().unwrap();
    });
    let leaves = |at: u128| {
        let (place, together, stop) = (Arc::clone(place), Arc::clone(&together), Arc::clone(stop));
        let (clip, copy) = copy_at(&place, at);
        std::thread::spawn(move || {
            together.delete(place.as_ref(), (clip, &copy), &|| looks(at), &stop)
        })
    };
    let first = leaves(0);
    begins.recv().unwrap();
    let others: Vec<_> = (1..count).map(leaves).collect();
    let all = usize::try_from(count).unwrap() - 1;
    let state = together.state.lock().unwrap();
    drop(together.came.wait_while(state, |state| state.waits < all).unwrap());
    meanwhile();
    go.send(()).unwrap();
    std::iter::once(first).chain(others).map(|own| own.join().ok()).collect()
}

/// All of the copy went.
const WHOLE: Came = Ok(Some(Answer { came_to: Deleted::Whole, left: Vec::new() }));

/// The first asks at once and for itself, the others that came meanwhile with one call after it, and what
/// went wrong with one of them is told to that one alone.
#[test]
fn clips_that_end_while_a_call_is_under_way_go_with_the_next_one() {
    let place = Arc::new(FakeTarget::new());
    place.takes_many();
    let refused = TargetError::new(Problem::KeysRefused, "locked");
    let fails = {
        let (place, refused) = (Arc::clone(&place), refused.clone());
        // Behind the held one and its sidecar: one video of the others.
        move || {
            place.meanwhile(Call::Delete, |_held| {});
            place.meanwhile(Call::Delete, |_its_sidecar| {});
            place.meanwhile(Call::Delete, move |place| place.fail_next(Call::Delete, 1, &refused));
        }
    };
    let came = leave(&place, 5, (&Arc::new(StopSignal::new()), fails), |_at| Ok(true));
    assert_eq!(place.many(), [1, 1, 4, 3], "videos, what lies beside them, and the same again");
    assert_eq!(came[0], WHOLE);
    let whole = came.iter().filter(|own| **own == WHOLE).count();
    let failed: Vec<_> = came.iter().filter_map(|own| own.as_ref().err()).collect();
    assert_eq!((whole, failed), (4, vec![&refused]));
    assert_eq!(place.objects().len(), 2, "that clip's video and its sidecar");
}

/// Regression: a clip that waited behind the deletes of others went with the next call because of a look from
/// before them. Each is looked at again now, once that call ended and before its own begins. One that is not
/// where it goes any more keeps its copy, and so does one that nobody can tell of.
#[test]
fn a_clip_that_waited_is_looked_at_again_before_it_goes() {
    static LOOKED: Mutex<Vec<u128>> = Mutex::new(Vec::new());
    let place = Arc::new(FakeTarget::new());
    place.takes_many();
    let away = || TargetError::new(Problem::Unreachable, "no answer");
    let looks = |at| {
        LOOKED.lock().unwrap().push(at);
        match at {
            1 => Ok(false),
            2 => Err(TargetError::new(Problem::Unreachable, "no answer")),
            _ => Ok(true),
        }
    };
    let none_yet = || assert_eq!(*LOOKED.lock().unwrap(), []);
    let came = leave(&place, 5, (&Arc::new(StopSignal::new()), none_yet), looks);
    assert_eq!(came, [WHOLE, Ok(None), Err(away()), WHOLE, WHOLE]);
    let mut looked = LOOKED.lock().unwrap().clone();
    looked.sort_unstable();
    assert_eq!(looked, [1, 2, 3, 4], "the first one did not wait");
    assert_eq!((place.many(), place.objects().len()), (vec![1, 1, 2, 2], 4), "two went together");
}

/// Regression: a thread that broke off in its look or in its call was waited for by all others for good, also
/// past a stop. They go on, and those that went with its call hear that nobody knows what came of it.
#[test]
fn a_clip_that_breaks_off_lets_the_others_go() {
    let stop = Arc::new(StopSignal::new());
    let new = || {
        let place = Arc::new(FakeTarget::new());
        place.takes_many();
        place
    };
    let whole = || Some(WHOLE);

    let place = new();
    let looks = |at| if at == 1 { panic!("in its look") } else { Ok(true) };
    let came = ends(&place, 4, (&stop, || {}), looks);
    assert_eq!(came, [whole(), None, whole(), whole()]);
    assert_eq!(place.objects().len(), 2, "all of the one that broke off");

    let place = new();
    let breaks = |place: &FakeTarget| place.meanwhile(Call::Delete, |_place| panic!("in its call"));
    // At the first one's sidecar: it was alone in its call.
    let came = ends(&place, 4, (&stop, || breaks(&place)), |_at| Ok(true));
    assert_eq!(came, [None, whole(), whole(), whole()]);

    let place = new();
    let then = || place.meanwhile(Call::Delete, move |place| breaks(place));
    let came = ends(&place, 4, (&stop, then), |_at| Ok(true));
    assert_eq!(came[0], whole());
    let others = &came[1..];
    assert_eq!(others.iter().filter(|own| own.is_none()).count(), 1, "the one that asked for them");
    let said = others.iter().flatten().filter_map(|own| own.as_ref().err());
    assert!(said.map(TargetError::class).eq([ErrorClass::Later; 2]), "{others:?}");
}

/// A stop while a call is under way: that call says what it did, and nothing else is asked for.
#[test]
fn a_stop_lets_the_clips_that_wait_go_without_a_delete() {
    let place = Arc::new(FakeTarget::new());
    place.takes_many();
    let stop = Arc::new(StopSignal::new());
    let came = leave(&place, 4, (&stop, || stop.stop()), |at| panic!("{at} goes nowhere"));
    assert_eq!(came[0], WHOLE);
    for own in &came[1..] {
        assert!(own.as_ref().is_err_and(|error| error.is(Problem::Stopped)), "{own:?}");
    }
    assert_eq!((place.many(), place.objects().len()), (vec![1, 1], 6));
}
