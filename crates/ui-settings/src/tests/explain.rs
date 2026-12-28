//! The info mark beside every setting's label (`crate::ui::table::explain`), and the entries of the lists
//! that say "Suggested" (small files, the same on every PC) and "Recommended" (for this PC). With
//! `BSP_SHOTS` set the pages are shot in each language and both palettes.

use bsp_model::settings::{RateControl, Settings, Theme};
use bsp_model::units::Bitrate;
use egui::accesskit::Role;
use egui::{Vec2, ViewportId, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_base::platform::Machine;
use ui_theme::test_support::{clip_check, shots};

use super::Settle as _;
use super::own::open_tab;
use super::{Scratch, State, harness, press, rect_of, settle, show_page, shows};
use crate::Page;
use crate::page::encoder::recommended::Advice;
use crate::ui::table::{self, RowId};

/// A window every row of a page stands in.
const TALL: Vec2 = vec2(1212.0, 1900.0);
/// The page beside the sidebar in the app's smallest window.
const NARROW: Vec2 = vec2(508.0, 2600.0);

/// The rows that say all of it themselves: a language, a button that opens or copies something, a
/// key of the app that cannot be changed.
const fn speaks_for_itself(row: RowId) -> bool {
    matches!(
        row,
        RowId::Language
            | RowId::SetUp
            | RowId::OpenFolder
            | RowId::OverlayEdit
            | RowId::FixedKey(_)
            | RowId::OwnLicence
            | RowId::ThirdParty
            | RowId::Translation(_)
            | RowId::LogFiles
            | RowId::SettingsFile
            | RowId::Activity
    )
}

fn has_mark(harness: &Harness<'_, State>, label: &str) -> bool {
    let name = format!("What is this: {label}");
    harness.query_by_role_and_label(Role::Button, &name).is_some()
}

#[test]
fn every_setting_has_an_info_mark_beside_its_label() {
    let scratch = Scratch::new("explain-all");
    let mut harness = harness(&scratch, Settings::default(), TALL);
    for page in [Page::Recording, Page::Audio, Page::Keys, Page::Storage, Page::General] {
        show_page(&mut harness, page);
        let page = harness.state().page();
        let rows = table::groups_of(harness.state().which).flat_map(|group| group.rows);
        for row in rows.filter(|row| table::shows(page, row)) {
            let label = row.label.text(page);
            assert_eq!(has_mark(&harness, &label), !speaks_for_itself(row.id), "{label}");
        }
    }
    let marks = |harness: &Harness<'_, State>, labels: &[&str]| {
        for label in labels {
            assert!(has_mark(harness, label), "{label}");
        }
    };
    show_page(&mut harness, Page::Export);
    press(&mut harness, Role::Button, "More");
    harness.run_settled();
    marks(&harness, &["Limit", "Fits in", "Picture", "Frame rate", "Codec", "Sound"]);
    marks(&harness, &["Sound quality", "Input overlay", "Exports folder", "Open the folder"]);
    open_tab(&mut harness, "Counter-Strike 2", "Recording");
    marks(&harness, &["Codec", "Clip length", "Own look for this game"]);
    press(&mut harness, Role::Tab, "Auto clips");
    harness.run_settled();
    marks(&harness, &["Join targets within", "Wait after the last"]);
    marks(&harness, &["Pause between clips", "Auto clips per day"]);
}

/// The marks of the open list: each entry with its word at the right end.
fn entries(harness: &Harness<'_, State>) -> Vec<(String, Option<String>)> {
    let items = harness.query_all_by_role(Role::MenuItemCheckBox);
    let said = |node: egui_kittest::Node<'_>| {
        let node = node.accesskit_node();
        (node.label().unwrap_or_default(), node.description())
    };
    items.map(said).filter(|(_, mark)| mark.is_some()).collect()
}

fn on_screen(harness: &mut Harness<'_, State>, size: Vec2) {
    let window = harness.input_mut().viewports.entry(ViewportId::ROOT).or_default();
    window.monitor_size = Some(size);
    window.native_pixels_per_point = Some(1.0);
    harness.run_settled();
}

/// egui says the monitor's size in points, which the display scale and the app's own zoom divide.
#[test]
fn the_screen_is_the_monitors_own_pixels_at_any_scale_and_zoom() {
    let scratch = Scratch::new("explain-zoom");
    let mut harness = harness(&scratch, Settings::default(), TALL);
    for (scale, zoom) in [(1.0, 1.0), (1.25, 1.1), (1.5, 0.9)] {
        harness.ctx.set_zoom_factor(zoom);
        let window = harness.input_mut().viewports.entry(ViewportId::ROOT).or_default();
        window.native_pixels_per_point = Some(scale);
        window.monitor_size = Some(vec2(2560.0, 1440.0) / (scale * zoom));
        harness.run_settled();
        let screen = harness.state().page().screen();
        assert_eq!((screen.width, screen.height), (2560, 1440), "{scale} x {zoom}");
    }
}

