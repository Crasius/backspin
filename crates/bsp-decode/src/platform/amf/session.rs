//! The decode contract on AMF's asynchronous component: what goes in with each send, when frames
//! come out, and what the drain and the flush do. The component is behind [`Engine`], so the
//! tests drive every status without a GPU; the real one is `super::runtime::Runtime`.
//!
//! - **Input.** One MP4 sample per `SubmitInput`, HEVC and H.264 turned into Annex B in place.
//!   After the open and after each flush the decoder header (the parameter sets, AV1's sequence
//!   header) goes in front of the next sample, in the same buffer, so the keyframe arrives with
//!   its headers as in an elementary stream. `AMF_NEED_MORE_INPUT` took the buffer without a
//!   frame yet, as AMD's `SimpleDecoder` and `FFmpeg`'s `amfdec` read it. `AMF_RESOLUTION_CHANGED`
//!   fails the session under a call that names it: the decoder was made for the open's size,
//!   and a clip of ours keeps one size per track.
//! - **Back pressure.** `AMF_INPUT_FULL` and `AMF_DECODER_NO_FREE_SURFACES` mean "take output
//!   first" (the decode guide, 2.3): the send collects one frame into its queue and submits
//!   again. `AMF_REPEAT` means the buffer held more than one frame: the send submits nothing
//!   until the component took the rest.
//! - **Output.** Each wanted frame is read back into host memory as it is taken (`Runtime`), an
//!   unwanted one is let go unread (`crate::decoder`, Asked before it is copied), so no AMF
//!   surface stays out and the component never runs dry of them because of us.
//! - **The drain** asks the component to give everything (`Drain`) and waits for each frame, up
//!   to `AMF_EOF`; the decode goes on with the next send without a flush (`QueryOutput` in the
//!   API reference: "after which input samples can continue to be submitted").
//! - **Waiting** polls `QueryOutput`, since AMF's decoder has no blocking query: it yields for
//!   the first 2 ms, then sleeps a millisecond per poll, and fails after 5 s (our bounds). The
//!   clock and the pause between two polls are the engine's, so a test steps them.

use std::collections::VecDeque;

use bsp_media::Frame;
use bsp_media::codec::nal;
use bsp_model::clip::VideoCodec;
use bsp_model::time::{TimeSpan, Timestamp};
use bsp_sdk::amf::amf_sys::{AMF_INPUT_FULL, AMF_NEED_MORE_INPUT, AMF_OK, AMF_REPEAT, AmfResult};

use super::failed;
use super::sys::{AMF_DECODER_NO_FREE_SURFACES, AMF_RESOLUTION_CHANGED};
use crate::decoder::{Decoded, Output, Session, Wanted};
use crate::error::DecodeError;
use crate::gpu::Backend;

/// What the component answered a `QueryOutput` with.
pub(crate) enum Polled<T> {
    /// A frame, still the component's.
    Frame(T),
    /// Nothing yet.
    NotYet,
    /// The drain is complete (`AMF_EOF`).
    End,
}

/// The decoder component as the session drives it (module doc).
pub(crate) trait Engine {
    /// A decoded frame as the component hands it out.
    type Picture;
    /// `SubmitInput` of a buffer holding `bytes` whose frame comes out with `pts`, or of nothing
    /// after `AMF_REPEAT`. The status as the component gave it; `Err` when no buffer was had.
    fn submit(&mut self, input: Option<(&[u8], i64)>) -> Result<AmfResult, DecodeError>;
    /// `QueryOutput`.
    fn query(&mut self) -> Result<Polled<Self::Picture>, DecodeError>;
    /// The pts `picture`'s sample was sent with.
    fn pts(picture: &Self::Picture) -> i64;
    /// Reads `picture` back into host memory.
    fn read(&mut self, picture: Self::Picture) -> Result<Frame, DecodeError>;
    fn drain(&mut self) -> AmfResult;
    fn flush(&mut self) -> AmfResult;
    /// The time the waits are bounded by.
    fn now(&self) -> Timestamp;
    /// Lets the component work before the next `QueryOutput` (module doc, Waiting).
    fn pause(&mut self, pause: Pause);
}

/// A pause between two polls (module doc, Waiting).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pause {
    Yield,
    /// A millisecond.
    Sleep,
}

