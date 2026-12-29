//! Every widget of the crate on one page, for the checks that span them: idle frames ask for no
//! repaint (RS-PERF-03), focus rings show for the keyboard only, nothing is cut or overlaps in
//! either palette at the audited window sizes, and every node has a name (the per-frame
//! accessibility check runs on every pass). With `BSP_SHOTS` set it is also written as the widget
//! sheet (`test_support::shots`).

use bsp_model::settings::{Hotkey, Modifiers, Theme};
use bsp_model::time::TimeSpan;
use egui::{Color32, Id, Key, Margin, ScrollArea};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use ui_theme::test_support::{self, clip_audit, clip_check, shots};
use ui_theme::theme::icons;
use ui_theme::theme::tokens::{self, TypeRole};

use crate::controls::buttons::{self, Button};
use crate::controls::chips::{self, TagGround, Tone};
use crate::controls::dropdown::{self, Look};
use crate::controls::field::{self, SearchLook};
use crate::controls::filmstrip::{Strip, Tick};
use crate::controls::{keys, slider, stepper, tabs, toggles};
use crate::feedback::refresh_status::{self, Refresh};
use crate::feedback::status_line::{Dot, StatusLine};
use crate::layout::panel;
use crate::markers::{self, Mark};
use crate::{elide, focus, layout, time_text};

const PATH: &str = r"D:\Clips\Counter-Strike 2\2026-11-06 21-14-03 clutch.mp4";
const NAME: &str = "Counter-Strike 2 - Premier - Ancient - 13:11 overtime clutch with a long name";

#[expect(clippy::struct_excessive_bools, reason = "one flag per on/off widget on the page")]
struct Page {
    tab: usize,
    mode: usize,
    row_mode: usize,
    games: [bool; 3],
    codec: usize,
    is_checked: bool,
    is_on: bool,
    is_compact_on: bool,
    is_favourite: bool,
    is_chip_on: bool,
    volume: f32,
    game_volume: f32,
    hotkey: Option<Hotkey>,
    name: String,
    query: String,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            tab: 0,
            mode: 0,
            row_mode: 1,
            games: [true, false, true],
            codec: 0,
            is_checked: true,
            is_on: true,
            is_compact_on: false,
            is_favourite: false,
            is_chip_on: false,
            volume: 80.0,
            game_volume: 0.7,
            hotkey: Some(Hotkey::key(Modifiers::ALT, 0x79)),
            name: "Triple on B site".to_owned(),
            query: String::new(),
        }
    }
}

fn page(ui: &mut egui::Ui, page: &mut Page) {
    panel::page_head(ui, |ui| {
        let title = TypeRole::Heading.font();
        ui.label(egui::RichText::new("Backspin").font(title));
        field::search_field(
            ui,
            &mut page.query,
            ("Search clips or tags", SearchLook::Header),
            300.0,
        );
        dropdown::header_dropdown(ui, "All games", "Game");
        dropdown::header_dropdown(ui, "All tags", "Tag");
        dropdown::head_button(ui, icons::GEAR, ("Settings", "Settings (Ctrl+,)"));
    });
    let margin = layout::scroll::with_gutter(Margin::same(16));
    let area = ScrollArea::vertical().id_salt("gallery").auto_shrink(false);
    area.content_margin(margin).show(ui, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(tokens::SPACE_M, tokens::SPACE_M);
        controls(ui, page);
        choices(ui, page);
        inputs(ui, page);
        panels(ui, page);
        frame_parts(ui);
    });
}

fn controls(ui: &mut egui::Ui, page: &mut Page) {
    ui.horizontal_wrapped(|ui| {
        Button::primary("Save clip").with_icon(icons::FLOPPY_DISK).bar().show(ui);
        Button::secondary("Open folder").show(ui);
        Button::secondary("Trim").with_icon(icons::SCISSORS).key_hint("T").show(ui);
        Button::danger("Delete clip").show(ui);
        Button::subtle("Rename").show(ui);
        Button::icon(icons::GEAR, "More settings").show(ui);
        buttons::toggle(ui, (icons::MICROPHONE_SLASH, icons::MICROPHONE), page.is_on, "Microphone");
        chips::key_hint(ui, "Ctrl+C");
    });
}

