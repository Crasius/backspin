//! New rules on the video thread (rule `testing`): each moment once, on the detector's own pass in
//! memory at 60 fps, and nothing allocated or dropped there (rule `pipeline`, PL-03).

use std::sync::Arc;
use std::sync::atomic::Ordering;

use bsp_testkit::count_allocations;

use super::super::tests::{
    ELIMINATED, Links, MemoryPass, NOISE, detected, finals, finals_hud, frame_at, manual_clock,
    wiring,
};
use super::super::{DetectorReport, DetectorWatch, Wiring, setup};
use super::*;
use crate::control::CONTROL_MESSAGES;

/// The video thread with a detector, and both ends of its renewal.
struct Screen {
    detecting: Detecting<MemoryPass>,
    renewer: Renewer<MemoryPass>,
    wiring: Wiring,
    links: Links,
    frame: i64,
}

fn detector(wiring: &Wiring) -> LiveDetector<MemoryPass> {
    let open = |profile: &_| Ok(MemoryPass::new(profile));
    setup(&finals(), finals_hud(), open, wiring.clone()).expect("THE FINALS' profile loads")
}

impl Screen {
    fn new(has_one: bool) -> Self {
        let (wiring, links) = wiring(CONTROL_MESSAGES, manual_clock());
        let (renewer, detecting) = renewed(has_one.then(|| detector(&wiring)));
        Self { detecting, renewer, wiring, links, frame: 0 }
    }

    /// New rules come; the report of the detector that reads by them.
    fn renew(&self) -> Arc<DetectorReport> {
        let newer = detector(&self.wiring);
        let report = Arc::clone(newer.report());
        self.renewer.send(newer);
        report
    }

    /// Shows crop `crop` for `seconds`, each ending with the video thread's statistics.
    fn show(&mut self, crop: usize, seconds: i64) {
        for _ in 0..seconds {
            for n in self.frame..self.frame + 60 {
                self.detecting.on_frame(&crop, frame_at(n));
            }
            self.frame += 60;
            self.detecting.publish(frame_at(self.frame));
        }
    }

    fn is_at_work(&self, report: &Arc<DetectorReport>) -> bool {
        self.detecting.at_work.as_ref().is_some_and(|own| Arc::ptr_eq(own.report(), report))
    }

    /// The kills told since the last look.
    fn kills(&self) -> usize {
        detected(&self.links.events).len()
    }
}

#[test]
fn new_rules_take_over_between_two_kills_and_each_is_told_once() {
    let mut screen = Screen::new(true);
    screen.show(ELIMINATED, 1);
    let newer = screen.renew();
    screen.show(ELIMINATED, 1);
    assert!(!screen.is_at_work(&newer), "the banner stands");
    assert_eq!(screen.kills(), 1);
    screen.show(NOISE, 3);
    assert!(screen.is_at_work(&newer));
    assert_eq!(screen.kills(), 0, "the banner of before is not told again");
    screen.show(ELIMINATED, 2);
    assert_eq!(screen.kills(), 1);
    assert_eq!(screen.renewer.done.try_iter().count(), 1, "the old one goes back");
}

/// A banner that never goes, as a profile reads it that takes something else for one.
#[test]
fn new_rules_take_over_after_a_minute_from_a_detector_that_never_rests() {
    let mut screen = Screen::new(true);
    screen.show(ELIMINATED, 1);
    let newer = screen.renew();
    // The first second takes them in; the minute counts from there.
    screen.show(ELIMINATED, 60);
    assert!(!screen.is_at_work(&newer));
    screen.show(ELIMINATED, 1);
    assert!(screen.is_at_work(&newer));
}

#[test]
fn new_rules_take_over_at_once_where_nothing_is_read() {
    let mut none = Screen::new(false);
    let first = none.renew();
    none.show(NOISE, 1);
    assert!(none.is_at_work(&first), "the add-on was switched on while the game runs");
    none.show(ELIMINATED, 1);
    assert_eq!(none.kills(), 1);

    let mut off = Screen::new(true);
    off.show(ELIMINATED, 1);
    off.links.switch.on.store(false, Ordering::Relaxed);
    let newer = off.renew();
    off.show(ELIMINATED, 1);
    assert!(off.is_at_work(&newer), "the user switched the game's auto clips off");
}

/// Two updates in a row, and the control thread takes nothing back for a while.
#[test]
fn the_newest_rules_count_and_the_video_thread_allocates_and_drops_nothing() {
    let mut screen = Screen::new(true);
    screen.show(ELIMINATED, 1);
    let (unused, newest) = (screen.renew(), screen.renew());
    let ((), first) = count_allocations(|| screen.show(ELIMINATED, 1));
    screen.renewer.to.flush();
    let ((), second) = count_allocations(|| screen.show(NOISE, 4));
    assert_eq!((first, second), (0, 0));
    assert!(screen.is_at_work(&newest) && screen.detecting.left.is_some(), "its place is taken");
    let mut back: Vec<_> = screen.renewer.done.try_iter().collect();
    screen.show(NOISE, 1);
    back.extend(screen.renewer.done.try_iter());
    assert_eq!(back.len(), 2, "both come back to be dropped");
    assert!(Arc::ptr_eq(back[0].report(), &unused), "it never read a pass");
}

/// While new rules wait, the status is the one of the detector at work, also when that has stopped.
#[test]
fn a_detector_with_new_rules_counts_in_the_status_from_its_first_pass_on() {
    let at = |secs| Timestamp::default() + TimeSpan::from_secs(secs);
    let [old, unused, newer] = [(); 3].map(|()| Arc::new(DetectorReport::default()));
    let mut watch = DetectorWatch::running(Arc::clone(&old));
    old.ticked();
    assert_eq!(watch.look(at(1)), Ok(Some(at(1))));
    watch.renewed(unused);
    watch.renewed(Arc::clone(&newer));
    old.ticked();
    assert_eq!(watch.look(at(2)), Ok(Some(at(2))));
    old.stop("lost".to_owned());
    assert_eq!(watch.look(at(3)), Err("lost"));
    newer.ticked();
    assert_eq!(watch.look(at(4)), Ok(Some(at(4))));
    assert_eq!(watch.look(at(5)), Ok(Some(at(4))));

    let mut failed = DetectorWatch::failed("no pass".to_owned());
    failed.renewed(newer);
    assert_eq!(failed.look(at(6)), Ok(Some(at(6))), "one that did not open has nothing to go on");
}
