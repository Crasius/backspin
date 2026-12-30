//! What a window pays for giving its device back: how long after it is asked to come back its page is
//! there again, on this PC's card. `super::super::life::GRACE` follows from it.

use std::sync::atomic::Ordering;

use bsp_model::time::QpcClock;

use super::*;
use crate::window::make::IS_MEASURED;

#[test]
#[ignore = "measure: how long a window that gave its device back stands without its page"]
fn a_window_comes_back_with_a_new_device() {
    IS_MEASURED.store(true, Ordering::Relaxed);
    let rig = Rig::open();
    let watch = QpcClock;
    let mut runs = Vec::new();
    for is_given_back in [false, true].repeat(8) {
        // Neither the display's rhythm nor that of a window nobody sees holds a pass back.
        rig.clock.advance(TimeSpan::from_secs(1));
        rig.window.minimize();
        let starts = rig.until(|pass| pass.is_minimized).starts;
        rig.clock.advance(if is_given_back { GRACE } else { TimeSpan::from_secs(1) });
        if is_given_back {
            rig.ctx.request_repaint();
            rig.until(|pass| pass.starts > starts);
        }
        let asked = watch.now();
        rig.window.restore();
        rig.until(|pass| pass.page.is_some());
        let drawn = watch.now() - asked;
        // The window's thread hears this one after it showed that frame.
        let (done, shown) = channel();
        rig.meddle(move |_open| done.send(()).expect("the test waits"));
        shown.recv().expect("the window runs");
        runs.push((is_given_back, drawn, watch.now() - asked));
    }
    for (is_given_back, drawn, shown) in runs {
        let [drawn, shown] = [drawn, shown].map(|span| span.as_secs_f64() * 1000.0);
        println!("given back: {is_given_back:5}  drawn {drawn:6.1} ms  shown {shown:6.1} ms");
    }
    rig.close();
}