fn choices(ui: &mut egui::Ui, page: &mut Page) {
    ui.horizontal_wrapped(|ui| {
        tabs::tabs(ui, Id::unique("gallery tabs"), &["Clips", "Recordings"], &mut page.tab);
        tabs::segmented(ui, tabs::Segments::Toolbar, &["Grid", "List"], &mut page.mode);
        tabs::segmented(ui, tabs::Segments::Row, &["30", "60", "120"], &mut page.row_mode);
        tabs::segmented_multi(ui, &["Kills", "Headshots", "Clutches"], &mut page.games);
    });
    ui.horizontal_wrapped(|ui| {
        toggles::checkbox(ui, &mut page.is_checked, "Save kills");
        toggles::switch(ui, &mut page.is_on, "Replay buffer");
        toggles::switch_compact(ui, &mut page.is_compact_on, "Keep game audio");
        toggles::switch_disabled(ui, true, "Video track");
        toggles::star(ui, &mut page.is_favourite);
    });
    ui.horizontal_wrapped(|ui| {
        chips::filter_chip(ui, "Headshots", &mut page.is_chip_on);
        chips::tag_chip(ui, "ace", TagGround::Field);
        chips::tag_chip(ui, "ranked", TagGround::Panel);
        chips::suggestion_chip(ui, "clutch");
        chips::add_chip(ui, "tag");
        chips::badge(ui, "Recording", Tone::Error);
        chips::count_badge(ui, 3, "new clips");
        chips::copy_chip(ui, "Path", PATH, 240.0);
    });
}

fn inputs(ui: &mut egui::Ui, page: &mut Page) {
    ui.horizontal_wrapped(|ui| {
        field::text_field(
            ui,
            &mut page.name,
            ("Name", "Clip name"),
            egui::vec2(320.0, ui_theme::theme::tokens::FIELD_HEIGHT),
        );
        let codecs = ["AV1", "H.264", "HEVC"];
        dropdown::choose(ui, Look::PANEL, &codecs, &mut page.codec, "Codec");
        stepper::stepper(
            ui,
            "0:12.40",
            ("Start one frame earlier", "Start one frame later"),
            180.0,
        );
        stepper::read_only(ui, "0:28.70", 180.0);
    });
    ui.horizontal_wrapped(|ui| {
        if let Some(hotkey) = page.hotkey {
            keys::key_cap(ui, hotkey);
        }
        keys::fixed_cap(ui, "Esc");
        if let (_, keys::Capture::Changed(hotkey)) =
            keys::key_capture(ui, page.hotkey, "Save clip hotkey")
        {
            page.hotkey = hotkey;
        }
    });
    ui.horizontal_wrapped(|ui| {
        slider::slider(ui, &mut page.volume, (0.0..=100.0, 5.0), "Game volume", |value| {
            format!("{value:.0}\u{a0}%")
        });
        slider::volume(ui, &mut page.game_volume, "Player volume");
        slider::level_bar(ui, 0.6, 120.0, "Microphone level");
        slider::progress_bar(ui, Some(0.4), 200.0, "Export");
    });
    ui.horizontal(|ui| {
        time_text::show(ui, &time_text::clock(TimeSpan::from_secs(83)), Color32::GRAY);
        refresh_status::refresh_status(ui, Refresh::Idle, 200.0);
        elide::label(ui, NAME, TypeRole::Body, Color32::GRAY);
    });
}

