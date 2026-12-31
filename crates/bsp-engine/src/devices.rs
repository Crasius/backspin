//! The devices the settings offer: capture endpoints for the microphone and GPUs with the codecs
//! their encoder offers.
//!
//! - **Microphones** come from bsp-audio's endpoint list, the communications default marked.
//! - **GPUs** come from bsp-gpu's adapter list, the one the recorder takes when the settings name
//!   none marked (`GpuInfo::is_default`). Which backend records on one and which codecs it
//!   encodes ([`Answers`]) is asked once per card and driver version
//!   (`bsp_encode::encode_support`, the vendor's native SDK; for NVENC a session that is opened,
//!   asked and closed without an encoder) and kept in `encoders.json` in the local data folder.
//!   The answers are read when somebody wants the list, never at the start: to ask a card loads
//!   its whole driver into the process, which then stays, and a recorder in the tray needs none.
//!   The adapter a session runs on is not asked again (encoder sessions are a shared resource the
//!   game's stream may need): it reports what the session asked at its start
//!   ([`EncoderHealth::asked`]). A session asks its own card at each start and never trusts
//!   the file.
//! - **4:4:4** is what a card records and plays: of what its encoder takes, what its decoder takes too
//!   ([`played`]), since a clip plays on a graphics card alone. Both are asked at the same moment, so
//!   nobody else keeps an answer.
//! - **An answer names its card** ([`Asked`]). A session may go on another card than it started on,
//!   after a loss or a resume; what it asked counts, here and in the file, for the card and the
//!   driver that answered and for no other.
//! - **The codec test**'s verdicts are the recorder's ([`Devices::set_tested`]); they are laid over
//!   each answer when it is given, so a new one counts for the list and for the next session.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use bsp_decode::DecodeError;
use bsp_gpu::{Adapter, AdapterChoice, AdapterInfo, GpuDevice, GpuError};
use bsp_model::control::codec_test::TestedGpu;
use bsp_model::control::{DeviceInfo, EncodeSupport, FullChroma, GpuInfo};
use bsp_model::settings::GpuChoice;
use bsp_store::json_file;
use serde::{Deserialize, Serialize};

use crate::frame::encode::EncoderHealth;

/// What a card is asked, counted up when that changes: what was answered to another question is asked
/// anew. 1: 4:4:4 is what the card's decoder plays too.
const QUESTION: u32 = 1;

/// What one card with one driver answered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Answer {
    gpu: String,
    driver: u64,
    /// The [`QUESTION`]; 0 in a file from before it was counted.
    #[serde(default)]
    question: u32,
    encode: EncodeSupport,
}

/// What an encoder answered a session, and the card and the driver it is of (module doc, An answer
/// names its card).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Asked {
    pub(crate) luid: u64,
    pub(crate) driver: u64,
    pub(crate) encode: EncodeSupport,
}

/// The cards' answers (module doc, GPUs): one entry per card name, so bounded by the GPUs this PC
/// ever had; at rest it holds nothing until somebody asked for the list.
#[derive(Default)]
struct Answers {
    /// `None` keeps them in memory alone (the tests).
    file: Option<PathBuf>,
    known: Option<Vec<Answer>>,
}

impl Answers {
    /// The answers, from the file the first time. A damaged file is an empty list.
    fn known(&mut self) -> &mut Vec<Answer> {
        self.known.get_or_insert_with(|| {
            let Some(file) = &self.file else { return Vec::new() };
            let mut loaded = json_file::load_json::<Vec<Answer>>(file);
            loaded.value.retain(|own| own.question == QUESTION);
            if let Some(note) = loaded.note {
                tracing::warn!("encoders.json: {note:?}; the cards are asked again");
            }
            loaded.value
        })
    }

    fn of(&mut self, adapter: &AdapterInfo) -> Option<EncodeSupport> {
        let about = |own: &&Answer| own.gpu == adapter.name && own.driver == adapter.driver;
        self.known().iter().find(about).map(|own| own.encode)
    }

