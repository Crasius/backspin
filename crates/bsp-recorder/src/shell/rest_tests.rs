//! The drain's rest on the recorder's window (`crate::platform`, window, drain): what the thread
//! does between the first report after a pause and its read.

use std::cell::Cell;
use std::rc::Rc;

use bsp_input::InputLog;
use bsp_model::settings::RecordingSettings;
use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};

use super::tests::window_turn;
use super::*;
use crate::input::{DRAIN_PERIOD, RawBatch, RawMouse, RawQueue, RawReport};

/// The empty drains after which the timer rests (`crate::input`, submodule `drain`).
const RESTS_AFTER: u32 = 8;

/// A queue without a report until the drain rests; then one waits, and a message stands for the
/// wake-up it gives. No input is synthesised (AC-03).
struct Paused {
    window: WindowHandle,
    reads: Rc<Cell<u32>>,
}

impl RawQueue for Paused {
    fn capacity(&self) -> usize {
        1
    }

    fn read(&mut self, batch: &mut RawBatch) -> io::Result<bool> {
        self.reads.set(self.reads.get() + 1);
        if self.reads.get() == RESTS_AFTER {
            self.window.post_close()?;
        } else if self.reads.get() > RESTS_AFTER {
            batch.push(RawReport::Mouse(RawMouse::default()));
        }
        Ok(false)
    }

    fn waits(&mut self) -> bool {
        self.reads.get() == RESTS_AFTER
    }
}

/// The user leaves the game while the drain rests and moves the mouse elsewhere: the foreground is
/// asked before that movement is read, so the capture's gate closes before it.
#[test]
#[ignore = "display: creates the recorder's hidden window"]
fn the_foreground_is_asked_before_the_first_report_after_a_rest_is_read() {
    let _turn = window_turn();
    let clock: Arc<dyn Clock> =
        Arc::new(ManualClock::new(Timestamp::default(), WallTime::default()));
    let (writer, reader) = InputLog::start(clock.now(), TimeSpan::from_secs(120));
    let capture = InputCapture::new(writer, reader);
    let window = HiddenWindow::create(clock, || {}, Some(capture)).unwrap();
    let reads = Rc::new(Cell::new(0));
    let queue = Paused { window: window.handle(), reads: Rc::clone(&reads) };
    window.drain_from(Box::new(queue)).unwrap();
    let recorded = Capture::of(&RecordingSettings::default());
    assert_eq!(HiddenWindow::keep_input(recorded, true), None);
    window.set_drain(Some(DRAIN_PERIOD)).unwrap();
    window.run(|_, event| match event {
        WindowEvent::Poll => ControlFlow::Break(()),
        _ => ControlFlow::Continue(()),
    });
    assert_eq!(reads.get(), RESTS_AFTER, "the report still waits when the foreground is asked");
    window.set_drain(None).unwrap();
}
