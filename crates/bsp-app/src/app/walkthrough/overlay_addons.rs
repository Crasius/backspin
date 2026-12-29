//! The two add-ons that draw over a clip as the app's host, compiled into the test
//! (`bsp_addon_stage`): the mouse and the keys, as Backspin ships them.

use backspin_contract::clip::Time;
use backspin_contract::link::{FromHost, ToHost};
use bsp_addon_stage::Stage;
use bsp_store::AppPaths;
use ui_view::Link;

use super::clips::NOW_MS;
use crate::app::host::HostParts;
use crate::app::host::line::{Line, State, kept};

struct AddOns(Stage);

impl Link for AddOns {
    fn send(&self, message: ToHost) {
        self.0.send(message);
    }

    fn receive(&self) -> Option<FromHost> {
        self.0.receive()
    }
}

impl Line for AddOns {
    fn state(&self) -> State {
        State::Up
    }

    fn start(&self) {}

    fn rest(&self) {}
}

/// The host with the two of them, over the clips in `paths`.
pub fn host(paths: AppPaths) -> HostParts {
    let addons = Stage::new(paths, Time(NOW_MS))
        .with::<mouse_overlay::MouseOverlay>("mouse-overlay", "Mouse", "mouse")
        .with::<keyboard_overlay::KeyboardOverlay>("keyboard-overlay", "Keys", "keyboard");
    HostParts {
        line: Box::new(move |_| Box::new(AddOns(addons))),
        kept: Box::new(kept::Nothing),
        starts: true,
        programs: None,
    }
}
