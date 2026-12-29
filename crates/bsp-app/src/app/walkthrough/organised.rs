//! The app with the add-on for collections and tags at work (`bsp_addon_stage`): the add-on itself,
//! at the other end of the app's line to the host.

use backspin_contract::clip::Time;
use backspin_contract::link::{FromHost, ToHost};
use bsp_model::time::WallTime;
use bsp_store::AppPaths;
use ui_view::Link;

use crate::app::host::line::{Line, State, kept};
use crate::app::host::{HostParts, Wake};

/// The stage as the app's line: its answers wait for a frame, so each asks for one.
struct Staged {
    stage: bsp_addon_stage::Stage,
    wake: Wake,
}

impl Link for Staged {
    fn send(&self, message: ToHost) {
        self.stage.send(message);
        if self.stage.is_waiting() {
            (self.wake)();
        }
    }

    fn receive(&self) -> Option<FromHost> {
        self.stage.receive()
    }
}

impl Line for Staged {
    fn state(&self) -> State {
        State::Up
    }

    fn start(&self) {}

    fn rest(&self) {}
}

/// The host of an app on `paths` at `now`, with the add-on on. It reads the clips when the app
/// starts, so what a test wrote until then is there.
pub fn host(paths: AppPaths, now: WallTime) -> HostParts {
    let line = move |wake| -> Box<dyn Line> {
        let stage = bsp_addon_stage::Stage::new(paths, Time(now.unix_millis()));
        let stage = stage.with::<organise::TheAddon>("organise", "Collections and tags", "stack");
        Box::new(Staged { stage, wake })
    };
    HostParts { line: Box::new(line), kept: Box::new(kept::Nothing), starts: true, programs: None }
}
