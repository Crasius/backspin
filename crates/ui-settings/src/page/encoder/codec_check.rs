//! The Codec test row: records a short test picture in each codec and plays it back, because a
//! driver can offer a codec and still fail it, which the user would learn from a lost clip.
//!
//! The shell hands over the probe ([`crate::Setup::check_codec`]), which runs one codec in a
//! process of its own; here a worker asks for one codec after another. The probe reads the graphics
//! card from the saved settings, so a test waits for a save that is under way, and another card
//! makes its results void. They are not kept over a restart: a driver update changes them.
//!
//! A codec in use that failed is a warning under the Codec row, with the best one that worked as
//! its button (`logic::fields`).

use std::sync::mpsc::{self, Receiver, TryRecvError};

use bsp_i18n::t;
use bsp_ipc::CodecVerdict;
use bsp_model::clip::VideoCodec;
use bsp_model::control::EncodeSupport;
use bsp_model::settings::GpuChoice;
use ui_base::runtime::Spawner;

use super::recommended;
use crate::page::SettingsPage;

/// Tries one codec on the saved graphics card; `None` when it could not be tried at all. Blocks.
pub type CodecProbe = fn(VideoCodec) -> Option<CodecVerdict>;

/// What the test found, codec by codec.
pub(crate) type Tried = Vec<(VideoCodec, CodecVerdict)>;

/// Where the test of one codec stands, for the welcome page of a first start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodecTest {
    NotTested,
    Running,
    Found(CodecVerdict),
}

pub(crate) struct CodecCheck {
    probe: CodecProbe,
    spawner: Spawner,
    state: State,
    /// The graphics card the state is about.
    gpu: Option<GpuChoice>,
    /// The main monitor's refresh rate, and whether a first start still waits to take what is
    /// recommended ([`super::recommended`]).
    pub(super) refresh_hz: Option<u32>,
    pub(super) takes_advice: bool,
}

enum State {
    NotAsked,
    /// Asked for; it starts once nothing is being saved.
    Wanted,
    /// The codecs still to come, and those that came.
    Running(Receiver<(VideoCodec, CodecVerdict)>, Tried),
    Done(Tried),
}

impl CodecCheck {
    pub(crate) fn new(probe: CodecProbe, refresh_hz: Option<u32>, spawner: Spawner) -> Self {
        Self { probe, spawner, state: State::NotAsked, gpu: None, refresh_hz, takes_advice: false }
    }

    /// Asks for a test unless one is under way.
    pub(crate) fn want(&mut self) {
        if !self.is_running() {
            self.state = State::Wanted;
        }
    }

    pub(crate) const fn is_running(&self) -> bool {
        matches!(self.state, State::Wanted | State::Running(..))
    }

    /// Starts a wanted test and takes a finished one's results; true when the results changed.
    /// `gpu` is the settings' card, `is_saving` whether the file does not hold it yet.
    pub(crate) fn poll(&mut self, gpu: Option<&GpuChoice>, is_saving: bool) -> bool {
        if self.gpu.as_ref() != gpu {
            self.gpu = gpu.cloned();
            // A test under way was about the other card.
            let was = std::mem::replace(&mut self.state, State::NotAsked);
            if matches!(was, State::Wanted | State::Running(..)) {
                self.state = State::Wanted;
            }
            return true;
        }
        match &mut self.state {
            State::Wanted if !is_saving => {
                let (send, results) = mpsc::channel();
                let probe = self.probe;
                let ctx = self.spawner.ctx();
                self.spawner.spawn(move || {
                    for codec in EncodeSupport::PREFERENCE {
                        if let Some(verdict) = probe(codec)
                            && send.send((codec, verdict)).is_err()
                        {
                            return; // Nobody waits for the rest: another card, or the page is gone.
                        }
                        ctx.request_repaint();
                    }
                });
                self.state = State::Running(results, Tried::new());
                false
            }
            State::Running(results, tried) => loop {
                match results.try_recv() {
                    Ok(one) => tried.push(one),
                    Err(TryRecvError::Empty) => return false,
                    Err(TryRecvError::Disconnected) => {
                        self.state = State::Done(std::mem::take(tried));
                        return true;
                    }
                }
            },
            State::NotAsked | State::Wanted | State::Done(_) => false,
        }
    }

    /// What a finished test found.
    pub(crate) fn tried(&self) -> &[(VideoCodec, CodecVerdict)] {
        if let State::Done(tried) = &self.state { tried } else { &[] }
    }

    /// What is known of `codec` so far.
    pub(crate) fn of(&self, codec: VideoCodec) -> CodecTest {
        let (State::Running(_, tried) | State::Done(tried)) = &self.state else {
            return if self.is_running() { CodecTest::Running } else { CodecTest::NotTested };
        };
        match tried.iter().find(|(tested, _)| *tested == codec) {
            Some((_, verdict)) => CodecTest::Found(*verdict),
            None if self.is_running() => CodecTest::Running,
            None => CodecTest::NotTested,
        }
    }
}

/// The page's poll ([`CodecCheck::poll`]); new results change what the Codec row says.
pub(crate) fn poll(page: &mut SettingsPage, now: f64) {
    if page.codec_check.poll(page.draft.general.gpu.as_ref(), page.saver.is_busy()) {
        page.refresh();
    }
    recommended::poll(page, now);
}

/// Tests every codec on the graphics card, as the Codec test row's button does.
pub fn start(page: &mut SettingsPage) {
    page.codec_check.want();
}

pub(crate) fn is_running(page: &SettingsPage) -> bool {
    page.codec_check.is_running()
}

/// Where the test of `codec` stands.
pub fn result(page: &SettingsPage, codec: VideoCodec) -> CodecTest {
    page.codec_check.of(codec)
}
/// The row's hint: what the test does, or what it found.
pub(crate) fn hint(page: &SettingsPage) -> String {
    let check = &page.codec_check;
    if !matches!(check.state, State::Done(_)) {
        return t!("codec_check.hint").to_owned();
    }
    let tried = check.tried();
    if tried.is_empty() {
        return t!("codec_check.not_run").to_owned();
    }
    let named = |wanted: fn(CodecVerdict) -> bool| {
        let found = tried.iter().filter(|(_, verdict)| wanted(*verdict));
        found.map(|(codec, _)| codec.label()).collect::<Vec<_>>().join(", ")
    };
    let works = named(|verdict| verdict == CodecVerdict::Works);
    let missing = named(|verdict| verdict == CodecVerdict::Missing);
    let failed = named(|verdict| {
        matches!(verdict, CodecVerdict::RecordingFailed | CodecVerdict::PlaybackFailed)
    });
    let mut lines = Vec::new();
    if !failed.is_empty() {
        lines.push(t!("codec_check.failed", codecs = failed));
    }
    if !works.is_empty() {
        lines.push(t!("codec_check.works", codecs = works));
    }
    if !missing.is_empty() {
        lines.push(t!("codec_check.missing", codecs = missing));
    }
    lines.join(" ")
}
