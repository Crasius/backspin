use bsp_cloud::target::fake::{Call, FakeTarget};
use bsp_model::time::WallTime;

use super::*;
use crate::carry::rig::Bucket;

const OURS: &str = "5";

fn words(at: &Arc<FakeTarget>, id: &str) -> Words {
    let end = Bucket::new("x", "journals".into(), Box::new(|| Arc::new(FakeTarget::new()) as _));
    Words::new(id, [&(Arc::new(end.telling(at)) as Arc<dyn End>)])
}

fn at(minutes: i64) -> WallTime {
    WallTime::from_unix_millis(1_794_600_000_000 + minutes * 60_000)
}

fn names(place: &FakeTarget) -> Vec<String> {
    place.objects().iter().map(|own| own.trim_start_matches("fake-root/").to_owned()).collect()
}

/// One that goes holds up one that begins, whatever their ids are, until it takes its word back; and that
/// one leaves none while it waits.
#[test]
fn a_move_waits_for_the_one_that_goes() {
    for (first, second) in [("1", "2"), ("2", "1")] {
        let place = Arc::new(FakeTarget::new());
        let (mut goes, mut waits) = (words(&place, first), words(&place, second));
        assert_eq!(goes.look(), None);
        assert!(waits.look().is_some() && waits.look().is_some());
        assert_eq!(names(&place), [format!("backspin-move-{first}.json")]);
        assert_eq!(goes.look(), None, "the one that waits changes nothing for it");
        goes.take_back();
        assert_eq!(waits.look(), None);
        waits.take_back();
        assert_eq!(names(&place), Vec::<String>::new());
    }
}

/// Two that began in the same moment see each other at the next look: the smaller id goes on.
#[test]
fn of_two_that_began_at_once_the_first_ordered_goes_on() {
    for (theirs, waits) in [("4", true), ("6", false)] {
        let place = Arc::new(FakeTarget::new());
        let mut ours = words(&place, OURS);
        assert_eq!(ours.look(), None);
        place.put_object(&format!("fake-root/backspin-move-{theirs}.json"), b"{}");
        assert_eq!(ours.look().is_some(), waits, "{theirs}");
        let own = format!("backspin-move-{OURS}.json");
        assert_eq!(names(&place).contains(&own), !waits, "one that waits says so to nobody");
    }
}

/// A word nobody wrote again for ten minutes of the place's time was left behind, whatever the clocks of the
/// PCs say; one of this very move that a crash left holds up nothing either.
#[test]
fn a_word_that_was_left_behind_holds_up_nobody() {
    for (age, waits) in [(9, true), (10, false)] {
        let place = Arc::new(FakeTarget::new());
        place.at(at(0));
        for name in ["1.json", "2-waits.json", "5.json", "5-waits.json"] {
            place.put_object(&format!("fake-root/backspin-move-{name}"), b"{}");
        }
        place.at(at(age));
        let mut ours = words(&place, OURS);
        assert_eq!(ours.look().is_some(), waits, "{age} minutes");
        if !waits {
            assert_eq!(names(&place), ["backspin-move-5.json"]);
        }
    }
}

/// A move of an hour leaves one file there and one version of it.
#[test]
fn a_word_that_is_written_again_and_again_is_there_once() {
    let place = Arc::new(FakeTarget::new());
    place.keep_versions();
    let mut ours = words(&place, OURS);
    for minute in 0..60 {
        place.at(at(minute));
        assert_eq!(ours.look(), None);
        assert_eq!(names(&place), ["backspin-move-5.json"]);
        assert_eq!(place.versions_of("fake-root/backspin-move-5.json"), 1);
    }
    ours.take_back();
    assert_eq!(names(&place), Vec::<String>::new());
}

/// A place that takes no such file, or does not answer, stops nothing.
#[test]
fn a_word_that_cannot_be_written_or_read_stops_nothing() {
    let place = Arc::new(FakeTarget::new());
    place.put_object("fake-root/backspin-move-1.json", b"{}");
    let refused = TargetError::new(Problem::KeysRefused, "no");
    place.fail_next(Call::Begin, 2, &refused);
    let mut ours = words(&place, OURS);
    assert_eq!(ours.look(), None);
    assert!(ours.look().is_some(), "once it can");
}
