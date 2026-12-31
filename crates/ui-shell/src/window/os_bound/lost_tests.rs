//! The window whose picture the desktop lost (`crate::platform::tree`).

use windows::Win32::UI::WindowsAndMessaging::WM_DISPLAYCHANGE;

use super::*;

/// Regression: the desktop can lose what it shows of a window while the graphics device lives. The window
/// asked for the device alone and stayed empty.
#[test]
fn a_window_the_desktop_lost_gets_another_device_with_the_next_word_of_it() {
    let rig = Rig::open();
    for (round, tell) in [
        |hand: &Hand| hand.paint(),
        |hand: &Hand| hand.post(WM_DISPLAYCHANGE, 32),
        |hand: &Hand| hand.size_inside(hand.inside().map(|side| side + 20)),
    ]
    .iter()
    .enumerate()
    {
        rig.settle();
        rig.take_tree();
        tell(&rig.window);
        // Once with the device and once before the first frame of the next.
        let starts = 2 * (round + 1);
        rig.until(|pass| pass.page.is_some() && pass.starts == starts && pass.is_new_picture);
    }
    rig.close();
}
