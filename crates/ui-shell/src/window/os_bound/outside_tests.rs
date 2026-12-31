//! Another program that closes the app (`crate::platform::second`).

use super::*;

/// Regression: `taskkill` closed the window winit has for its loop, because the app's own lay behind it. The app
/// went on, and what other threads told its loop was lost.
#[test]
fn a_close_from_outside_reaches_the_app_s_window_and_takes_no_other() {
    let rig = Rig::open();
    rig.have(|probe, _ctx| probe.is_held_open = true);
    let all = rig.window.all();
    let is_there: Vec<_> = all.iter().filter(|own| own.is_there()).collect();
    assert_eq!(is_there, [&rig.window], "the only one to pick");
    assert_eq!(all.len(), 2, "the loop has one too");
    for own in &all {
        own.close_at_once();
    }
    assert!(all.iter().all(|own| own.exists()));
    rig.ask();
    rig.until(|pass| pass.is_asked_to_close);
    rig.have(|probe, _ctx| probe.is_held_open = false);
    rig.close();
}
