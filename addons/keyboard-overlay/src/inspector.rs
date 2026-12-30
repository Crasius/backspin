//! What the app's editor knows of the keyboard: its place, its presets, the caps, and the rows of
//! its inspector.
//!
//! - **Layout**: the set of keys.
//! - **Place**: Size and Gap.
//! - **Depth**: what shows how far a key is pressed ("Shown as": Fill, Edge, Bar), and Percent,
//!   which writes the depth on a part-pressed key. A clip without live press depth says so under
//!   the rows: its caps show full or empty.
//! - **Caps**: the Idle and Pressed switch in the head chooses which of a cap's two states the
//!   six rows set: Key (colour and strength), Outline (colour and width), Corners and Text.
//! - **Glow and font**: Glow (its radius, off at 0, and its colour while it is on), Font and Bold.
//! - **Backdrop**: Kind (None, Solid, Blurred) with the plate's Colour, Opacity, Padding and
//!   Corners while it has one.

use backspin::layer::{
    Control, Layer, LayerChoice, LayerWords, Look, PieceKeys, PieceWords, Pieces, Row, Section,
    Slider, Spot, Swatch,
};
use backspin::prelude::*;

use crate::board;
use crate::look::{CapLook, KeysLook, KeysPreset, Rgb};

/// The keyboard as the app's editor takes it (module doc).
pub fn layer() -> Layer {
    let look = |preset: KeysPreset| Look::of(preset.id(), preset.label(), &preset.look());
    let section =
        |label: &str, rows| Section { label: label.to_owned(), rows, ..Section::default() };
    let gap = length("gap", KeysLook::MAX_GAP);
    Layer {
        spot: Spot { x: 1_700, y: 8_400, height: 407 },
        words: LayerWords {
            look: t!("look").to_owned(),
            customize: t!("customize").to_owned(),
            on_picture: t!("part.keyboard").to_owned(),
            corner: t!("part.size_keyboard").to_owned(),
            sums_up: message!("tray.keys").to_owned(),
            no_keys: t!("no_keys").to_owned(),
            search: t!("search").to_owned(),
        },
        looks: KeysPreset::ALL.map(look).to_vec(),
        sections: vec![
            section(
                t!("keys.layout"),
                vec![Row::new(t!("keys.preset"), Control::Set).named(t!("keys.preset_name"))],
            ),
            section(
                t!("keys.place"),
                vec![
                    Row::new(t!("keys.size"), Control::Size).named(t!("keys.size_name")),
                    Row::new(t!("keys.gap"), gap).named(t!("keys.gap_name")),
                ],
            ),
            section(t!("keys.depth"), depth()),
            Section {
                label: t!("keys.caps").to_owned(),
                states: vec![t!("keys.idle").to_owned(), t!("keys.pressed").to_owned()],
                rows: [cap(0, "idle"), cap(1, "pressed")].concat(),
            },
            section(t!("keys.glow_and_font"), glow_and_font()),
            section(t!("keys.backdrop"), plate()),
        ],
        pieces: Some(Box::new(Pieces {
            all: board::pieces(),
            groups: board::groups(),
            sets: board::sets(),
            set: board::LEFT_HAND.to_owned(),
            words: Box::new(words()),
        })),
        ..Layer::default()
    }
}

/// A length of the look, of tenths of a pixel up to `most`, in whole pixels.
fn length(key: &str, most: u8) -> Slider {
    Slider::new(key, (0.0, f64::from(most / 10)), 1.0).keeps(10.0).shows(1.0, "px")
}

/// An alpha of 255 in percent.
fn strength(key: &str) -> Slider {
    Slider::new(key, (0.0, 100.0), 5.0).keeps(2.55).shows(1.0, "%")
}

/// A row of a few words; in a list where they are long.
fn choice(key: &str, choices: &[(&str, &str)], is_list: bool) -> Control {
    let choice = |(value, label): &(&str, &str)| LayerChoice {
        value: (*value).to_owned(),
        label: (*label).to_owned(),
    };
    Control::Choice { key: key.to_owned(), choices: choices.iter().map(choice).collect(), is_list }
}

/// A row of colours; one that did not show, its strength at 0, does when it is picked.
fn colours(key: &str, offered: &[(Rgb, &str)]) -> Control {
    let swatch = |(colour, label): &(Rgb, &str)| Swatch {
        value: (*colour).into(),
        label: (*label).to_owned(),
        also: Vec::new(),
    };
    Control::Colors {
        key: key.to_owned(),
        colors: offered.iter().map(swatch).collect(),
        strength: Some(format!("{key}_alpha")),
    }
}

/// The colours for a plate and for a cap's key.
fn plates(key: &str) -> Control {
    let offered = [
        (Rgb::BLACK, t!("colour.black")),
        (Rgb::CAP, t!("colour.graphite")),
        (Rgb::WHITE, t!("colour.white")),
        (Rgb::BLUE, t!("colour.blue")),
    ];
    colours(key, &offered)
}

/// The colours for a cap's outline, text and glow.
fn inks(key: &str) -> Control {
    let offered = [
        (Rgb::WHITE, t!("colour.white")),
        (Rgb::INK, t!("colour.dark")),
        (Rgb::BLUE, t!("colour.blue")),
        (Rgb::AMBER, t!("colour.amber")),
    ];
    colours(key, &offered)
}

