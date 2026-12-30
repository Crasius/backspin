//! A frame of the wall costs what its view shows, whatever the library holds: counted in the bytes
//! the page's thread asks for, which every list of all clips, days or selected clips shows in.

use egui::{Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, TouchPhase, pos2, vec2};
use egui_kittest::Harness;
use ui_base::platform::heap::asked_by_thread;

use crate::support::{self, App, HeldWrites, Scratch, WINDOW, cards, settle};

/// The bytes the next frame asks for.
fn frame(harness: &mut Harness<'_, App>) -> usize {
    let before = asked_by_thread();
    harness.step();
    asked_by_thread() - before
}

/// The bytes of a frame that scrolls the wall of `count` clips, six a day, and of one that finds it
/// still.
fn frames(name: &str, count: u128, is_selected: bool) -> [usize; 2] {
    let scratch = Scratch::new(name);
    support::write_wall(&scratch.paths(), count, 240);
    let mut harness = support::harness(App::new(&scratch, HeldWrites::open()), WINDOW);
    settle(&mut harness);
    if is_selected {
        harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
        settle(&mut harness);
    }
    // On the scroll area, on no tile.
    harness.hover_at(pos2(6.0, 500.0));
    settle(&mut harness);
    let scroll = |harness: &mut Harness<'_, App>| {
        harness.event(Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0.0, -40.0),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        });
        frame(harness)
    };
    // The first ones make what the later ones use again.
    for _ in 0..4 {
        scroll(&mut harness);
    }
    let before = cards(&harness);
    let scrolled = scroll(&mut harness);
    assert_ne!(cards(&harness), before, "the wall scrolled");
    settle(&mut harness);
    [scrolled, frame(&mut harness)]
}

/// Regression: each frame ranked the clips of every day out of view for the day's big tile, listed
/// the whole order and, with a selection, read every selected clip: at 5,000 clips more than half of
/// what a scrolled frame cost.
#[test]
fn a_frame_costs_the_same_whatever_the_library_holds() {
    for is_selected in [false, true] {
        let few = frames("frame-few", 60, is_selected);
        let many = frames("frame-many", 900, is_selected);
        for (few, many) in few.into_iter().zip(many) {
            assert!(many <= few + few / 10, "{few} bytes at 60 clips, {many} at 900");
        }
    }
}
