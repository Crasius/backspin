//! Walkthrough of the speed test's row (`super::speed`) at a 1280 px window in both palettes,
//! each state shot as `s3-speed-<state>-<palette>` with `BSP_SHOTS` set.

use std::time::Duration;

use bsp_cloud::settings::LineMeasurement;
use bsp_model::settings::Theme;
use bsp_model::time::WallTime;
use bsp_model::units::Bitrate;
use egui::accesskit::Role;
use egui::{ViewportId, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::speed::{Run, TESTED, TESTING, TICK, TRY_AGAIN};
use super::tests::{State, click, harness_sized, set_up, shot};
use super::{Ask, words};

/// The test's result: 12 Nov 2026, 21:30 UTC.
const AT: WallTime = WallTime::from_unix_millis(1_794_519_000_000);

/// How long the page waits before it asks for its next frame.
fn next_frame(harness: &Harness<'_, State>) -> Duration {
    harness
        .output()
        .viewport_output
        .get(&ViewportId::ROOT)
        .map_or(Duration::MAX, |v| v.repaint_delay)
}

fn asks(harness: &mut Harness<'_, State>) -> Vec<Ask> {
    std::mem::take(&mut harness.state_mut().2)
}

/// Some painted words of the page hold `part` (the row's hint is painted, not a node).
fn painted(harness: &Harness<'_, State>, part: &str) -> bool {
    harness.output().shapes.iter().any(|clipped| {
        matches!(&clipped.shape, egui::epaint::Shape::Text(text) if text.galley.text().contains(part))
    })
}

/// Regression: the test speed button gave no feedback. The click shows "Testing…" disabled in the
/// same pass and a second click asks nothing; a wait says what holds it; the test says its upload
/// rate and the seconds left, one frame a second; the result shows with its time and a "Tested"
/// moment that fades; a failure says why and offers "Try again", which asks again.
#[test]
fn the_speed_test_reads_from_the_click_to_its_result() {
    for (theme, name) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
        let width = 1280.0 - ui_theme::theme::tokens::SIDEBAR_WIDTH;
        let mut harness = harness_sized(set_up(), theme, vec2(width, 1100.0));
        harness.run();
        assert!(next_frame(&harness) > TICK, "{name}: at rest the page asks for no frames");
        click(&mut harness, "Test speed", None);
        assert!(matches!(asks(&mut harness).as_slice(), [Ask::Measure]), "{name}");
        // The model has not moved yet: the click alone shows the running state.
        assert_eq!(harness.state().1.speed.asks, 0);
        let button = harness.get_by_label(TESTING);
        assert!(button.accesskit_node().is_disabled(), "{name}: one test at a time");
        button.click();
        harness.run();
        assert!(asks(&mut harness).is_empty(), "{name}: a second click starts nothing");
        harness.get_by_label("Starting the speed test…");
        assert_eq!(next_frame(&harness), TICK, "{name}: one frame a second while it runs");
        shot(&mut harness, &format!("speed-starting-{name}"));

        let speed = &mut harness.state_mut().1.speed;
        speed.asks = 1;
        speed.run = Some(Run::Waiting("Waiting: a game is running.".to_owned()));
        harness.run();
        harness.get_by_label("Waiting: a game is running.");
        assert!(harness.get_by_label(TESTING).accesskit_node().is_disabled());
        shot(&mut harness, &format!("speed-waiting-{name}"));

        let rate = Some(Bitrate::from_mbps(84));
        harness.state_mut().1.speed.run = Some(Run::Uploading { left: 6, rate });
        harness.run();
        harness.get_by_label("Testing upload speed… 84 Mbit/s, 6 s left");
        assert_eq!(next_frame(&harness), TICK, "{name}: one frame a second while it runs");
        shot(&mut harness, &format!("speed-uploading-{name}"));

        let model = &mut harness.state_mut().1;
        model.cloud.network.measured = Some(LineMeasurement {
            at: AT,
            interface: 7,
            upload: Bitrate::from_mbps(121),
            download: None,
        });
        model.speed.run = None;
        model.speed.done = 1;
        model.speed.local_now = AT;
        harness.run();
        harness.get_by_label(TESTED);
        assert!(
            !harness.get_by_label("Test speed").accesskit_node().is_disabled(),
            "{name}: ready again"
        );
        assert!(painted(&harness, "121 Mbit/s to your bucket"), "{name}");
        assert!(painted(&harness, "today 21:30"), "{name}: when, in local time");
        assert!(next_frame(&harness) > TICK, "{name}: the moment waits for its fade, no frames");
        shot(&mut harness, &format!("speed-done-{name}"));
        let now = harness.ctx.input(|input| input.time);
        harness.input_mut().time = Some(now + 2.5);
        harness.step();
        assert!(harness.query_by_label(TESTED).is_none(), "{name}: the moment is over");

        let speed = &mut harness.state_mut().1.speed;
        speed.failed = Some("Could not reach the bucket: the connection timed out.".to_owned());
        harness.run();
        harness.get_by_label(
            "The speed test failed: Could not reach the bucket: the connection timed out.",
        );
        assert!(harness.query_by_label(TESTED).is_none());
        shot(&mut harness, &format!("speed-failed-{name}"));
        click(&mut harness, TRY_AGAIN, Some(Role::Button));
        assert!(matches!(asks(&mut harness).as_slice(), [Ask::Measure]), "{name}");
        assert!(harness.get_by_label(TESTING).accesskit_node().is_disabled());
    }
}

#[test]
fn the_words_of_a_running_test_and_its_result() {
    let left = 4;
    let runs = [
        (Run::Starting, "Starting the speed test…"),
        (Run::Uploading { left, rate: None }, "Testing upload speed… 4 s left"),
        (Run::Reading { left }, "Reading a clip back from your bucket… 4 s left"),
    ];
    for (run, said) in runs {
        assert_eq!(words::running(&run), said);
    }
    // Uploads only with 80 % of the line free.
    assert_eq!(words::line(true), "Uploads run only while 80 % of it is free.");
    let mut speed = super::Speed { local_now: AT, ..super::Speed::default() };
    let found =
        LineMeasurement { at: AT, interface: 7, upload: Bitrate::from_mbps(121), download: None };
    let line = words::measured(Some(found), &speed);
    assert_eq!(line, "121 Mbit/s to your bucket; tested today 21:30.");
    speed.offset_minutes = 60;
    let earlier = LineMeasurement { at: WallTime::from_unix_millis(1_794_000_000_000), ..found };
    let line = words::measured(Some(earlier), &speed);
    assert!(line.ends_with("; tested 6 Nov 22:20."), "another day, local time: {line}");
}