    /// Keeps what `adapter`'s encoder answered in place of an older driver's answer. An answer
    /// without a codec, or by a driver Windows names no version of, may be another one tomorrow
    /// and stays out of the file.
    fn keep(&mut self, adapter: &AdapterInfo, encode: EncodeSupport) {
        if self.of(adapter) == Some(encode) {
            return;
        }
        let (gpu, driver) = (adapter.name.clone(), adapter.driver);
        let known = self.known();
        known.retain(|own| own.gpu != gpu);
        known.push(Answer { gpu, driver, question: QUESTION, encode });
        let lasts = |own: &&Answer| own.driver != 0 && own.encode.offered().next().is_some();
        let lasting: Vec<Answer> = known.iter().filter(lasts).cloned().collect();
        if let Some(file) = &self.file
            && let Err(error) = json_file::save_json(file, &lasting)
        {
            tracing::warn!("encoders.json was not saved, so the cards are asked again: {error}");
        }
    }
}

#[derive(Default)]
pub(crate) struct Devices {
    answers: Mutex<Answers>,
    /// The encoder's state of the running session.
    active: Mutex<Option<Arc<EncoderHealth>>>,
    /// Bounded by the GPUs this PC ever had, one entry each.
    tested: Mutex<Vec<TestedGpu>>,
}

/// The name and the driver version of the GPU the recorder records on with the settings' `gpu`,
/// without opening a device on it.
///
/// # Errors
///
/// When Windows names no such hardware adapter.
pub fn recording_gpu(gpu: Option<&GpuChoice>) -> Result<(String, u64), GpuError> {
    let adapter = Adapter::find(AdapterChoice::of_setting(gpu))?;
    Ok((adapter.info().name.clone(), adapter.info().driver))
}

/// The capture endpoints the microphone setting can choose.
pub(crate) fn audio() -> Vec<DeviceInfo> {
    bsp_audio::list_capture_devices().unwrap_or_else(|error| {
        tracing::warn!("the capture endpoints could not be listed: {error}");
        Vec::new()
    })
}

impl Devices {
    /// Devices whose cards' answers are kept in `file` (module doc, GPUs).
    pub(crate) fn kept_in(file: PathBuf) -> Self {
        let answers = Answers { file: Some(file), known: None };
        Self { answers: Mutex::new(answers), ..Self::default() }
    }

    pub(crate) fn gpus(&self) -> Vec<GpuInfo> {
        let adapters = bsp_gpu::list_adapters().unwrap_or_else(|error| {
            tracing::warn!("the GPUs could not be listed: {error}");
            Vec::new()
        });
        let default = Adapter::find(AdapterChoice::of_setting(None))
            .map(|adapter| adapter.info().luid)
            .map_err(|error| tracing::warn!("the high-performance GPU is not known: {error}"))
            .ok();
        adapters
            .into_iter()
            .map(|adapter| {
                let encode = self.with_tests(self.offered(&adapter, ask), &adapter);
                GpuInfo {
                    luid: adapter.luid,
                    name: adapter.name,
                    dedicated_memory: adapter.dedicated_memory,
                    encode,
                    is_default: default == Some(adapter.luid),
                }
            })
            .collect()
    }

    /// A session started (`Some`) or stopped (`None`).
    pub(crate) fn set_active(&self, active: Option<Arc<EncoderHealth>>) {
        *self.active.lock().unwrap_or_else(PoisonError::into_inner) = active;
    }

    /// What `adapter`'s encoder offers: what the running session asked of this card, else the kept
    /// answer, else what `ask` learns from the card (module doc, An answer names its card).
    pub(crate) fn offered(
        &self,
        adapter: &AdapterInfo,
        ask: impl FnOnce(u64) -> Result<EncodeSupport, String>,
    ) -> EncodeSupport {
        let active = self.active.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let asked = active
            .map(|health| health.asked())
            .filter(|asked| (asked.luid, asked.driver) == (adapter.luid, adapter.driver));
        match asked {
            Some(Asked { encode, .. }) => {
                self.answers().keep(adapter, encode);
                encode
            }
            None => self.answer(adapter, ask),
        }
    }

