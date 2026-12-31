//! One picture handed to a driver that the test plays: which calls come in which order, and what its
//! buffers hold.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use bsp_model::time::{ManualClock, Timestamp, WallTime};
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG};

use super::*;
use crate::stream::Slice;

const NAMES: [(D3D11_VIDEO_DECODER_BUFFER_TYPE, &str); 4] = [
    (D3D11_VIDEO_DECODER_BUFFER_PICTURE_PARAMETERS, "parameters"),
    (D3D11_VIDEO_DECODER_BUFFER_INVERSE_QUANTIZATION_MATRIX, "matrices"),
    (D3D11_VIDEO_DECODER_BUFFER_BITSTREAM, "stream"),
    (D3D11_VIDEO_DECODER_BUFFER_SLICE_CONTROL, "slices"),
];

fn name(kind: D3D11_VIDEO_DECODER_BUFFER_TYPE) -> &'static str {
    NAMES.iter().find(|(own, _)| *own == kind).unwrap().1
}

type Log = Rc<RefCell<Vec<String>>>;

struct Played {
    log: Log,
    clock: ManualClock,
    /// What the next begins answer; then they succeed.
    begins: RefCell<VecDeque<HRESULT>>,
    /// How long the card takes to catch up.
    behind: TimeSpan,
    /// The buffer that does not go back.
    kept: Option<&'static str>,
    buffers: RefCell<Vec<(&'static str, Vec<u8>)>>,
}

impl Played {
    fn new() -> Self {
        Self {
            log: Log::default(),
            clock: ManualClock::new(Timestamp::from_hns(0), WallTime::from_unix_millis(0)),
            begins: RefCell::default(),
            behind: TimeSpan::ZERO,
            kept: None,
            buffers: RefCell::new(NAMES.map(|(_, name)| (name, vec![0xAA; 1024])).to_vec()),
        }
    }

    fn say(&self, what: impl Into<String>) {
        self.log.borrow_mut().push(what.into());
    }

    fn decode(&self, picture: &Picture, sample: &[u8]) -> Result<Left, DecodeError> {
        decode(self, &self.clock, picture, sample)
    }

    fn said(&self) -> String {
        self.log.borrow().join(" ")
    }
}

/// Says when the context is left.
#[derive(Debug)]
struct Left(Log);

impl Drop for Left {
    fn drop(&mut self) {
        self.0.borrow_mut().push("leave".to_owned());
    }
}

impl Driver for Played {
    type Held = Left;

    fn hold(&self) -> Left {
        self.say("hold");
        Left(Rc::clone(&self.log))
    }

    fn begin(&self) -> windows::core::Result<()> {
        self.say("begin");
        self.begins.borrow_mut().pop_front().map_or(Ok(()), |code| Err(code.into()))
    }

    fn follow(&self, patience: TimeSpan) -> Result<(), DecodeError> {
        self.say("follow");
        assert_eq!(patience, PATIENCE);
        Ok(())
    }

    fn catch_up(&self, patience: TimeSpan) -> Result<(), DecodeError> {
        self.say("wait");
        assert!(patience > TimeSpan::ZERO && patience <= PATIENCE);
        self.clock.advance(self.behind.min(patience));
        Ok(())
    }

    fn rest(&self) {
        self.say("rest");
        self.clock.advance(TimeSpan::from_secs(1));
    }

    fn map(&self, kind: D3D11_VIDEO_DECODER_BUFFER_TYPE) -> windows::core::Result<*mut [u8]> {
        let mut buffers = self.buffers.borrow_mut();
        let own = buffers.iter_mut().find(|(own, _)| *own == name(kind)).unwrap();
        Ok(own.1.as_mut_slice())
    }

    fn release(&self, kind: D3D11_VIDEO_DECODER_BUFFER_TYPE) -> windows::core::Result<()> {
        self.say(name(kind));
        if self.kept == Some(name(kind)) { Err(E_FAIL.into()) } else { Ok(()) }
    }

    fn submit(&self, buffers: &[D3D11_VIDEO_DECODER_BUFFER_DESC]) -> windows::core::Result<()> {
        let sizes = buffers.iter().map(|own| format!("{}={}", name(own.BufferType), own.DataSize));
        self.say(format!("submit[{}]", sizes.collect::<Vec<_>>().join(",")));
        Ok(())
    }

