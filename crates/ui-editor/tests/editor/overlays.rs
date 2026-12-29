//! The two overlays the app ships behind the stage, as in the app, and beside them the add-on for
//! collections and tags where a walkthrough has some: the add-ons themselves, compiled
//! into the test, with a host that reads the clip's recorded input ([`Overlays`]); and what they drew,
//! read back from their drawings ([`keys_of`]).

use std::path::Path;

use backspin_contract::clip::{ClipId, Time};
use backspin_contract::drawing::{Color, Drawing, Shape};
use backspin_contract::layer::Pieces;
use backspin_contract::link::ToHost;
use bsp_addon_stage::Stage;
use bsp_media::test_support::TempDir;
use bsp_model::clip::InputOverlay;
use bsp_model::clip::overlay::{CapCell, CapKey, File, KeyPos, KeysPreset, MouseCap, Rgba};
use bsp_store::AppPaths;
use bsp_store::library::ClipEntry;
use egui::Rect;
use ui_editor::{Editor, OverlayShown};
use ui_overlay::drawn::LayerShown;
use ui_overlay::pieces::{PieceKey, home};
use ui_view::Places;

use crate::file::Collections;
use crate::fixture;

pub const MOUSE: &str = "mouse-overlay/pad";
pub const KEYS: &str = "keyboard-overlay/keys";

/// The add-ons at work over the clips of a folder.
pub struct Overlays {
    stage: Stage,
    pub places: Places,
    language: &'static str,
    /// Whether the add-on for collections and tags is with them, which writes into clips' files.
    is_organised: bool,
    /// What they keep lies apart from the clips.
    _kept: TempDir,
}

impl Overlays {
    pub fn over(name: &str, clips: &Path) -> Self {
        Self::beside(name, clips, None)
    }

    /// With the collections `held` in the user's file, and the add-on for them and the tags.
    pub fn organised(name: &str, clips: &Path, held: &Collections) -> Self {
        Self::beside(name, clips, Some(held))
    }

    fn beside(name: &str, clips: &Path, held: Option<&Collections>) -> Self {
        let kept = TempDir::new(&format!("{name}-app"));
        let of = |folder: &str| kept.path().join(folder);
        let paths = AppPaths::new(of("config"), of("local"), clips.to_path_buf());
        let mut stage = Stage::new(paths.clone(), Time(fixture::NOW.as_unix_millis()));
        if let Some(held) = held {
            held.save(&paths);
            stage = stage.with::<organise::TheAddon>("organise", "Collections and tags", "stack");
        }
        let stage = stage
            .with::<mouse_overlay::MouseOverlay>("mouse-overlay", "Mouse overlay", "mouse")
            .with::<keyboard_overlay::KeyboardOverlay>(
                "keyboard-overlay",
                "Keyboard overlay",
                "keyboard",
            );
        let places = stage.places();
        Self { stage, places, language: "en", is_organised: held.is_some(), _kept: kept }
    }

    /// Takes what the host said; the add-ons speak the app's language.
    pub fn begin_frame(&mut self, editor: &mut Editor) {
        let language = bsp_i18n::language().tag;
        if self.language != language {
            self.language = language;
            self.places.send(ToHost::Language(language.to_owned()));
        }
        self.places.begin_frame();
        if self.is_organised {
            crate::organise::follow(&self.places, editor);
        }
    }

    /// The files of `clip` are others than before.
    pub fn changed(&self, clip: &ClipEntry) {
        self.places.send(ToHost::ClipsChanged(vec![ClipId(clip.id.as_u128())]));
    }

    pub fn is_waiting(&self) -> bool {
        self.stage.is_waiting()
    }
}

/// `overlay` in the shape its file has: the mouse's part and the keys' by name.
pub fn filed(overlay: &InputOverlay) -> File {
    overlay.clone().into()
}

/// A cap as it was drawn on the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct CapShown {
    pub key: CapKey,
    /// Its room on the picture.
    pub rect: Rect,
    pub label: String,
    /// How far it is filled, 0 to 1.
    pub depth: f32,
}

