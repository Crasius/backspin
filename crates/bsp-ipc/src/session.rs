//! The loop one connection runs on its own thread, the same on both ends: write what the outbox
//! holds, keep one read in flight, hand arrived bytes to the decoder, and end when the peer
//! closes, the framing breaks or the stop event is set.
//!
//! The thread blocks only in [`wait_any`] on "stop", "read done" and "outbox has data", in that
//! order of priority, and in a write while the pipe's buffer is full (which `stop` also ends, and
//! which goes on reading: [`Pipe::write_all`]).
//! The side that queues a message never blocks: it pushes into a bounded channel and sets the
//! wake event.

use std::io;

use crate::frame::{Body, FrameDecoder, FrameError};
use crate::platform::{Event, Pipe, ReadEnd, WriteEnd, wait_any};

/// Why a session ended.
#[derive(Debug)]
pub(crate) enum SessionEnd {
    /// The peer closed its end.
    Closed,
    /// This side's stop event was set.
    Stopped,
    /// The peer broke the framing (an oversize frame).
    Protocol(FrameError),
    Io(io::Error),
}

/// The events a session waits on besides its read.
pub(crate) struct Signals<'a> {
    pub(crate) stop: &'a Event,
    /// Ends this session alone, as if the peer had closed it.
    pub(crate) leave: &'a Event,
    /// Set by the queueing side after it pushed into the outbox.
    pub(crate) wake: &'a Event,
}

/// Runs the session until it ends. `next_out` yields the next frame to write; `on_input` takes
/// the decoder after new bytes arrived and returns only stream-breaking errors.
pub(crate) fn run<B: AsRef<[u8]>>(
    pipe: &mut Pipe,
    body: Body,
    signals: &Signals<'_>,
    mut next_out: impl FnMut() -> Option<B>,
    mut on_input: impl FnMut(&mut FrameDecoder) -> Result<(), FrameError>,
) -> SessionEnd {
    let mut decoder = FrameDecoder::of(body);
    loop {
        // Reads that complete at once never pass the wait below, so look at stop here too.
        if signals.stop.is_set() {
            return SessionEnd::Stopped;
        }
        while let Some(frame) = next_out() {
            let stops = [signals.stop, signals.leave];
            let mut arrived = false;
            let on_data = |bytes: &[u8]| {
                decoder.push(bytes);
                arrived = true;
            };
            match pipe.write_all(frame.as_ref(), &stops, on_data) {
                Ok(WriteEnd::Written) => {}
                Ok(WriteEnd::Stopped) if signals.stop.is_set() => return SessionEnd::Stopped,
                Ok(WriteEnd::Stopped) => return SessionEnd::Closed,
                Ok(WriteEnd::Closed) => return SessionEnd::Closed,
                Err(e) => return SessionEnd::Io(e),
            }
            if arrived && let Err(e) = on_input(&mut decoder) {
                return SessionEnd::Protocol(e);
            }
        }
        let read = if pipe.read_pending() {
            match wait_any(&[signals.stop, signals.leave, pipe.read_event(), signals.wake]) {
                Ok(0) => return SessionEnd::Stopped,
                Ok(1) => return SessionEnd::Closed,
                Ok(2) => pipe.finish_read(),
                // The outbox has data: the top of the loop writes it.
                Ok(_) => continue,
                Err(e) => return SessionEnd::Io(e),
            }
        } else {
            pipe.start_read()
        };
        match read {
            Ok(ReadEnd::Data(len)) => {
                decoder.push(pipe.data(len));
                if let Err(e) = on_input(&mut decoder) {
                    return SessionEnd::Protocol(e);
                }
            }
            Ok(ReadEnd::Pending) => {}
            Ok(ReadEnd::Closed) => return SessionEnd::Closed,
            Err(e) => return SessionEnd::Io(e),
        }
    }
}