/// The call a stream whose picture size changes is refused under (module doc, Input).
const RESIZED: &str = "AMFComponent::SubmitInput (the picture size changed)";

/// Polls before the wait sleeps, and how long it waits at most (module doc, Waiting).
const SPIN: TimeSpan = TimeSpan::from_millis(2);
const PATIENCE: TimeSpan = TimeSpan::from_secs(5);

/// One stream on AMF (module doc).
pub(crate) struct AmfSession<E> {
    engine: E,
    codec: VideoCodec,
    /// The decoder header, put in front of the first sample after a prime.
    header: Vec<u8>,
    primed: bool,
    /// The bytes of one submit: the header and the sample.
    input: Vec<u8>,
    ready: VecDeque<Output>,
    /// Samples sent whose frame has not come out.
    pending: usize,
    /// `Drain` was called and `AMF_EOF` not yet seen.
    draining: bool,
}

impl<E: Engine> AmfSession<E> {
    pub(super) fn new(engine: E, codec: VideoCodec) -> Self {
        Self {
            engine,
            codec,
            header: Vec::new(),
            primed: false,
            input: Vec::new(),
            ready: VecDeque::new(),
            pending: 0,
            draining: false,
        }
    }

    /// Takes what the component answers, without waiting; `true` when something came.
    fn take(&mut self, wanted: Wanted<'_>) -> Result<bool, DecodeError> {
        match self.engine.query()? {
            Polled::Frame(picture) => {
                self.pending = self.pending.saturating_sub(1);
                let pts = E::pts(&picture);
                self.ready.push_back(if wanted(pts) {
                    Output::of(Decoded::Host(self.engine.read(picture)?))
                } else {
                    Output::unwanted(pts)
                });
                Ok(true)
            }
            Polled::NotYet => Ok(false),
            Polled::End => {
                self.draining = false;
                self.pending = 0;
                Ok(true)
            }
        }
    }

    /// Waits until the component answers with a frame or the drain's end (module doc, Waiting).
    fn wait(&mut self, wanted: Wanted<'_>) -> Result<(), DecodeError> {
        let started = self.engine.now();
        loop {
            if self.take(wanted)? {
                return Ok(());
            }
            let elapsed = self.engine.now().since(started);
            if elapsed > PATIENCE {
                tracing::warn!(pending = self.pending, "decode: AMF gave no frame in time");
                return Err(failed("AMFComponent::QueryOutput", AMF_REPEAT));
            }
            self.engine.pause(if elapsed < SPIN { Pause::Yield } else { Pause::Sleep });
        }
    }

    /// Submits the bytes in `self.input` (module doc, Back pressure).
    fn submit(&mut self, pts: i64, wanted: Wanted<'_>) -> Result<(), DecodeError> {
        let mut status = self.engine.submit(Some((&self.input, pts)))?;
        loop {
            match status {
                AMF_OK | AMF_NEED_MORE_INPUT => return Ok(()),
                AMF_RESOLUTION_CHANGED => {
                    tracing::warn!("decode: AMF reports a new picture size inside the stream");
                    return Err(failed(RESIZED, AMF_RESOLUTION_CHANGED));
                }
                AMF_REPEAT => {
                    status = self.engine.submit(None)?;
                    if status == AMF_REPEAT {
                        self.wait(wanted)?;
                    }
                }
                AMF_INPUT_FULL | AMF_DECODER_NO_FREE_SURFACES => {
                    self.wait(wanted)?;
                    status = self.engine.submit(Some((&self.input, pts)))?;
                }
                other => return Err(failed("AMFComponent::SubmitInput", other)),
            }
        }
    }
}

impl<E: Engine> Session for AmfSession<E> {
    fn prime(&mut self, header: &[u8]) -> Result<(), DecodeError> {
        if self.header != header {
            self.header.clear();
            self.header.extend_from_slice(header);
        }
        self.primed = true;
        Ok(())
    }

