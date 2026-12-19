//! The export widgets on their own sheets: the clip's menu with Export's presets open beside it,
//! the Viewer's preset list with its head line, digits and note, and the export card in every
//! state. Each sheet is checked for cut and overlapping words in both palettes; with `BSP_SHOTS`
//! set it is also written as a shot.

use bsp_model::settings::Theme;
use egui::{Event, Modifiers, PointerButton, Rect, Sense, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::{self, clip_check, shots};
use ui_theme::theme::icons;

use crate::controls::buttons::Button;
use crate::controls::menu::{self, Entry, Menu};
use crate::feedback::job_card::{self, tests::board_states};

/// The presets with what a 0:48 clip becomes, with their digits where the list has them.
fn presets(with_digits: bool) -> [Entry<'static>; 5] {
    let preset = |label, (picture, size), digit| {
        let entry = Entry::item(label).columns(picture, size);
        if with_digits { entry.digit(digit) } else { entry }
    };
    [
        preset("Discord", ("720p60", "20 MB"), 1),
        preset("YouTube", ("1440p60", "145 MB"), 2),
        preset("Compact", ("1080p60", "49 MB"), 3),
        Entry::Separator,
        Entry::item("Edit presets\u{2026}"),
    ]
}

fn harness_of<'a>(
    theme: Theme,
    size: egui::Vec2,
    app: impl FnMut(&mut egui::Ui) + 'a,
) -> Harness<'a> {
    let egui_theme = match theme {
        Theme::Light => egui::Theme::Light,
        Theme::Dark | Theme::System => egui::Theme::Dark,
    };
    Harness::builder()
        .with_size(size)
        .with_theme(egui_theme)
        .with_context_setup(move |ctx| {
            test_support::install_with(ctx, theme);
            crate::install(ctx);
        })
        .build_ui(app)
}

/// The library's clip menu at the pointer with Export's presets open beside it (frame 1).
fn library_menu(ui: &mut egui::Ui) {
    let (wall, _) = ui.allocate_exact_size(vec2(1400.0, 900.0), Sense::hover());
    let wall = ui.interact(wall, egui::Id::unique("gallery wall"), Sense::click());
    let library = presets(false);
    let sub = Menu::new(&library);
    let clip = [
        Entry::item("Play").shortcut("Enter"),
        Entry::item("Edit details").shortcut("I"),
        Entry::item("Rename").shortcut("F2"),
        Entry::item("Add tag").shortcut("T"),
        Entry::item("Add to collection\u{2026}").shortcut("C"),
        Entry::Separator,
        Entry::item("Favourite").shortcut("F"),
        Entry::item("Trim"),
        Entry::item("Show in folder"),
        Entry::item("Copy file").shortcut("Ctrl+C"),
        Entry::item("Export").shortcut("X").submenu(&sub),
        Entry::Separator,
        Entry::item("Delete").shortcut("Del").danger(),
    ];
    menu::show(ui, &wall, &Menu::new(&clip));
}

/// The Viewer's Export button with its list below it: head line, digits and note (frame 3).
fn viewer_list(ui: &mut egui::Ui) {
    let at = Rect::from_min_size(pos2(1210.0, 74.0), vec2(110.0, 34.0));
    let button = crate::within(ui, at, |ui| {
        Button::secondary("Export").with_icon(icons::EXPORT).head().show(ui)
    });
    let viewer = presets(true);
    let list = Menu::new(&viewer)
        .head("Whole clip, 0:48", "Game only")
        .note("Re-encodes a copy into the Exports folder.");
    if ui.ctx().cumulative_pass_nr() == 0 {
        menu::open_below(ui, &button);
    }
    menu::show(ui, &button, &list);
}

#[test]
fn the_export_menus_render_in_both_palettes() {
    for (theme, palette) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
        let mut library = harness_of(theme, vec2(1440.0, 932.0), library_menu);
        library.run();
        let at = pos2(380.0, 150.0);
        library.event(Event::PointerMoved(at));
        for pressed in [true, false] {
            let button = PointerButton::Secondary;
            let modifiers = Modifiers::NONE;
            library.event(Event::PointerButton { pos: at, button, pressed, modifiers });
        }
        library.run();
        library.get_by_label("Export").hover();
        library.run();
        assert!(library.query_by_label("Compact").is_some(), "{palette}: the presets stand");
        let mut viewer = harness_of(theme, vec2(1440.0, 600.0), viewer_list);
        viewer.run();
        assert!(viewer.query_by_label("Whole clip, 0:48").is_some(), "{palette}: the head line");
        for (harness, name) in [(&mut library, "library"), (&mut viewer, "viewer")] {
            let found = clip_check::inspect(harness);
            assert!(found.is_empty(), "{name} {palette}: {found:#?}");
            let shot = format!("export-menu-{name}-{palette}");
            if let Some(path) = shots::save(harness, &shot).unwrap() {
                assert!(path.is_file(), "{}", path.display());
            }
        }
    }
}

#[test]
fn every_export_card_renders_in_both_palettes() {
    for (theme, palette) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
        for (index, (state, card)) in board_states().into_iter().enumerate() {
            let free = Rect::from_min_size(pos2(0.0, 0.0), vec2(420.0, 330.0));
            let mut harness = harness_of(theme, free.size(), move |ui| {
                job_card::show(ui.ctx(), &card, free);
            });
            harness.run();
            let found = clip_check::inspect(&mut harness);
            assert!(found.is_empty(), "{state} ({palette}): {found:#?}");
            let shot = format!("export-card-{index}-{palette}");
            if let Some(path) = shots::save(&mut harness, &shot).unwrap() {
                assert!(path.is_file(), "{}", path.display());
            }
        }
    }
}