    /// What the recorder's codec test found so far.
    pub(crate) fn set_tested(&self, tested: &[TestedGpu]) {
        tested.clone_into(&mut self.tested.lock().unwrap_or_else(PoisonError::into_inner));
    }

    /// `asked`, the answer of `adapter`'s encoder, with what the codec test found there.
    pub(crate) fn with_tests(&self, asked: EncodeSupport, adapter: &AdapterInfo) -> EncodeSupport {
        let known = self.tested.lock().unwrap_or_else(PoisonError::into_inner);
        let tests = TestedGpu::tests_of(&known, &adapter.name, adapter.driver);
        EncodeSupport { tests, ..asked }
    }

    fn answers(&self) -> std::sync::MutexGuard<'_, Answers> {
        self.answers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What `adapter`'s encoder offers: the kept answer, else what `ask` learns from the card.
    fn answer(
        &self,
        adapter: &AdapterInfo,
        ask: impl FnOnce(u64) -> Result<EncodeSupport, String>,
    ) -> EncodeSupport {
        // Held across the question: a second caller waits for the answer instead of asking again.
        let mut answers = self.answers();
        if let Some(kept) = answers.of(adapter) {
            return kept;
        }
        let answered = ask(adapter.luid).unwrap_or_else(|error| {
            tracing::info!("no hardware encoder on adapter {:#x}: {error:?}", adapter.luid);
            EncodeSupport::default()
        });
        answers.keep(adapter, answered);
        answered
    }
}

/// Asks the encoder of the card `luid`, on a device of its own.
fn ask(luid: u64) -> Result<EncodeSupport, String> {
    let device = GpuDevice::new(AdapterChoice::Luid(luid)).map_err(|error| error.to_string())?;
    asked_of(&Arc::new(device)).map_err(|error| error.to_string())
}

/// What the card of `device` offers: its encoder, through its vendor's native SDK, and for 4:4:4 its
/// decoder (module doc, 4:4:4).
pub(crate) fn asked_of(device: &Arc<GpuDevice>) -> Result<EncodeSupport, bsp_encode::EncodeError> {
    let encode = bsp_encode::encode_support(device.device())?;
    Ok(played(encode, || bsp_decode::full_chroma(device)))
}