    fn send(&mut self, sample: &mut [u8], pts: i64, wanted: Wanted<'_>) -> Result<(), DecodeError> {
        if self.codec != VideoCodec::Av1 {
            nal::to_annex_b(sample).map_err(|error| {
                tracing::warn!(%error, "decode: a sample's NAL lengths do not add up");
                DecodeError::Failed {
                    backend: Backend::Amf,
                    call: "the sample's NAL units",
                    code: 0,
                }
            })?;
        }
        // The drain must end before more input goes in (the API reference, `Drain`).
        while self.draining {
            self.wait(wanted)?;
        }
        self.input.clear();
        if std::mem::take(&mut self.primed) {
            self.input.extend_from_slice(&self.header);
        }
        self.input.extend_from_slice(sample);
        self.submit(pts, wanted)?;
        self.pending += 1;
        Ok(())
    }

    fn receive(&mut self, wanted: Wanted<'_>) -> Result<Option<Output>, DecodeError> {
        if self.ready.is_empty() && self.pending > 0 {
            self.take(wanted)?;
        }
        Ok(self.ready.pop_front())
    }

    fn drain(&mut self, wanted: Wanted<'_>) -> Result<Option<Output>, DecodeError> {
        if self.ready.is_empty() && self.pending > 0 {
            if !self.draining {
                match self.engine.drain() {
                    AMF_OK => self.draining = true,
                    status => return Err(failed("AMFComponent::Drain", status)),
                }
            }
            while self.ready.is_empty() && self.draining {
                self.wait(wanted)?;
            }
        }
        Ok(self.ready.pop_front())
    }

    fn flush(&mut self) -> Result<(), DecodeError> {
        self.ready.clear();
        self.pending = 0;
        self.draining = false;
        match self.engine.flush() {
            AMF_OK => Ok(()),
            status => Err(failed("AMFComponent::Flush", status)),
        }
    }
}

#[cfg(test)]
mod tests {
    use bsp_sdk::amf::amf_sys::{AMF_EOF, AMF_INPUT_FULL};

    use super::*;
    use crate::decoder::EVERY;
    use crate::host::HostPicture;

    fn frame(pts: i64) -> Frame {
        let picture = HostPicture {
            width: 2,
            height: 2,
            bit_depth: 8,
            full_chroma: false,
            pts,
            data: vec![0; 6],
        };
        picture.into_frame().unwrap()
    }

    /// A component that decodes each buffer into a frame of its pts after `delay` more buffers
    /// (or at the drain), and refuses input while `full` frames wait to be taken.
    #[derive(Default)]
    struct Fake {
        delay: usize,
        /// Frames the component holds before it answers `full`.
        full: Option<(usize, AmfResult)>,
        /// Answer `AMF_REPEAT` to each buffer once (it held two frames).
        repeat: bool,
        repeated: bool,
        /// What a taken buffer answers: `AMF_OK` (the default, 0) or another status.
        taken: AmfResult,
        inputs: Vec<Vec<u8>>,
        held: VecDeque<i64>,
        out: VecDeque<i64>,
        draining: bool,
        drains: usize,
        flushes: usize,
        /// Polls answered with nothing before the next frame or end is ready.
        busy: usize,
        /// The pauses taken, each a millisecond long.
        pauses: Vec<Pause>,
        /// The frames read back.
        read: Vec<i64>,
    }

    impl Engine for Fake {
        type Picture = i64;

        fn pts(picture: &i64) -> i64 {
            *picture
        }

        fn read(&mut self, picture: i64) -> Result<Frame, DecodeError> {
            self.read.push(picture);
            Ok(frame(picture))
        }

        fn submit(&mut self, input: Option<(&[u8], i64)>) -> Result<AmfResult, DecodeError> {
            let Some((bytes, pts)) = input else {
                return Ok(if std::mem::take(&mut self.repeated) { AMF_OK } else { AMF_REPEAT });
            };
            if let Some((frames, status)) = self.full
                && self.out.len() >= frames
            {
                return Ok(status);
            }
            self.inputs.push(bytes.to_vec());
            self.held.push_back(pts);
            while self.held.len() > self.delay {
                self.out.extend(self.held.pop_front());
            }
            if self.repeat {
                self.repeated = true;
                return Ok(AMF_REPEAT);
            }
            Ok(self.taken)
        }