/// 1080p at 60 FPS stays the suggestion for small files whatever the screen shows; what is
/// recommended follows the screen.
#[test]
fn the_suggested_picture_is_the_same_on_every_screen_and_the_recommended_one_follows_it() {
    let scratch = Scratch::new("explain-marks");
    let mut harness = harness(&scratch, Settings::default(), TALL);
    let marked = |entry: &str, mark: &str| (entry.to_owned(), Some(mark.to_owned()));
    for (screen, recommended) in [
        (vec2(1920.0, 1080.0), "Same as the game"),
        (vec2(2560.0, 1440.0), "Same as the game"),
        (vec2(3840.0, 2160.0), "1440p"),
    ] {
        on_screen(&mut harness, screen);
        press(&mut harness, Role::ComboBox, "Resolution");
        harness.run_settled();
        let mut said = entries(&harness);
        said.sort();
        let mut wanted = [marked("1080p", "Suggested"), marked(recommended, "Recommended")];
        wanted.sort();
        assert_eq!(said, wanted, "{screen}");
        shots::save(&mut harness, &format!("explain-list-{}", screen.y)).unwrap();
        press(&mut harness, Role::ComboBox, "Resolution");
        harness.run_settled();
        assert!(shows(&harness, "60: suggested and recommended."));
    }
    settle(&mut harness);
    assert_eq!(harness.state().page().settings(), &Settings::default(), "looking changes nothing");
}

#[test]
fn the_quality_says_both_bitrates() {
    let scratch = Scratch::new("explain-rates");
    let mut harness = harness(&scratch, Settings::default(), TALL);
    on_screen(&mut harness, vec2(3840.0, 2160.0));
    press(&mut harness, Role::Button, "What is this: Quality");
    harness.run_settled();
    for said in ["15\u{a0}Mbps at 1080p and 60 FPS", "25\u{a0}Mbps at 1440p and 60 FPS"] {
        assert!(harness.query_by_label_contains(said).is_some(), "{said}");
    }
}

/// The mark stands beside the label, and neither resting on it nor its words move anything.
#[test]
fn nothing_moves_when_the_words_show() {
    for size in [TALL, NARROW] {
        let scratch = Scratch::new("explain-still");
        let mut harness = harness(&scratch, Settings::default(), size);
        let mark = |harness: &Harness<'_, State>| {
            rect_of(harness, Role::Button, "What is this: Resolution")
        };
        let places = |harness: &Harness<'_, State>| {
            let list = |name| rect_of(harness, Role::ComboBox, name);
            (mark(harness), list("Resolution"), list("Quality"), list("Codec"))
        };
        let before = places(&harness);
        assert!(before.0.right() <= before.1.left(), "beside the label: {before:?}");
        harness.hover_at(before.0.center());
        harness.run_settled();
        assert_eq!(places(&harness), before);
        press(&mut harness, Role::Button, "What is this: Resolution");
        harness.run_settled();
        assert!(harness.query_by_label_contains("How large the picture is.").is_some());
        assert_eq!(places(&harness), before);
        shots::save(&mut harness, &format!("explain-open-{}", size.x)).unwrap();
    }
}

/// Every page in every language, wide and narrow, in both palettes: no label is cut for its mark.
#[test]
fn the_marks_fit_in_every_language() {
    for tag in ["en", "es", "de"] {
        bsp_i18n::set_language(bsp_i18n::Language::of_tag(tag).unwrap());
        for (size, width) in [(TALL, "wide"), (NARROW, "narrow")] {
            let scratch = Scratch::new("explain-fit");
            let mut harness = harness(&scratch, Settings::default(), size);
            for theme in [Theme::Dark, Theme::Light] {
                ui_theme::theme::activate(&harness.ctx, theme);
                let palette = if theme == Theme::Light { "light" } else { "dark" };
                for page in [
                    Page::Recording,
                    Page::Audio,
                    Page::Keys,
                    Page::Storage,
                    Page::Export,
                    Page::General,
                ] {
                    show_page(&mut harness, page);
                    let found = clip_check::inspect_with_elisions(&mut harness);
                    assert!(found.is_empty(), "{page:?} {tag} {width}: {found:#?}");
                    let name = format!("explain-{page:?}-{tag}-{width}-{palette}");
                    shots::save(&mut harness, &name).unwrap();
                }
            }
        }
    }
}

/// Where Windows told the RAM, "Keep it in" names the place that suits this PC.
#[test]
fn the_buffers_place_is_recommended_by_the_ram() {
    for (gib, hint) in [(64_u64, "Recommended: RAM."), (16, "Recommended for this PC.")] {
        let scratch = Scratch::new("explain-ram");
        let mut settings = Settings::default();
        settings.recording.rate_control = RateControl::Bitrate(Bitrate::from_mbps(25));
        let mut harness = harness(&scratch, settings, TALL);
        let machine = Machine { memory: Some(gib << 30), ..Default::default() };
        harness.state_mut().page_mut().advice = Advice::new(machine);
        harness.run_settled();
        assert!(shows(&harness, hint), "{gib} GB");
    }
}