    fn end(&self) -> windows::core::Result<()> {
        self.say("end");
        Ok(())
    }
}

/// An AV1 picture of two tiles, 3 and 200 bytes of `sample` from byte 1 on.
fn picture() -> (Picture, Vec<u8>) {
    let slice = |start: usize, end: usize, tile| Slice { bytes: start..end, tile };
    let picture = Picture {
        parameters: Parameters::Av1(Plain::zeroed()),
        matrices: None,
        slices: vec![slice(1, 4, (0, 0)), slice(4, 204, (0, 1))],
        slot: 0,
    };
    (picture, (0..=250).collect())
}

#[test]
fn the_context_is_held_from_the_begin_to_the_copy_and_never_while_a_busy_driver_is_waited_for() {
    let driver = Played::new();
    driver.begins.borrow_mut().extend([E_PENDING, D3DERR_WASSTILLDRAWING]);
    let (picture, sample) = picture();
    let held = driver.decode(&picture, &sample).unwrap();
    driver.say("copy");
    drop(held);
    // 256: 203 bytes of tiles, padded. 40: two entries.
    let submitted = "submit[parameters=912,stream=256,slices=40]";
    let submitted =
        submitted.replace("912", &size_of::<super::super::dxva::Av1Parameters>().to_string());
    let submitted = submitted.replace("40", &(2 * size_of::<Av1Tile>()).to_string());
    let once = "hold begin leave";
    assert_eq!(
        driver.said(),
        format!(
            "follow {once} wait {once} rest hold begin parameters stream slices {submitted} end copy leave"
        )
    );
}

#[test]
fn a_driver_that_stays_busy_fails_after_a_time_and_another_error_at_once() {
    let mut driver = Played::new();
    driver.behind = TimeSpan::from_millis(1_400);
    driver.begins.borrow_mut().extend([E_PENDING; 50]);
    let (picture, sample) = picture();
    assert!(driver.decode(&picture, &sample).is_err());
    let count = |what| driver.said().matches(what).count();
    assert_eq!((count("wait"), count("rest")), (1, 2), "1.4 seconds and one twice, of 3");
    let driver = Played::new();
    driver.begins.borrow_mut().push_back(E_INVALIDARG);
    assert!(driver.decode(&picture, &sample).is_err());
    assert_eq!(driver.said(), "follow hold begin leave");
}

#[test]
fn a_buffer_that_was_not_given_back_fails_the_picture_before_it_is_submitted() {
    for (kept, before) in [
        ("parameters", "parameters"),
        ("stream", "parameters stream"),
        ("slices", "parameters stream slices"),
    ] {
        let mut driver = Played::new();
        driver.kept = Some(kept);
        let (picture, sample) = picture();
        assert!(driver.decode(&picture, &sample).is_err());
        assert_eq!(driver.said(), format!("follow hold begin {before} end leave"));
    }
    // A sample larger than the buffer: it goes back all the same.
    let driver = Played::new();
    driver.buffers.borrow_mut()[2].1.truncate(100);
    let (picture, sample) = picture();
    assert!(driver.decode(&picture, &sample).is_err());
    assert_eq!(driver.said(), "follow hold begin parameters stream end leave");
}

#[test]
fn tiles_lie_one_after_the_other_and_slices_behind_start_codes_padded_with_zeros() {
    let (_, sample) = picture();
    let mut buffer = vec![0xAA; 300];
    let (used, entries) =
        tiles(&mut buffer, [(&sample[1..4], (0, 0)), (&sample[4..204], (0, 1))].into_iter())
            .unwrap();
    assert_eq!(used, 256);
    assert_eq!(buffer[..203], sample[1..204]);
    assert!(buffer[203..256].iter().all(|byte| *byte == 0) && buffer[256] == 0xAA);
    let word = |at: usize| u32::from_le_bytes(entries[at..at + 4].try_into().unwrap());
    let second = size_of::<Av1Tile>();
    assert_eq!([word(0), word(4), word(second), word(second + 4)], [0, 3, 3, 200]);

    let (used, entries) =
        short_slices(&mut buffer, [&sample[1..4], &sample[4..14]].into_iter()).unwrap();
    assert_eq!(used, 128);
    assert_eq!(buffer[..6], [0, 0, 1, 1, 2, 3]);
    assert_eq!(buffer[6..9], [0, 0, 1]);
    assert_eq!(buffer[9..19], sample[4..14]);
    assert!(buffer[19..128].iter().all(|byte| *byte == 0));
    let word = |at: usize| u32::from_le_bytes(entries[at..at + 4].try_into().unwrap());
    let second = size_of::<ShortSlice>();
    // The padding belongs to the last one.
    assert_eq!([word(0), word(4), word(second), word(second + 4)], [0, 6, 6, 122]);
    assert!(short_slices(&mut buffer[..15], [&sample[1..14]].into_iter()).is_none());
}

#[test]
fn large_pictures_wait_for_the_card_sooner_than_small_ones() {
    let most = |width, height| under_way(FrameSize::new(width, height));
    assert_eq!(
        [most(3840, 2160), most(2560, 1440), most(1920, 1088), most(640, 368)],
        [4, 4, 7, 67]
    );
}
