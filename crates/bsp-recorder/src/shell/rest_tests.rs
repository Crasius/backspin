//! The drain on the recorder's window (`crate::platform`, window, drain) while the user leaves the
//! game: what was queued before the capture began, a rest, and a timer that does not start again.

use std::cell::Cell;
use std::rc::Rc;

use bsp_input::{InputLog, KeyState, LogReader, Track};
use bsp_model::settings::RecordingSettings;
use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};

use super::tests::window_turn;
use super::*;
use crate::input::{DRAIN_PERIOD, RawBatch, RawKey, RawQueue, RawReport, Shown};

/// The empty drains after which the timer rests (`crate::input`, submodule `drain`).
const RESTS_AFTER: u32 = 8;
/// The recorded game's process and another program's.
const GAME: u32 = 40;
const CHAT: u32 = 41;
/// The scan codes and virtual keys of A, W, the left Shift and D.
const A: (u16, u16) = (0x1E, 0x41);
const W: (u16, u16) = (0x11, 0x57);
const SHIFT: (u16, u16) = (0x2A, 0x10);
const D: (u16, u16) = (0x20, 0x44);

fn pressed((make_code, vkey): (u16, u16)) -> RawReport {
    RawReport::Key(RawKey { make_code, flags: 0, vkey, has_device: true })
}

/// A window thread's queue of made-up reports; none is synthesised (AC-03). The first read brings
/// A, which waited as the capture began, the second W and Shift, and then nothing comes until the
/// drain rests. The user switches to the chat then and types D: it waits, and a message stands for
/// the wake-up it gives. The clock goes on by a period with each read.
struct Typed {
    window: WindowHandle,
    clock: ManualClock,
    shown: Shown,
    reads: Rc<Cell<u32>>,
}

impl RawQueue for Typed {
    fn capacity(&self) -> usize {
        2
    }

    fn read(&mut self, batch: &mut RawBatch) -> io::Result<bool> {
        let read = self.reads.get();
        self.reads.set(read + 1);
        self.clock.advance(TimeSpan::from_millis(2));
        match read {
            0 => assert!(batch.push(pressed(A))),
            1 => assert!(batch.push(pressed(W)) && batch.push(pressed(SHIFT))),
            _ if read == 1 + RESTS_AFTER => {
                self.shown.switch_to(CHAT);
                self.window.post_close()?;
            }
            _ if read > 1 + RESTS_AFTER => {
                assert!(batch.push(pressed(D)));
                self.window.post_mail()?;
            }
            _ => {}
        }
        Ok(false)
    }

    fn waits(&mut self) -> bool {
        [0, 2 + RESTS_AFTER].contains(&self.reads.get())
    }
}

/// Runs the recorder's window over [`Typed`] until D was handed to the capture; the timer that
/// should start for it does not when `refused`, and D comes as a message then.
fn left_while_the_drain_rests(refused: bool) -> LogReader {
    let _turn = window_turn();
    let clock = ManualClock::new(Timestamp::default(), WallTime::default());
    let (writer, reader) = InputLog::start(clock.now(), TimeSpan::from_secs(120));
    let (shown, front) = Shown::by(GAME, clock.clone());
    let capture = InputCapture::new(writer, reader.clone(), front);
    let window = HiddenWindow::create(Arc::new(clock.clone()), || {}, Some(capture)).unwrap();
    let reads = Rc::new(Cell::new(0));
    let queue =
        Typed { window: window.handle(), clock: clock.clone(), shown, reads: Rc::clone(&reads) };
    window.drain_from(Box::new(queue)).unwrap();
    window.set_drain(Some(DRAIN_PERIOD)).unwrap();
    let recorded = Capture::of(&RecordingSettings::default());
    for _poll in 0..2 {
        assert_eq!(window.keep_input(recorded, Some(GAME)), None, "A waits");
        clock.advance(TimeSpan::from_millis(1));
    }
    if refused {
        window.refuse_timer();
    }
    window.run(|_, event| match event {
        // The drain is gone: reports are messages again.
        WindowEvent::Close if refused => {
            HiddenWindow::as_message(pressed(D));
            ControlFlow::Break(())
        }
        WindowEvent::Mail => ControlFlow::Break(()),
        WindowEvent::Poll => unreachable!("no poll runs here, and nothing waits for one"),
        _ => ControlFlow::Continue(()),
    });
    assert_eq!(reads.get(), 2 + RESTS_AFTER + u32::from(!refused));
    window.set_drain(None).unwrap();
    reader
}

/// Regression: when the timer did not start again after a rest, the loop took the report as a
/// message without asking who was in front, and what the user typed into another program, with the
/// keys held at the switch, was in the track.
#[test]
#[ignore = "display: creates the recorder's hidden window"]
fn nothing_typed_elsewhere_is_kept_after_a_rest_whether_or_not_the_timer_starts() {
    for refused in [false, true] {
        // A thread of its own: the capture belongs to the thread that made the window.
        let run = thread::spawn(move || left_while_the_drain_rests(refused));
        let reader = run.join().unwrap();
        let mut track = Track::default();
        let start = Timestamp::default();
        reader.copy(start, start, start + TimeSpan::from_secs(1), &mut track);
        let keys: Vec<_> = track.keys.iter().map(|sample| (sample.vkey, sample.state)).collect();
        let (down, up) = (KeyState::Down, KeyState::Up);
        let held = [(0x57, down), (0x10, down)];
        assert_eq!(keys[..2], held, "refused: {refused}");
        let mut released = keys[2..].to_vec();
        released.sort_by_key(|(vkey, _)| *vkey);
        assert_eq!(released, [(0x10, up), (0x57, up)], "refused: {refused}, and nothing else");
    }
}
