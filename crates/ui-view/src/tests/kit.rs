//! The components of the SDK's kit on the app's painter: every one of them is drawn, and with
//! `BSP_SHOTS` set they are pictures.

use backspin::test::TestApp;
use backspin::view::kit::{ALL, Gallery};
use backspin_contract::place::Place;
use backspin_contract::view::Node;
use bsp_model::settings::Theme;
use egui::vec2;
use ui_theme::test_support::shots;

use crate::tests::bench::Bench;

fn page(name: &str) -> Node {
    TestApp::<Gallery>::new().page(name).tree().clone()
}

/// Where the pointer is on those that show something for it.
const POINTED: &[(&str, (f32, f32))] = &[("chart", (300.0, 160.0)), ("bars", (163.0, 200.0))];

fn shoot(name: &str, (theme, look): (Theme, &str), (width, room): (f32, &str)) {
    let mut harness = Bench::harness(page(name), Place::Page, theme, vec2(width, 520.0));
    if let Some(at) = POINTED.iter().find(|own| own.0 == name).map(|own| own.1) {
        harness.hover_at(at.into());
        harness.run();
    }
    shots::save(&mut harness, &format!("kit-{name}-{room}-{look}")).expect("the shot is written");
}

#[test]
fn every_component_is_drawn_wide_and_narrow_in_both_themes() {
    std::thread::scope(|all| {
        for theme in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
            for room in [(620.0, "wide"), (330.0, "narrow")] {
                all.spawn(move || ALL.iter().for_each(|(name, _)| shoot(name, theme, room)));
            }
        }
    });
}
