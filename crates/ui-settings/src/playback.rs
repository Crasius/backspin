//! What the player's hardware decoder plays in 4:4:4, for the Video card's 4:4:4 row, which shows
//! only where the GPU both records and plays it.
//!
//! - **Who knows what.** The recorder names the GPUs with their driver version and what their
//!   encoder takes (`Notice::Gpus`). What the decoder plays only the player can ask
//!   (`ui_player::hardware::full_chroma`, the shell passes it in [`crate::Setup::playback`]).
//! - **When it is asked.** Once per run, on a background worker, when the GPUs are known, the
//!   GPU that records encodes some 4:4:4, and the settings hold no answer about that GPU with
//!   that driver. A GPU whose encoder has no 4:4:4 is never asked: nothing could be offered.
//! - **Where the answer goes.** Into `Settings::playback`, saved with the settings, so the
//!   recorder reads it and the next start of the app asks nothing. A new driver version, or another
//!   decoder in the app, makes the stored answer stale and the question is asked again.
//! - **Until it answers**, and when the decoder cannot be asked, the row is hidden and the
//!   search does not find it; a stored 4:4:4 then records 4:2:0, which the recorder reports.

use std::sync::mpsc::{self, Receiver, TryRecvError};

use bsp_model::control::{AskedDecoder, FullChroma, GpuInfo, PlaybackSupport};
use bsp_model::settings::Settings;
use ui_base::runtime::Spawner;

use crate::logic::fields;

/// Asks the player's hardware decoder (module doc): the device's name and what it plays in
/// 4:4:4, or why it could not be asked.
pub type PlaybackProbe = fn() -> Result<(String, FullChroma), String>;

/// The question and its answer (module doc).
pub(crate) struct PlaybackCheck {
    probe: PlaybackProbe,
    spawner: Spawner,
    state: State,
}

enum State {
    NotAsked,
    Asking(Receiver<Result<(String, FullChroma), String>>),
    Done,
}

impl PlaybackCheck {
    pub(crate) fn new(probe: PlaybackProbe, spawner: Spawner) -> Self {
        Self { probe, spawner, state: State::NotAsked }
    }

    /// Asks when an answer is missing (module doc) and takes the answer once it is in: the
    /// answer to keep in `Settings::playback`, when there is a new one.
    pub(crate) fn poll(
        &mut self,
        settings: &Settings,
        gpus: Option<&[GpuInfo]>,
    ) -> Option<PlaybackSupport> {
        let gpus = gpus?;
        match &self.state {
            State::NotAsked => {
                if is_missing(settings, gpus) {
                    let (send, answer) = mpsc::channel();
                    let probe = self.probe;
                    self.spawner.spawn(move || {
                        // The page went away when nobody receives.
                        let _gone = send.send(probe());
                    });
                    self.state = State::Asking(answer);
                }
                None
            }
            State::Asking(answer) => match answer.try_recv() {
                Ok(answer) => {
                    self.state = State::Done;
                    kept(answer, gpus)
                }
                Err(TryRecvError::Disconnected) => {
                    self.state = State::Done;
                    None
                }
                Err(TryRecvError::Empty) => None,
            },
            State::Done => None,
        }
    }

    /// The question runs (the shots wait for it).
    pub(crate) const fn is_asking(&self) -> bool {
        matches!(self.state, State::Asking(_))
    }
}

/// Whether the GPU that records could record 4:4:4 and no answer says whether it plays it.
fn is_missing(settings: &Settings, gpus: &[GpuInfo]) -> bool {
    fields::gpu_of(settings, gpus).is_some_and(|gpu| {
        gpu.encode.full_chroma.any()
            && gpu.driver != 0
            && !settings.playback.iter().any(|answer| answer.is_about(&gpu.name, gpu.driver))
    })
}

/// The decoder's answer as the settings keep it: with the driver version of the GPU it names.
/// An answer about a device the recorder did not list, or one without a driver version, says
/// nothing about a GPU that records.
fn kept(answer: Result<(String, FullChroma), String>, gpus: &[GpuInfo]) -> Option<PlaybackSupport> {
    let (name, full_chroma) = answer.ok()?;
    let gpu = gpus.iter().find(|gpu| gpu.name == name && gpu.driver != 0)?;
    let asked = AskedDecoder::Windows;
    Some(PlaybackSupport { gpu: name, driver: gpu.driver, asked, full_chroma })
}

#[cfg(test)]
mod tests {
    use bsp_model::control::{CodecSupport, EncodeSupport};

    use super::*;

    fn gpu(name: &str, driver: u64, hevc: CodecSupport) -> GpuInfo {
        let full_chroma = FullChroma { hevc, ..FullChroma::default() };
        let encode =
            EncodeSupport { hevc: CodecSupport::TenBit, full_chroma, ..EncodeSupport::default() };
        GpuInfo {
            luid: 1,
            name: name.to_owned(),
            dedicated_memory: bsp_model::units::ByteSize::from_gib(8),
            encode,
            driver,
            is_default: true,
        }
    }

    #[test]
    fn the_decoder_is_asked_only_where_an_answer_could_offer_something_and_none_is_stored() {
        let plays = FullChroma { hevc: CodecSupport::TenBit, ..FullChroma::default() };
        let mut settings = Settings::default();
        let gpus = [gpu("GPU", 7, CodecSupport::TenBit)];
        assert!(is_missing(&settings, &gpus));
        assert!(!is_missing(&settings, &[gpu("GPU", 7, CodecSupport::No)]), "no 4:4:4 encoder");
        assert!(!is_missing(&settings, &[gpu("GPU", 0, CodecSupport::TenBit)]), "no version");
        assert!(!is_missing(&settings, &[]));

        let answer = kept(Ok(("GPU".to_owned(), plays)), &gpus).unwrap();
        let (name, asked) = ("GPU".to_owned(), AskedDecoder::Windows);
        assert_eq!(answer, PlaybackSupport { gpu: name, driver: 7, asked, full_chroma: plays });
        settings.playback.push(PlaybackSupport { asked: AskedDecoder::Vendor, ..answer.clone() });
        assert!(is_missing(&settings, &gpus), "another decoder said that");
        settings.playback.push(answer);
        assert!(!is_missing(&settings, &gpus), "answered for this driver");
        assert!(is_missing(&settings, &[gpu("GPU", 8, CodecSupport::TenBit)]), "a new driver");

        assert_eq!(kept(Ok(("Other".to_owned(), plays)), &gpus), None);
        assert_eq!(kept(Err("no driver".to_owned()), &gpus), None);
    }
}
