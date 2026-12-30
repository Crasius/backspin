//! What the tests of this crate edit: the two layers the app ships, as their add-ons describe them,
//! and an overlay to change.

use std::io::Cursor;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

use backspin_contract::clip::Time;
use backspin_contract::input::About;
use backspin_contract::layer::{Layer, Pieces};
use backspin_contract::link::ToHost;
use backspin_contract::place::{Contribution, Place};
use bsp_addon_stage::Stage;
use bsp_input::shared::Recorded;
use bsp_model::clip::InputOverlay;
use bsp_model::clip::overlay::KeyPos;
use bsp_store::AppPaths;
use ui_view::{Added, Places};

use crate::layers::{Layers, Part};
use crate::pieces::PieceKey;
use crate::{Editing, Target};

pub const MOUSE: &str = "mouse-overlay/pad";
pub const KEYS: &str = "keyboard-overlay/keys";
/// The keyboard's sets.
pub const SETS: [&str; 7] =
    ["minimal", "movement", "shooter", "moba", "mmo", "racing", "left_hand"];

pub fn mouse() -> Part {
    Part::of(MOUSE)
}

pub fn keys() -> Part {
    Part::of(KEYS)
}

fn added(addon: &str, id: &str, title: &str, layer: Layer) -> Rc<Added> {
    let mut contribution = Contribution::new(id, Place::Overlay, title);
    contribution.layer = Some(Box::new(layer));
    let (addon, addon_name) = (addon.to_owned(), title.to_owned());
    Rc::new(Added { addon, addon_name, stamp: 0, contribution })
}

/// The mouse pad and the keyboard.
pub fn layers() -> Layers {
    Layers::from_added([
        added("mouse-overlay", "pad", "Mouse", mouse_overlay::look::layer()),
        added("keyboard-overlay", "keys", "Keys", keyboard_overlay::inspector::layer()),
    ])
}

/// A folder of a test's own that goes with it.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let nr = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = format!("bsp-ui-overlay-{name}-{}-{nr}", std::process::id());
        let root = std::env::temp_dir().join(root);
        std::fs::create_dir_all(&root).expect("a folder of its own");
        Self(root)
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // A file still open keeps the folder; the next run picks a new name.
        let _left_behind = std::fs::remove_dir_all(&self.0);
    }
}

/// An app with the two add-ons at work.
pub struct Desk {
    pub places: Places,
    /// Goes after the add-ons.
    _root: Folder,
}

impl Desk {
    pub fn new() -> Self {
        // The folder goes at the test's end: no flush to the disk.
        bsp_model::scratch::declare();
        let root = Folder::new("desk");
        let of = |folder: &str| root.join(folder);
        let paths = AppPaths::new(of("config"), of("local"), of("clips"));
        let stage = Stage::new(paths, Time(0))
            .with::<mouse_overlay::MouseOverlay>("mouse-overlay", "Mouse", "mouse")
            .with::<keyboard_overlay::KeyboardOverlay>("keyboard-overlay", "Keys", "keyboard");
        let places = stage.places();
        places.begin_frame();
        Self { places, _root: root }
    }

    /// The layers in the language `tag`.
    pub fn layers_in(&self, tag: &str) -> Layers {
        self.places.send(ToHost::Language(tag.to_owned()));
        self.places.begin_frame();
        Layers::of(&self.places, None)
    }
}

/// What the sample's track holds.
pub fn sample() -> About {
    let file = bsp_input::demo::file().expect("the sample's track");
    Recorded::new(Cursor::new(file)).expect("a track").about().clone()
}

/// The keyboard's pieces.
pub fn board() -> &'static Pieces {
    static BOARD: OnceLock<Pieces> = OnceLock::new();
    BOARD.get_or_init(|| *keyboard_overlay::inspector::layer().pieces.expect("it has pieces"))
}

pub fn key(key: KeyPos) -> PieceKey {
    PieceKey::of(board(), &format!("k{}", key.bits())).expect("a key of the board")
}

pub fn mouse_cap(id: &str) -> PieceKey {
    PieceKey::of(board(), id).expect("a cap of the mouse")
}

/// A target over one overlay.
pub struct One(pub InputOverlay);

impl Target for One {
    type Before = InputOverlay;

    fn overlay(&self) -> &InputOverlay {
        &self.0
    }

    fn set(&mut self, overlay: InputOverlay) {
        self.0 = overlay;
    }

    fn before(&self) -> InputOverlay {
        self.0.clone()
    }

    fn restore(&mut self, before: InputOverlay) {
        self.0 = before;
    }
}

pub type Edit = Editing<InputOverlay>;