/// Shown as and Percent, and the line of a clip without press depth.
fn depth() -> Vec<Row> {
    let shows = [
        ("fill", t!("overlay.depth.fill")),
        ("edge", t!("overlay.depth.edge")),
        ("bar", t!("overlay.depth.bar")),
    ];
    vec![
        Row::new(t!("keys.shown_as"), choice("depth", &shows, false)),
        Row::new(t!("keys.percent"), Control::Switch { key: "percent".to_owned() })
            .named(t!("keys.percent_name")),
        Row::new("", Control::NoDepth(t!("keys.no_depth").to_owned())),
    ]
}

/// The six rows of a cap in one of its states, whose values begin with `state`.
fn cap(number: u8, state: &str) -> Vec<Row> {
    let key = |rest: &str| format!("{state}_{rest}");
    let most = f64::from(CapLook::MAX_OUTLINE_WIDTH);
    let width = Slider::new(key("outline_width"), (0.0, most), 5.0).shows(10.0, "px");
    let width = Slider { snaps: true, ..width };
    let rows = vec![
        Row::new(t!("keys.key"), plates(&key("key"))).named(t!("keys.key_name")),
        Row::new(t!("keys.strength"), strength(&key("key_alpha"))).named(t!("keys.strength_name")),
        Row::new(t!("keys.outline"), inks(&key("outline"))).named(t!("keys.outline_name")),
        Row::new(t!("keys.width"), width).named(t!("keys.width_name")),
        Row::new(t!("keys.corners"), length(&key("corners"), CapLook::MAX_CORNERS))
            .named(t!("keys.corners_name")),
        Row::new(t!("keys.text"), inks(&key("text"))).named(t!("keys.text_name")),
    ];
    rows.into_iter().map(|row| row.of_state(number)).collect()
}

/// Glow with its colour while it is on, Font and Bold.
fn glow_and_font() -> Vec<Row> {
    let glow = Slider {
        zero: t!("keys.glow_off").to_owned(),
        ..length("glow_radius", KeysLook::MAX_GLOW_RADIUS)
    };
    let fonts = [("inter", "Inter"), ("bahnschrift", "Bahnschrift"), ("segoe_ui", "Segoe UI")];
    vec![
        Row::new(t!("keys.glow"), glow).named(t!("keys.glow_name")),
        Row::new(t!("keys.glow_colour"), inks("glow")).needs("glow_radius"),
        Row::new(t!("keys.font"), choice("font", &fonts, true)).named(t!("keys.font_name")),
        Row::new(t!("keys.bold"), Control::Switch { key: "bold".to_owned() })
            .named(t!("keys.bold_name")),
    ]
}

/// Kind, and the plate's colour, strength, padding and corners while it has one.
fn plate() -> Vec<Row> {
    let kinds = [
        ("none", t!("overlay.behind.none")),
        ("solid", t!("overlay.behind.solid")),
        ("blurred", t!("overlay.behind.blurred")),
    ];
    let while_there = |row: Row| row.needs("backdrop");
    let padding = length("plate_padding", KeysLook::MAX_PLATE_PADDING);
    let corners = length("plate_corners", CapLook::MAX_CORNERS);
    vec![
        Row::new(t!("keys.kind"), choice("backdrop", &kinds, false)),
        while_there(Row::new(t!("keys.colour"), plates("plate")).named(t!("keys.colour_name"))),
        while_there(
            Row::new(t!("keys.opacity"), strength("plate_alpha")).named(t!("keys.opacity_name")),
        ),
        while_there(Row::new(t!("keys.padding"), padding).named(t!("keys.padding_name"))),
        while_there(Row::new(t!("keys.corners"), corners).named(t!("keys.plate_corners_name"))),
    ]
}

/// What the app says of the caps.
fn words() -> PieceWords {
    PieceWords {
        stage: t!("stage.keys").to_owned(),
        shown: t!("tray.keys_shown").to_owned(),
        shown_spoken: message!("tray.keys_spoken").to_owned(),
        count: message!("cap.shown").to_owned(),
        count_line: message!("cap.shown_line").to_owned(),
        click: t!("panel.click_a_key").to_owned(),
        moved: t!("keys.places").to_owned(),
        taken: t!("cap.taken").to_owned(),
        refused: t!("cap.refused").to_owned(),
        unrecorded: message!("cap.unrecorded").to_owned(),
        size_width: t!("cap.size_width").to_owned(),
        size_height: t!("cap.size_height").to_owned(),
        label: t!("cap.label").to_owned(),
        label_name: t!("cap.label_name").to_owned(),
        wide: t!("cap.wide").to_owned(),
        width_name: t!("cap.width_name").to_owned(),
        narrower: t!("cap.narrower").to_owned(),
        wider: t!("cap.wider").to_owned(),
        high: t!("cap.high").to_owned(),
        height_name: t!("cap.height_name").to_owned(),
        lower: t!("cap.lower").to_owned(),
        higher: t!("cap.higher").to_owned(),
        hide: t!("cap.hide").to_owned(),
        reset: t!("cap.reset").to_owned(),
        reset_all: t!("cap.reset_all").to_owned(),
        keys: PieceKeys {
            hides: t!("tray.hint.hide_key").to_owned(),
            select: t!("tray.sheet.select").to_owned(),
            step: t!("tray.sheet.step").to_owned(),
            size: t!("tray.sheet.size").to_owned(),
            next: t!("tray.sheet.next").to_owned(),
            stages: t!("tray.sheet.stages").to_owned(),
            open: t!("tray.sheet.keys").to_owned(),
            hide: t!("tray.sheet.hide").to_owned(),
        },
    }
}
