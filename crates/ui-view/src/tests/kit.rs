//! The components of the SDK's kit on the app's painter: every one of them is drawn, and with
//! `BSP_SHOTS` set they are pictures.

use backspin::test::TestApp;
use backspin_contract::place::Place;
use backspin_contract::view::Node;
use bsp_model::settings::Theme;
use egui::vec2;
use gallery::{Alone, CHAPTERS};
use ui_theme::test_support::shots;

use crate::tests::bench::Bench;

fn page(name: &str) -> Node {
    TestApp::<Alone>::new().page(name).tree().clone()
}

/// Where the pointer is on those that show something for it.
const POINTED: &[(&str, (f32, f32))] =
    &[("kit-chart", (300.0, 100.0)), ("kit-bars", (163.0, 100.0))];

fn shoot(name: &str, (theme, look): (Theme, &str), (width, room): (f32, &str)) {
    let mut harness = Bench::harness(page(name), Place::Page, theme, vec2(width, 520.0));
    if let Some(at) = POINTED.iter().find(|own| own.0 == name).map(|own| own.1) {
        harness.hover_at(at.into());
        harness.run();
    }
    shots::save(&harness, &format!("{name}-{room}-{look}")).expect("the shot is written");
}

/// One look at a time, each a test of its own: they are drawn beside each other.
fn draws(theme: (Theme, &str), room: (f32, &str)) {
    let kit = CHAPTERS.iter().find(|own| own.id == "kit").expect("it is a chapter");
    for own in kit.all {
        shoot(&own.id(kit), theme, room);
    }
}

#[test]
fn every_component_is_drawn_wide_and_dark() {
    draws((Theme::Dark, "dark"), (620.0, "wide"));
}

#[test]
fn every_component_is_drawn_wide_and_light() {
    draws((Theme::Light, "light"), (620.0, "wide"));
}

#[test]
fn every_component_is_drawn_narrow_and_dark() {
    draws((Theme::Dark, "dark"), (330.0, "narrow"));
}

#[test]
fn every_component_is_drawn_narrow_and_light() {
    draws((Theme::Light, "light"), (330.0, "narrow"));
}