fn panels(ui: &mut egui::Ui, page: &mut Page) {
    panel::group_title(ui, "Capture");
    panel::card(ui, Some("Replay buffer"), |ui, rows| {
        rows.setting(ui, ("Keep the replay buffer", Some("The last 2:00 stay in memory")), |ui| {
            toggles::switch(ui, &mut page.is_compact_on, "Keep the replay buffer");
        });
        rows.setting(ui, ("Encoder", None), |ui| {
            dropdown::panel_dropdown(ui, "AV1 (NVENC)", "Encoder", tokens::PANEL_DROPDOWN_WIDTH);
        });
    });
    panel::detail_row(ui, "Duration", "0:42");
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), tokens::FILMSTRIP_HEIGHT + 2.0 * tokens::HANDLE_OVERHANG),
        egui::Sense::hover(),
    );
    let strip = rect.shrink2(egui::vec2(tokens::HANDLE_WIDTH, tokens::HANDLE_OVERHANG));
    let shown = Strip {
        frames: &[],
        frame_aspect: 16.0 / 9.0,
        viewer: false,
        ticks: &[
            Tick::of(0.31, Mark::Diamond),
            Tick::of(0.47, Mark::RingWithDot),
            Tick::of(0.66, Mark::Square),
        ],
        kept: Some((0.2, 0.8)),
        playhead: Some(0.42),
        hover: Some(0.55),
        look: crate::controls::filmstrip::Look::Panel,
    };
    shown.paint(ui.painter(), strip, &ui_theme::theme::palette(ui.ctx()));
}

/// The recorder's status line in each of its dots side by side, and every event marker at the
/// painter's sizes: the sheet fits 1440 by 932 without a scroll.
fn frame_parts(ui: &mut egui::Ui) {
    let lines = [
        StatusLine::plain("Recording ready", Dot::Live),
        StatusLine {
            lead: "THE FINALS".to_owned(),
            rest: ", keeping the last 2:00".to_owned(),
            short: None,
            dot: Dot::Live,
        },
        StatusLine::plain("Waiting for a game", Dot::Quiet),
        StatusLine::plain("Capture shows a black picture", Dot::Warning),
        StatusLine::plain("Recorder not running", Dot::Error),
    ];
    ui.horizontal_wrapped(|ui| {
        for line in lines {
            let (rect, _) =
                ui.allocate_exact_size(egui::vec2(line.width(ui), 28.0), egui::Sense::hover());
            line.show(ui, rect);
        }
    });
    let palette = ui_theme::theme::palette(ui.ctx());
    let sizes = [markers::SIZE_MIN, 9.0, 11.0, markers::SIZE_MAX];
    let slot = markers::SIZE_MAX + 8.0;
    let width =
        slot * f32::from(u8::try_from(markers::SHAPED.len() * sizes.len()).unwrap_or(u8::MAX));
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, slot), egui::Sense::hover());
    let mut x = rect.left() + slot / 2.0;
    for size in sizes {
        for marker in markers::SHAPED {
            let center = egui::pos2(x, rect.center().y);
            markers::paint(ui.painter(), center, size, marker, markers::color(marker, &palette));
            x += slot;
        }
    }
}

fn harness(theme: Theme, size: egui::Vec2) -> Harness<'static, Page> {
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
        .build_ui_state(page, Page::default())
}

#[test]
fn idle_frames_ask_for_no_repaint() {
    for theme in [Theme::Dark, Theme::Light] {
        let mut harness = harness(theme, egui::vec2(960.0, 640.0));
        harness.run();
        harness.run_steps(3);
        let asked = test_support::repaint_sources(&harness.ctx);
        assert!(asked.is_empty(), "{theme:?}: an idle frame asked for a repaint from {asked:?}");
    }
}

#[test]
fn focus_rings_show_for_the_keyboard_only() {
    let mut harness = harness(Theme::Dark, egui::vec2(960.0, 640.0));
    harness.run();
    harness.key_press(Key::Tab);
    harness.run();
    let focused = harness.ctx.memory(egui::Memory::focused);
    assert!(focused.is_some(), "Tab focuses the first control");
    assert_eq!(focus::drawn_ring(&harness.ctx), focused, "the keyboard shows the ring");
    harness.get_by_label("Open folder").click();
    harness.run();
    assert!(!focus::is_visible(&harness.ctx), "a pointer press leaves keyboard navigation");
    assert_eq!(focus::drawn_ring(&harness.ctx), None, "no ring after a click");
}

