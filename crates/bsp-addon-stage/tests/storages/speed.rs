//! Walkthrough of the speed test's row (`kit_storage::speed`) at a 1280 px window in both palettes,
//! each state shot as `s3-speed-<state>-<palette>` with `BSP_SHOTS` set.

use std::time::Duration;

use backspin_contract::storage::{Found, Speed, SpeedTest, StorageOp, StorageState};
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui::{ViewportId, vec2};
use egui_kittest::kittest::{NodeT as _, Queryable as _};

use crate::bench::{AT, Page, click, goes, painted};
use crate::s3::{page_of, set_up, shot};

const TICK: Duration = Duration::from_secs(1);
const TESTING: &str = "Testing…";
const TESTED: &str = "Tested";

/// How long the page waits before it asks for its next frame.
fn next_frame(page: &Page) -> Duration {
    let root = page.output().viewport_output.get(&ViewportId::ROOT);
    root.map_or(Duration::MAX, |own| own.repaint_delay)
}

/// Regression: the test speed button gave no feedback. The click shows "Testing…" disabled in the
/// same pass and a second click asks nothing; a wait says what holds it; the test says its upload
/// rate and the seconds left, a frame each time it tells them; the result shows with its time and a
/// "Tested" moment that fades; a failure says why and offers "Try again", which asks again.
#[test]
fn the_speed_test_reads_from_the_click_to_its_result() {
    for (theme, name) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
        let width = 1280.0 - ui_theme::theme::tokens::SIDEBAR_WIDTH;
        let own = set_up();
        let speed = own.state.speed.clone();
        let state = |speed: Speed| StorageState { speed, ..own.state.clone() };
        let mut page = page_of(&own, theme, vec2(width, 1100.0));
        assert!(next_frame(&page) > TICK, "{name}: at rest the page asks for no frames");
        click(&mut page, "Test speed", None);
        assert_eq!(page.state().asked(), [StorageOp::Measure], "{name}");
        // The state has not moved yet: the click alone shows the running test.
        let button = page.get_by_label(TESTING);
        assert!(button.accesskit_node().is_disabled(), "{name}: one test at a time");
        button.click();
        page.run();
        assert!(page.state().asked().is_empty(), "{name}: a second click starts nothing");
        page.get_by_label("Starting the speed test…");
        shot(&mut page, &format!("speed-starting-{name}"));

        let waits = SpeedTest::Held("a game is running.".to_owned());
        let speed = Speed { asks: 1, test: Some(waits), ..speed };
        goes(&mut page, state(speed.clone()));
        page.get_by_label("Waiting: a game is running.");
        assert!(page.get_by_label(TESTING).accesskit_node().is_disabled());
        shot(&mut page, &format!("speed-waiting-{name}"));

        let test = Some(SpeedTest::Uploading { left: 6, rate: Some(84_000_000) });
        goes(&mut page, state(Speed { test, ..speed.clone() }));
        page.get_by_label("Testing upload speed… 84 Mbit/s, 6 s left");
        assert!(next_frame(&page) > TICK, "{name}: the next second is told, nobody asks for it");
        shot(&mut page, &format!("speed-uploading-{name}"));

        let found = Some(Found { at: AT, upload: 121_000_000 });
        let speed = Speed { found, test: None, done: 1, ..speed };
        goes(&mut page, state(speed.clone()));
        page.get_by_label(TESTED);
        assert!(
            !page.get_by_label("Test speed").accesskit_node().is_disabled(),
            "{name}: ready again"
        );
        assert!(painted(&page, "121 Mbit/s to your bucket"), "{name}");
        assert!(painted(&page, "today 21:30"), "{name}: when, in local time");
        assert!(next_frame(&page) > TICK, "{name}: the moment waits for its fade, no frames");
        shot(&mut page, &format!("speed-done-{name}"));
        let now = page.ctx.input(|input| input.time);
        page.input_mut().time = Some(now + 2.5);
        page.step();
        assert!(page.query_by_label(TESTED).is_none(), "{name}: the moment is over");

        let failed = "Could not reach the bucket: the connection timed out.".to_owned();
        goes(&mut page, state(Speed { failed, ..speed }));
        page.get_by_label(
            "The speed test failed: Could not reach the bucket: the connection timed out.",
        );
        assert!(page.query_by_label(TESTED).is_none());
        shot(&mut page, &format!("speed-failed-{name}"));
        click(&mut page, "Try again", Some(Role::Button));
        assert_eq!(page.state().asked(), [StorageOp::Measure], "{name}");
        assert!(page.get_by_label(TESTING).accesskit_node().is_disabled());
    }
}