/// `encode` with the 4:4:4 that `plays` names too; a decoder that cannot be asked plays none. It is not
/// asked where the encoder takes none.
fn played(
    encode: EncodeSupport,
    plays: impl FnOnce() -> Result<FullChroma, DecodeError>,
) -> EncodeSupport {
    if !encode.full_chroma.any() {
        return encode;
    }
    let plays = plays().unwrap_or_else(|error| {
        tracing::warn!("no 4:4:4: the card's decoder was not asked: {error}");
        FullChroma::default()
    });
    EncodeSupport { full_chroma: encode.full_chroma.both(plays), ..encode }
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::VideoCodec;
    use bsp_model::control::CodecSupport;
    use bsp_model::units::ByteSize;

    use super::*;

    fn card(name: &str, driver: u64) -> AdapterInfo {
        AdapterInfo {
            name: name.to_owned(),
            luid: 7,
            vendor: 0x10de,
            device: 0x2b85,
            dedicated_memory: ByteSize::from_gib(8),
            driver,
        }
    }

    fn av1() -> EncodeSupport {
        EncodeSupport { av1: CodecSupport::TenBit, ..EncodeSupport::default() }
    }

    fn never(_: u64) -> Result<EncodeSupport, String> {
        unreachable!("a kept answer asks no card")
    }

    /// Opening the settings loads a card's driver into the recorder for good, so each start
    /// answers from the last one's file; a new driver or an answer without a codec is asked again.
    #[test]
    fn a_card_is_asked_once_per_driver_across_starts() {
        let dir = std::env::temp_dir().join(format!("bsp-engine-encoders-{}", std::process::id()));
        let file = dir.join("encoders.json");
        let hevc = EncodeSupport { hevc: CodecSupport::EightBit, ..EncodeSupport::default() };
        let first = Devices::kept_in(file.clone());
        assert!(!file.exists(), "nothing is read or written before somebody asks");
        assert_eq!(first.answer(&card("A", 1), |_| Ok(av1())), av1());
        assert_eq!(first.answer(&card("B", 1), |_| Ok(hevc)), hevc);
        assert_eq!(first.answer(&card("C", 1), |_| Err("no driver".to_owned())), nothing());

        let second = Devices::kept_in(file.clone());
        assert_eq!(second.answer(&card("A", 1), never), av1());
        assert_eq!(second.answer(&card("B", 1), never), hevc);
        assert_eq!(second.answer(&card("C", 1), |_| Ok(av1())), av1(), "a failure is not kept");
        assert_eq!(second.answer(&card("A", 2), |_| Ok(hevc)), hevc, "a new driver is asked");

        let third = Devices::kept_in(file.clone());
        assert_eq!(third.answer(&card("A", 2), never), hevc);
        assert_eq!(third.answer(&card("C", 1), never), av1());
        // What was answered before the decoder was asked too says nothing any more.
        let older = std::fs::read_to_string(&file).unwrap().replace("\"question\": 1", "\"q\": 1");
        std::fs::write(&file, older).unwrap();
        let updated = Devices::kept_in(file.clone());
        assert_eq!(updated.answer(&card("A", 2), |_| Ok(av1())), av1(), "asked again");
        std::fs::write(&file, "{ no list").unwrap();
        let damaged = Devices::kept_in(file);
        assert_eq!(damaged.answer(&card("A", 2), |_| Ok(av1())), av1());
        let _absent = std::fs::remove_dir_all(dir);
    }

    /// A clip nobody can play is never recorded: 4:4:4 needs both, and the decoder is asked only where
    /// its answer counts.
    #[test]
    fn full_chroma_is_what_the_encoder_takes_and_the_decoder_plays() {
        let (hevc, h264) = (CodecSupport::TenBit, CodecSupport::EightBit);
        let encode = EncodeSupport {
            full_chroma: FullChroma { hevc, h264, ..FullChroma::default() },
            ..av1()
        };
        let plays = FullChroma { hevc, ..FullChroma::default() };
        let both = EncodeSupport { full_chroma: plays, ..encode };
        assert_eq!(played(encode, || Ok(plays)), both);
        assert_eq!(played(encode, || Err(DecodeError::NoAdapter)), av1(), "no guess");
        assert_eq!(played(av1(), || unreachable!("the encoder takes none")), av1());
    }

    /// Regression: a session that went on another card kept the first one's answers, and the
    /// settings' list saved them under the second one's name for good.
    #[test]
    fn what_a_session_asked_counts_for_the_card_and_the_driver_that_answered() {
        let dir = std::env::temp_dir().join(format!("bsp-engine-asked-{}", std::process::id()));
        let file = dir.join("encoders.json");
        let hevc = EncodeSupport { hevc: CodecSupport::EightBit, ..EncodeSupport::default() };
        let [own, updated] = [1, 2].map(|driver| card("A", driver));
        let other = AdapterInfo { luid: 8, ..card("B", 1) };
        let health = Arc::new(EncoderHealth::default());
        health.choose(VideoCodec::Av1, Asked { luid: own.luid, driver: 1, encode: av1() });

        let devices = Devices::kept_in(file.clone());
        devices.set_active(Some(Arc::clone(&health)));
        assert_eq!(devices.offered(&own, never), av1(), "the session's card is not asked again");
        assert_eq!(devices.offered(&other, |_| Ok(hevc)), hevc);
        let next = Devices::kept_in(file);
        assert_eq!((next.offered(&own, never), next.offered(&other, never)), (av1(), hevc));
        // A driver that came with the session still running answers for itself.
        next.set_active(Some(health));
        assert_eq!(next.offered(&updated, |_| Ok(hevc)), hevc);
        let _absent = std::fs::remove_dir_all(dir);
    }

    fn nothing() -> EncodeSupport {
        EncodeSupport::default()
    }
}