#[test]
fn nothing_is_cut_or_overlaps_in_either_palette() {
    for theme in [Theme::Dark, Theme::Light] {
        let mut harness = harness(theme, egui::vec2(960.0, 640.0));
        harness.run();
        let found = clip_audit::audit(&mut harness, "gallery", &clip_audit::WINDOWS);
        assert!(found.is_empty(), "{theme:?}: {found:#?}");
        let untold = clip_check::untold_elisions(&mut harness);
        assert!(untold.is_empty(), "{theme:?}: {untold:#?}");
    }
}

/// Every icon at 16, 20 and 24 px with its name, for a look by eye.
fn icon_sheet(ui: &mut egui::Ui) {
    const COLUMNS: u8 = 22;
    const CELL: f32 = 64.0;
    let palette = ui_theme::theme::palette(ui.ctx());
    let label = TypeRole::Small.font();
    for size in [16.0, 20.0, 24.0] {
        ui.label(egui::RichText::new(format!("{size} px")).font(TypeRole::Group.font()));
        for row in icons::ALL.chunks(usize::from(COLUMNS)) {
            let room = egui::vec2(CELL * f32::from(COLUMNS), size + 22.0);
            let (rect, _) = ui.allocate_exact_size(room, egui::Sense::hover());
            let mut left = rect.left();
            for icon in row {
                let center = egui::pos2(left + CELL / 2.0, rect.top() + size / 2.0);
                icons::paint(ui.painter(), *icon, center, size, palette.text_primary);
                let ink = palette.text_secondary;
                let name = ui_theme::text::line(ui, icon.name(), label.clone(), ink, CELL - 4.0);
                let at = egui::pos2(left + (CELL - name.size().x) / 2.0, rect.top() + size + 4.0);
                ui.painter().galley(at, name, ink);
                left += CELL;
            }
        }
    }
}

/// The icon sheet in both palettes and at twice the pixels, written only with `BSP_SHOTS` set.
#[test]
#[ignore = "shots: only writes its shots with BSP_SHOTS set; run with --ignored"]
fn the_icon_sheet_renders_at_every_size() {
    let shots = [
        (Theme::Dark, 1.0, "icons-dark"),
        (Theme::Light, 1.0, "icons-light"),
        (Theme::Dark, 2.0, "icons-dark-2x"),
    ];
    for (theme, scale, name) in shots {
        let egui_theme = match theme {
            Theme::Light => egui::Theme::Light,
            Theme::Dark | Theme::System => egui::Theme::Dark,
        };
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1440.0, 720.0))
            .with_pixels_per_point(scale)
            .with_theme(egui_theme)
            .with_context_setup(move |ctx| {
                test_support::install_with(ctx, theme);
                crate::install(ctx);
            })
            .build_ui(|ui| {
                egui::Frame::new().inner_margin(Margin::same(16)).show(ui, icon_sheet);
            });
        harness.run();
        if let Some(path) = shots::save(&mut harness, name).unwrap() {
            assert!(path.is_file(), "{}", path.display());
        }
    }
}

/// The widget sheet at 1440 by 932 in both palettes, written only with `BSP_SHOTS` set.
#[test]
#[ignore = "shots: only writes its shots with BSP_SHOTS set; run with --ignored"]
fn the_sheet_renders_at_the_boards_size() {
    for (theme, name) in [(Theme::Dark, "gallery-dark"), (Theme::Light, "gallery-light")] {
        let mut harness = harness(theme, egui::vec2(1440.0, 932.0));
        harness.run();
        if let Some(path) = shots::save(&mut harness, name).unwrap() {
            assert!(path.is_file(), "{}", path.display());
        }
    }
}