/// The keyboard as it was drawn on the last frame, in the look "Fill".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeysShown {
    pub rect: Option<Rect>,
    pub caps: Vec<CapShown>,
    pub builds: u64,
}

fn pieces() -> Pieces {
    *keyboard_overlay::inspector::layer().pieces.expect("its keys")
}

fn key_of(id: &str) -> CapKey {
    match id.strip_prefix('k').and_then(|bits| bits.parse().ok()) {
        Some(bits) => CapKey::Key(KeyPos::from_bits(bits)),
        None => CapKey::Mouse(serde_json::from_value::<MouseCap>(id.into()).expect("a cap")),
    }
}

/// Where `key` stands on the board while the user gave it no place.
pub fn home_of(key: KeyPos) -> Option<CapCell> {
    let pieces = pieces();
    home(&pieces, PieceKey::of(&pieces, &format!("k{}", key.bits()))?)
}

/// The keyboard as `shown` drew it.
pub fn keys_of(shown: &OverlayShown) -> KeysShown {
    let LayerShown { rect, pieces: caps, drawing, builds, .. } = shown.layer(KEYS);
    let pieces = pieces();
    let of = |(key, at): (PieceKey, Rect)| CapShown {
        key: key_of(key.id(&pieces)),
        rect: at,
        label: drawing.as_ref().zip(rect).map(|own| word_in(own, at)).unwrap_or_default(),
        depth: drawing.as_ref().zip(rect).map_or(0.0, |own| depth_in(own, at)),
    };
    KeysShown { rect, caps: caps.into_iter().map(of).collect(), builds }
}

/// Whether the point `at` of `drawing`, which fills `whole`, lies in `room` on the picture.
fn is_in((drawing, whole): (&Drawing, Rect), at: [f32; 2], room: Rect) -> bool {
    let share = egui::vec2(at[0] / drawing.size[0], at[1] / drawing.size[1]);
    room.contains(whole.min + share * whole.size())
}

/// What the cap in `room` reads.
fn word_in(own: (&Drawing, Rect), room: Rect) -> String {
    fn words(shapes: &[Shape], all: &mut Vec<([f32; 2], String)>) {
        for shape in shapes {
            match shape {
                Shape::Word { center, text, .. } => all.push((*center, text.clone())),
                Shape::Cut { shapes, .. } => words(shapes, all),
                _ => {}
            }
        }
    }
    let mut all = Vec::new();
    words(&own.0.shapes, &mut all);
    let its = all.into_iter().find(|(at, _)| is_in(own, *at, room));
    its.map(|(_, text)| text).unwrap_or_default()
}

/// How far the cap in `room` is filled: the plate in the colour of a pressed key, whole or cut at
/// the row the depth reaches up to.
fn depth_in(own: (&Drawing, Rect), room: Rect) -> f32 {
    let Rgba(red, green, blue, _) = KeysPreset::Fill.look().pressed.key;
    let is_pressed = |shape: &Shape| {
        matches!(shape, Shape::Rect { fill: Some(Color::Rgba(r, g, b, _)), .. }
            if (*r, *g, *b) == (red, green, blue))
    };
    let middle = |shape: &Shape| match shape {
        Shape::Rect { at, size, .. } => [at[0] + size[0] / 2.0, at[1] + size[1] / 2.0],
        _ => [f32::NEG_INFINITY; 2],
    };
    for shape in &own.0.shapes {
        let (plate, top) = match shape {
            Shape::Cut { at, shapes, .. } => match shapes.as_slice() {
                [plate] => (plate, Some(at[1])),
                _ => continue,
            },
            plate => (plate, None),
        };
        if !is_pressed(plate) || !is_in(own, middle(plate), room) {
            continue;
        }
        let Shape::Rect { at, size, .. } = plate else { continue };
        // A sign on the cap, such as the bar of Space, is no plate.
        if size[1] / own.0.size[1] * own.1.height() < room.height() / 2.0 {
            continue;
        }
        return top.map_or(1.0, |top| (at[1] + size[1] - top) / size[1]);
    }
    0.0
}
