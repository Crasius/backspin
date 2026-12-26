//! The view's end of the section in the tests (`Attached`): what a wake means.

use std::sync::mpsc;

use bsp_addon::section;

use super::{Attached, Hosted, Transport as _};
use crate::app::addons::platform::random_token;

/// Regression: the wake of a frame-in that an earlier read already took is no "nothing came".
/// The view reads the newest frame-in, so the event of the one before it can still be set; the
/// next wait then wakes at once and finds nothing new. It has to go on waiting for the frame-in
/// that follows, since the walkthroughs' view ends on `None`, which only the app's close brings.
#[test]
fn a_wake_without_a_new_frame_in_waits_for_the_next_one() {
    let token = random_token().unwrap();
    let mut hosted = Hosted::create(&token, || ()).unwrap();
    let mut attached = Attached::open(&token).unwrap();
    let mut frame = Vec::new();

    hosted.send(b"first");
    let first = attached.next_frame(0, &mut frame).expect("the first frame-in");
    assert_eq!(frame, b"first");
    // The second frame-in sets the event, and a read takes it without the event's wait, as
    // when it is written between a wake and that wake's read.
    hosted.send(b"second");
    let second = section::read_frame(&attached.mapped, first, &mut frame).expect("the second");
    assert_eq!(frame, b"second");

    // The third frame-in goes out once the reader woke for the second's event and waits again:
    // the case itself, not a time in which it may happen. A reader that took that wake for
    // "nothing came" never says so, and the sender then ends without sending.
    let (told, woke_for_nothing) = mpsc::channel();
    attached.tell_wakes_for_nothing(told);
    let sender = std::thread::spawn(move || {
        if woke_for_nothing.recv().is_ok() {
            hosted.send(b"third");
        }
        hosted
    });
    let third = attached.next_frame(second, &mut frame);
    assert!(third.is_some_and(|number| number > second), "{third:?}");
    assert_eq!(frame, b"third");
    drop(sender.join().unwrap());
    assert_eq!(attached.next_frame(third.unwrap(), &mut frame), None, "the app closed the view");
}
