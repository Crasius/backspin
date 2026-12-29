//! An input overlay as the settings of the two add-ons that draw it now, so what the user set up
//! before looks the same: the host reads the old settings and the old clips through it.
//!
//! - **What a value becomes.** The add-ons offer named colours and whole steps where the old overlay
//!   took any value: a colour becomes the nearest one offered, everything else keeps its value.
//! - **The keys' arrangement** is one text, a line per cap ([`arranged`]): `k17 8,4,4,4 Up` is the
//!   key's scan code, its cell in quarters of a key and the user's words; `-` in the cell's place
//!   is where the key stands on a keyboard.
//! - The names here are those of the add-ons' fields and choices (`addons/mouse-overlay`,
//!   `addons/keyboard-overlay`, each `look.rs`).

use serde_json::{Map, Value, json};

use super::{
    Backdrop, Cap, CapKey, CapPreset, DepthShows, InputOverlay, KeyFont, KeysBackdrop, KeysPart,
    KeysPreset, KeysStyle, MouseCap, MousePart, MousePreset, MouseStyle, PLACE_UNIT, Place, Rgb,
    Rgba, Sensitivity, SpeedShows, TrailMode,
};

const MOUSE: &str = "mouse-overlay";
const KEYS: &str = "keyboard-overlay";
/// The add-ons that draw it.
pub const ALL: [&str; 2] = [MOUSE, KEYS];

/// The settings of `addon` that look like `overlay`; `None` for an add-on that draws none of it.
pub fn values(addon: &str, overlay: &InputOverlay) -> Option<Map<String, Value>> {
    let own = match addon {
        MOUSE => mouse(&overlay.mouse),
        KEYS => keys(&overlay.keys),
        _ => return None,
    };
    match own {
        Value::Object(values) => Some(values),
        _ => None,
    }
}

/// Where the user put the parts of `overlay`, by add-on and layer; a part that never moved is left
/// to its add-on. A layer's height is the whole keyboard's, where the old place had one key's.
pub fn places(overlay: &InputOverlay) -> Vec<((String, String), Place)> {
    let InputOverlay { mouse, keys, .. } = overlay;
    let named = |addon: &str, layer: &str, place| ((addon.to_owned(), layer.to_owned()), place);
    let mut all = Vec::new();
    if mouse.place != MousePart::default().place {
        all.push(named(MOUSE, "pad", mouse.place));
    }
    if keys.place != KeysPart::default().place {
        let cells = keys.shown().into_iter().map(|cap| match keys.place_of(cap.key) {
            Some(cell) => (cell.y, cell.y + u16::from(cell.h)),
            None => (4 * line(cap.key), 4 * line(cap.key) + 4),
        });
        let (top, end) = cells.fold((u16::MAX, 0), |(a, b), (top, end)| (a.min(top), b.max(end)));
        let quarters = u32::from(end.saturating_sub(top).max(4));
        let height = u32::from(keys.place.height) * quarters / 4;
        let height = u16::try_from(height).unwrap_or(PLACE_UNIT).min(PLACE_UNIT);
        all.push(named(KEYS, "keys", Place { height, ..keys.place }));
    }
    all
}

/// The line of the board a key stands in, from the F keys down; the mouse beside its lower half.
const fn line(key: CapKey) -> u16 {
    let CapKey::Key(key) = key else { return 3 };
    match key.make_code() {
        0x01 | 0x3B..=0x44 | 0x57 | 0x58 => 0,
        0x02..=0x0E | 0x29 => 1,
        0x0F..=0x1B | 0x2B => 2,
        0x1C | 0x1E..=0x28 | 0x3A => 3,
        0x2A | 0x2C..=0x36 => 4,
        _ => 5,
    }
}

const WHITE: (Rgb, &str) = (Rgb::WHITE, "White");
const BLUE: (Rgb, &str) = (Rgb::BLUE, "Blue");
const AMBER: (Rgb, &str) = (Rgb::AMBER, "Amber");
const LINES: [(Rgb, &str); 6] = [
    WHITE,
    BLUE,
    AMBER,
    (Rgb(0x62, 0xd6, 0x8a), "Green"),
    (Rgb(0xff, 0x6b, 0x6b), "Red"),
    (Rgb(0xb2, 0x8c, 0xff), "Violet"),
];
const PLATES: [(Rgb, &str); 4] = [(Rgb::BLACK, "Black"), (Rgb::CAP, "Graphite"), WHITE, BLUE];
const INKS: [(Rgb, &str); 4] = [WHITE, (Rgb::INK, "Dark"), BLUE, AMBER];