        fn query(&mut self) -> Result<Polled<i64>, DecodeError> {
            if self.busy > 0 {
                self.busy -= 1;
                return Ok(Polled::NotYet);
            }
            if let Some(pts) = self.out.pop_front() {
                return Ok(Polled::Frame(pts));
            }
            if self.draining {
                if let Some(pts) = self.held.pop_front() {
                    return Ok(Polled::Frame(pts));
                }
                self.draining = false;
                return Ok(Polled::End);
            }
            Ok(Polled::NotYet)
        }

        fn drain(&mut self) -> AmfResult {
            self.drains += 1;
            self.draining = true;
            AMF_OK
        }

        fn flush(&mut self) -> AmfResult {
            self.flushes += 1;
            self.held.clear();
            self.out.clear();
            AMF_OK
        }

        fn now(&self) -> Timestamp {
            let paused = i64::try_from(self.pauses.len()).unwrap();
            Timestamp::from_hns(0) + TimeSpan::from_millis(paused)
        }

        fn pause(&mut self, pause: Pause) {
            self.pauses.push(pause);
        }
    }

    fn on(fake: Fake) -> AmfSession<Fake> {
        AmfSession::new(fake, VideoCodec::Av1)
    }

    fn pts(output: Option<Output>) -> Option<i64> {
        output.map(|output| output.pts)
    }

    #[test]
    fn the_header_goes_in_front_of_the_first_sample_after_each_prime() {
        let mut session = on(Fake::default());
        session.prime(b"HDR").unwrap();
        session.send(&mut b"key".to_vec(), 0, EVERY).unwrap();
        session.send(&mut b"p".to_vec(), 1, EVERY).unwrap();
        session.flush().unwrap();
        session.prime(b"HDR").unwrap();
        session.send(&mut b"key2".to_vec(), 5, EVERY).unwrap();
        let inputs: Vec<&[u8]> = session.engine.inputs.iter().map(Vec::as_slice).collect();
        assert_eq!(inputs, [&b"HDRkey"[..], b"p", b"HDRkey2"]);
        assert_eq!(session.engine.flushes, 1);
    }

    #[test]
    fn held_frames_come_out_by_receive_as_they_are_ready_and_the_rest_at_the_drain() {
        let mut session = on(Fake { delay: 2, ..Fake::default() });
        session.prime(&[]).unwrap();
        let mut got = Vec::new();
        for index in 0..5 {
            session.send(&mut [1], index, EVERY).unwrap();
            while let Some(pts) = pts(session.receive(EVERY).unwrap()) {
                got.push(pts);
            }
        }
        assert_eq!(got, [0, 1, 2]);
        while let Some(pts) = pts(session.drain(EVERY).unwrap()) {
            got.push(pts);
        }
        assert_eq!(got, [0, 1, 2, 3, 4]);
        assert_eq!(session.engine.drains, 1, "one Drain for the whole drain");
        // After the drain's end the decode goes on without a flush.
        session.send(&mut [1], 5, EVERY).unwrap();
        assert_eq!(pts(session.drain(EVERY).unwrap()), Some(5));
        assert_eq!(pts(session.drain(EVERY).unwrap()), None);
    }

    #[test]
    fn a_full_input_or_no_free_surfaces_takes_a_frame_first_and_submits_again() {
        for status in [AMF_INPUT_FULL, AMF_DECODER_NO_FREE_SURFACES] {
            let mut session = on(Fake { full: Some((1, status)), ..Fake::default() });
            session.prime(&[]).unwrap();
            for index in 0..4 {
                session.send(&mut [u8::try_from(index).unwrap()], index, EVERY).unwrap();
            }
            // Every sample went in once; the frames the sends took first wait in order.
            assert_eq!(session.engine.inputs.len(), 4, "{status}");
            let mut got = Vec::new();
            while let Some(pts) = pts(session.drain(EVERY).unwrap()) {
                got.push(pts);
            }
            assert_eq!(got, [0, 1, 2, 3], "{status}");
        }
    }

    #[test]
    fn only_a_wanted_frame_is_read_back_also_when_a_full_input_takes_it_out() {
        let mut session = on(Fake { full: Some((1, AMF_INPUT_FULL)), ..Fake::default() });
        session.prime(&[]).unwrap();
        for index in 0..5 {
            session.send(&mut [1], index, &|pts| pts == 1).unwrap();
        }
        let mut got = Vec::new();
        while let Some(output) = session.drain(&|pts| pts == 4).unwrap() {
            got.push((output.pts, output.frame.is_some()));
        }
        assert_eq!(got, [(0, false), (1, true), (2, false), (3, false), (4, true)]);
        assert_eq!(session.engine.read, [1, 4]);
    }