/// The nearest of the colours offered.
fn nearest(own: Rgb, offered: &[(Rgb, &'static str)]) -> &'static str {
    let away = |other: Rgb| {
        let square = |a: u8, b: u8| u32::from(a.abs_diff(b)).pow(2);
        square(own.0, other.0) + square(own.1, other.1) + square(own.2, other.2)
    };
    offered.iter().min_by_key(|(color, _)| away(*color)).map_or("White", |(_, name)| name)
}

const fn opaque(own: Rgba) -> Rgb {
    Rgb(own.0, own.1, own.2)
}

/// How strong a colour is, in the 5 % steps of the settings.
fn strength(own: Rgba) -> u32 {
    (u32::from(own.3) * 20 + 127) / 255 * 5
}

/// Tenths of a pixel in half pixels.
fn halves(tenths: u8) -> f64 {
    (f64::from(tenths) / 5.0).round() / 2.0
}

const fn whole(tenths: u16) -> u16 {
    (tenths + 5) / 10
}

fn mouse(part: &MousePart) -> Value {
    let look = match part.style {
        MouseStyle::Preset(preset) => {
            let look = match preset {
                MousePreset::Plate => "Plate",
                MousePreset::Ink => "Ink",
                MousePreset::Heat => "Heat",
            };
            return json!({ "look": look });
        }
        MouseStyle::Custom(look) => look.normalized(),
    };
    let mut values = json!({
        "is_own": true,
        "mode": match look.mode {
            TrailMode::Wrap => "Wrap",
            TrailMode::Pan => "Pan",
            TrailMode::Spring => "Spring",
        },
        "fits": look.sensitivity == Sensitivity::Auto,
        "trail": look.trail_ms,
        "width": halves(look.width),
        "color": nearest(look.colour, &LINES),
        "speed": match look.speed {
            SpeedShows::Off => "Nothing",
            SpeedShows::Width => "Width",
            SpeedShows::Colour => "Color",
        },
        "clicks": look.clicks,
        "behind": match look.backdrop {
            Backdrop::None => "Nothing",
            Backdrop::Plate => "Plate",
            Backdrop::Grid => "Dots",
        },
        "plate": nearest(opaque(look.plate), &PLATES),
        "strength": strength(look.plate),
        "corners": whole(look.plate_corners),
        "padding": look.inset,
        "opacity": look.opacity,
    });
    if let Sensitivity::CountsPerPad(counts) = look.sensitivity {
        values["counts"] = json!(counts);
    }
    values
}

fn keys(part: &KeysPart) -> Value {
    let mut values = match part.style {
        KeysStyle::Preset(preset) => json!({
            "look": match preset {
                KeysPreset::Fill => "Fill",
                KeysPreset::Edge => "Edge",
                KeysPreset::Rail => "Rail",
            },
        }),
        KeysStyle::Custom(_) => own_keys(part),
    };
    let set = match part.preset {
        CapPreset::Minimal => "Minimal",
        CapPreset::Movement => "Movement",
        CapPreset::Shooter => "Shooter",
        CapPreset::Moba => "Moba",
        CapPreset::Mmo => "Mmo",
        CapPreset::Racing => "Racing",
        CapPreset::LeftHand => "LeftHand",
    };
    let is_own = part.caps.is_some() || !part.places.is_empty();
    values["keys"] = json!(if is_own { "Own" } else { set });
    if is_own {
        values["arranged"] = json!(arranged(part));
    }
    values
}

fn own_keys(part: &KeysPart) -> Value {
    let look = part.style.look();
    json!({
        "is_own": true,
        "percent": look.percent,
        "shows": match look.depth {
            DepthShows::Fill => "Fill",
            DepthShows::Edge => "Edge",
            DepthShows::Bar => "Bar",
        },
        "gap": whole(look.gap.into()),
        "corners": whole(look.idle.corners.into()),
        "font": match look.font {
            KeyFont::Inter => "Inter",
            KeyFont::Bahnschrift => "Bahnschrift",
            KeyFont::SegoeUi => "SegoeUi",
        },
        "bold": look.bold,
        "key": nearest(opaque(look.idle.key), &PLATES),
        "key_strength": strength(look.idle.key),
        "outline": halves(look.idle.outline_width),
        "pressed": nearest(opaque(look.pressed.key), &INKS),
        "pressed_outline": halves(look.pressed.outline_width),
        "glow": whole(look.glow_radius.into()),
        "glow_color": nearest(opaque(look.glow), &INKS),
        "has_plate": look.backdrop != KeysBackdrop::None,
        "plate": nearest(opaque(look.plate), &PLATES),
        "plate_strength": strength(look.plate),
    })
}

/// The caps the part shows, a line each (module doc).
fn arranged(part: &KeysPart) -> String {
    let line = |cap: &Cap| {
        let name = match cap.key {
            CapKey::Key(key) => format!("k{}", key.bits()),
            CapKey::Mouse(own) => match own {
                MouseCap::Left => "left",
                MouseCap::Right => "right",
                MouseCap::Middle => "middle",
                MouseCap::X1 => "back",
                MouseCap::X2 => "forward",
                MouseCap::WheelUp => "up",
                MouseCap::WheelDown => "down",
            }
            .to_owned(),
        };
        let cell = part.place_of(cap.key).map_or_else(
            || "-".to_owned(),
            |cell| format!("{},{},{},{}", cell.x, cell.y, cell.w, cell.h),
        );
        let words = cap.label.as_deref().map(|own| format!(" {own}")).unwrap_or_default();
        format!("{name} {cell}{words}")
    };
    part.shown().iter().map(line).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::overlay::{CapCell, CapPlace, KeyPos, KeysLook, MouseLook};

    #[test]
    fn a_preset_stays_that_preset_and_a_look_of_the_users_own_keeps_its_values() {
        let mut overlay = InputOverlay::default();
        assert_eq!(Value::from(values(MOUSE, &overlay).unwrap()), json!({ "look": "Plate" }));
        let own = MouseLook { width: 33, colour: Rgb(0xff, 0, 0), ..MousePreset::Heat.look() };
        overlay.mouse.style = MouseStyle::Custom(own);
        let mouse = values(MOUSE, &overlay).unwrap();
        assert_eq!((&mouse["is_own"], &mouse["mode"]), (&json!(true), &json!("Spring")));
        assert_eq!((&mouse["width"], &mouse["color"]), (&json!(3.5), &json!("Red")));
        assert_eq!((&mouse["trail"], &mouse["strength"]), (&json!(1200), &json!(55)));
        overlay.keys.style = KeysStyle::Custom(KeysLook::default());
        let keys = values(KEYS, &overlay).unwrap();
        assert_eq!((&keys["keys"], &keys["key"]), (&json!("LeftHand"), &json!("Graphite")));
        assert_eq!((&keys["key_strength"], &keys["pressed"]), (&json!(80), &json!("White")));
        assert_eq!(values("discord", &overlay), None);
    }

    #[test]
    fn a_part_the_user_moved_keeps_its_middle_and_its_size() {
        let mut overlay = InputOverlay::default();
        assert_eq!(places(&overlay), []);
        overlay.mouse.place.x = 1200;
        overlay.keys.place = Place { x: 5000, y: 9000, height: 500 };
        let moved = places(&overlay);
        assert_eq!(moved[0].1, overlay.mouse.place);
        assert_eq!((moved[1].0.1.as_str(), moved[1].1.height), ("keys", 2500), "five lines");
    }

    #[test]
    fn keys_the_user_picked_moved_and_named_are_one_text() {
        let key = |key, label: Option<&str>| Cap { key, label: label.map(str::to_owned) };
        let (w, wheel) = (CapKey::Key(KeyPos::W), CapKey::Mouse(MouseCap::WheelUp));
        let mut overlay = InputOverlay::default();
        overlay.keys.caps = Some(vec![key(w, Some("Go on")), key(wheel, None)]);
        overlay.keys.places = vec![CapPlace { key: w, cell: CapCell { x: 8, y: 4, w: 6, h: 4 } }];
        let keys = values(KEYS, &overlay).unwrap();
        assert_eq!(keys["keys"], json!("Own"));
        assert_eq!(keys["arranged"], json!("k17 8,4,6,4 Go on\nup -"));
    }
}