    #[test]
    fn a_buffer_of_two_frames_is_finished_with_an_empty_submit() {
        let mut session = on(Fake { repeat: true, ..Fake::default() });
        session.prime(&[]).unwrap();
        session.send(&mut [1], 0, EVERY).unwrap();
        session.send(&mut [2], 1, EVERY).unwrap();
        assert_eq!(session.engine.inputs.len(), 2);
        assert!(!session.engine.repeated, "the rest was taken before the next sample");
    }

    #[test]
    fn a_failed_submit_names_its_call_and_a_flush_forgets_the_frames_in_flight() {
        let mut session = on(Fake { full: Some((0, AMF_EOF)), ..Fake::default() });
        session.prime(&[]).unwrap();
        let error = session.send(&mut [1], 0, EVERY).unwrap_err();
        assert_eq!(error, failed("AMFComponent::SubmitInput", AMF_EOF));

        let mut session = on(Fake { delay: 3, ..Fake::default() });
        session.prime(&[]).unwrap();
        session.send(&mut [1], 0, EVERY).unwrap();
        session.flush().unwrap();
        assert_eq!(pts(session.drain(EVERY).unwrap()), None, "nothing in flight after the flush");
        assert_eq!(session.engine.drains, 0);
    }

    /// Regression: `AMF_NEED_MORE_INPUT` (taken, no frame yet) failed the
    /// session; a new picture size failed it without saying so.
    #[test]
    fn need_more_input_is_taken_and_a_new_picture_size_fails_by_name() {
        let mut session = on(Fake { delay: 1, taken: AMF_NEED_MORE_INPUT, ..Fake::default() });
        session.prime(&[]).unwrap();
        session.send(&mut [1], 0, EVERY).unwrap();
        session.send(&mut [2], 1, EVERY).unwrap();
        assert_eq!(session.engine.inputs.len(), 2, "each buffer went in once");
        let mut got = Vec::new();
        while let Some(pts) = pts(session.drain(EVERY).unwrap()) {
            got.push(pts);
        }
        assert_eq!(got, [0, 1]);

        let mut session = on(Fake { taken: AMF_RESOLUTION_CHANGED, ..Fake::default() });
        session.prime(&[]).unwrap();
        let error = session.send(&mut [1], 0, EVERY).unwrap_err();
        assert_eq!(error, failed(RESIZED, AMF_RESOLUTION_CHANGED));
    }

    #[test]
    fn a_wait_yields_then_sleeps_and_fails_once_its_patience_ran_out() {
        let mut session = on(Fake { delay: 1, ..Fake::default() });
        session.prime(&[]).unwrap();
        session.send(&mut [1], 0, EVERY).unwrap();
        session.engine.busy = 4;
        assert_eq!(pts(session.drain(EVERY).unwrap()), Some(0));
        assert_eq!(session.engine.pauses, [Pause::Yield, Pause::Yield, Pause::Sleep, Pause::Sleep]);

        let mut session = on(Fake { delay: 1, ..Fake::default() });
        session.prime(&[]).unwrap();
        session.send(&mut [1], 0, EVERY).unwrap();
        session.engine.busy = usize::MAX;
        let error = session.drain(EVERY).map(drop).unwrap_err();
        assert_eq!(error, failed("AMFComponent::QueryOutput", AMF_REPEAT));
        assert!(session.engine.now() > Timestamp::from_hns(0) + PATIENCE);
    }

    #[test]
    fn hevc_and_h264_samples_go_in_as_annex_b() {
        let mut session = AmfSession::new(Fake::default(), VideoCodec::Hevc);
        session.prime(&[0, 0, 0, 1, 0x40]).unwrap();
        session.send(&mut [0, 0, 0, 2, 0x26, 0x01], 0, EVERY).unwrap();
        assert_eq!(session.engine.inputs[0], [0, 0, 0, 1, 0x40, 0, 0, 0, 1, 0x26, 0x01]);
    }
}
