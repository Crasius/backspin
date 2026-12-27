//! The Codec test row: records a short test picture in each codec and plays it back, because a
//! driver can offer a codec and still fail it, which the user would learn from a lost clip.
//!
//! The shell hands over the probe ([`crate::Setup::check_codec`]), which runs one codec in a
//! process of its own; here a worker asks for one codec after another. The probe is told the
//! graphics card the page shows, which the settings file does not hold yet while a game runs and
//! the change waits for Apply (`logic::live`). Another card makes the results void. They are not
//! kept over a restart: a driver update changes them.
//!
//! **One row.** The row stands under the Codec row, on Recording and on a game's page, and says
//! everything in the line it has: what the test does, each codec as it comes in, the result, and
//! a codec in use that failed ([`Broken`]), with the best one that works on the button beside Test.
//! No row or message appears, so nothing on the page moves, and the pointer is already there.
//!
//! **In use.** A game's page speaks of the codec that game records in. Recording speaks of the
//! default and of every game with a codec of its own, and its button replaces the broken codec in
//! all of them ([`replace`]).

use std::sync::mpsc::{self, Receiver};

use bsp_i18n::t;
use bsp_ipc::{CodecCheck as Check, CodecVerdict};
use bsp_model::clip::VideoCodec;
use bsp_model::control::EncodeSupport;
use bsp_model::game::GameId;
use bsp_model::settings::{GameField, GpuChoice};
use ui_base::runtime::Spawner;

use crate::logic::fields::Field;
use crate::page::{SettingsPage, encoder};
use crate::save::When;

/// Tries one codec on one graphics card; `None` when it could not be tried at all. Blocks.
pub type CodecProbe = fn(&Check) -> Option<CodecVerdict>;

/// What the test found, codec by codec, in the order of [`EncodeSupport::PREFERENCE`].
type Tried = Vec<(VideoCodec, CodecVerdict)>;

pub(crate) struct CodecCheck {
    probe: CodecProbe,
    spawner: Spawner,
    state: State,
    /// The graphics card the state is about.
    gpu: Option<GpuChoice>,
}

enum State {
    NotAsked,
    /// The codecs still to come, and those that came.
    Running(Receiver<Option<(VideoCodec, CodecVerdict)>>, Tried),
    /// The probe could not try a codec.
    NotRun,
    Done(Tried),
}

impl CodecCheck {
    pub(crate) fn new(probe: CodecProbe, spawner: Spawner) -> Self {
        Self { probe, spawner, state: State::NotAsked, gpu: None }
    }

    /// Starts a test of every codec on the card the state is about.
    fn start(&mut self) {
        let (send, results) = mpsc::channel();
        let (probe, gpu, ctx) = (self.probe, self.gpu.clone(), self.spawner.ctx());
        self.spawner.spawn(move || {
            for codec in EncodeSupport::PREFERENCE {
                let verdict = probe(&Check { codec, gpu: gpu.clone() });
                let is_over = verdict.is_none();
                if send.send(verdict.map(|verdict| (codec, verdict))).is_err() {
                    return; // Nobody waits for the rest: another card, or the page is gone.
                }
                ctx.request_repaint();
                if is_over {
                    return;
                }
            }
        });
        self.state = State::Running(results, Tried::new());
    }

    pub(crate) const fn is_running(&self) -> bool {
        matches!(self.state, State::Running(..))
    }

    /// Takes the results that came; `gpu` is the settings' card. Another one than before makes the
    /// results void, and a test under way starts over on it.
    fn poll(&mut self, gpu: Option<&GpuChoice>) {
        if self.gpu.as_ref() != gpu {
            self.gpu = gpu.cloned();
            if self.is_running() {
                self.start();
            } else {
                self.state = State::NotAsked;
            }
        }
        let State::Running(results, tried) = &mut self.state else { return };
        while let Ok(one) = results.try_recv() {
            let Some(one) = one else {
                self.state = State::NotRun;
                return;
            };
            tried.push(one);
            if tried.len() == EncodeSupport::PREFERENCE.len() {
                self.state = State::Done(std::mem::take(tried));
                return;
            }
        }
    }

    /// What came so far.
    fn tried(&self) -> &[(VideoCodec, CodecVerdict)] {
        match &self.state {
            State::Running(_, tried) | State::Done(tried) => tried,
            State::NotAsked | State::NotRun => &[],
        }
    }
}

/// The page's poll ([`CodecCheck::poll`]).
pub(crate) fn poll(page: &mut SettingsPage) {
    page.codec_check.poll(page.draft.general.gpu.as_ref());
}

/// Tests every codec on the graphics card, as the Codec test row's button does.
pub(crate) fn start(page: &mut SettingsPage) {
    page.codec_check.start();
}

pub(crate) fn is_running(page: &SettingsPage) -> bool {
    page.codec_check.is_running()
}

const fn has_failed(verdict: CodecVerdict) -> bool {
    matches!(verdict, CodecVerdict::RecordingFailed | CodecVerdict::PlaybackFailed)
}

/// A codec in use that failed the test (module doc, In use).
pub(crate) struct Broken {
    codec: VideoCodec,
    /// The games that record in it by a value of their own, where the default does not.
    games: Vec<GameId>,
    /// The best codec that works.
    pub better: Option<VideoCodec>,
}

/// The codec that is recorded where the settings say `wanted`: the GPU's next where it lacks it.
fn recorded(page: &SettingsPage, wanted: VideoCodec) -> VideoCodec {
    encoder::encoder(page).and_then(|support| support.resolve(wanted)).unwrap_or(wanted)
}

/// The games with a codec of their own that is recorded as `codec`.
fn games_in(page: &SettingsPage, codec: VideoCodec) -> Vec<GameId> {
    let own = |game: &&GameId| {
        let entry = page.draft.per_game.get(game);
        let wanted = entry.and_then(|entry| entry.recording.codec);
        wanted.is_some_and(|wanted| recorded(page, wanted) == codec)
    };
    page.draft.per_game.games().filter(own).cloned().collect()
}

/// What the finished test found broken among the codecs in use, if anything: the shown settings'
/// own first.
pub(crate) fn broken(page: &SettingsPage) -> Option<Broken> {
    let State::Done(tried) = &page.codec_check.state else { return None };
    let works = tried.iter().find(|(_, verdict)| *verdict == CodecVerdict::Works);
    let better = works.map(|(codec, _)| *codec);
    let failed: Vec<VideoCodec> =
        tried.iter().filter(|(_, verdict)| has_failed(*verdict)).map(|(codec, _)| *codec).collect();
    let shown = recorded(page, page.recording().codec);
    if failed.contains(&shown) {
        return Some(Broken { codec: shown, games: Vec::new(), better });
    }
    if page.scope().is_some() {
        return None;
    }
    let by_games = |codec| Broken { codec, games: games_in(page, codec), better };
    failed.into_iter().map(by_games).find(|broken| !broken.games.is_empty())
}

/// Records in `better` wherever the codec that [`broken`] names is recorded: on a game's page in
/// that game, on Recording in the default and in every game with a value of its own.
pub(crate) fn replace(page: &mut SettingsPage, better: VideoCodec, now: f64) {
    let Some(Broken { codec, .. }) = broken(page) else { return };
    // As picking it from the list does (`crate::ui::bind::video`): 4:4:4 goes where it has none.
    let has_chroma = encoder::full_chroma_offer(page).has(better);
    if page.scope().is_none() {
        for game in games_in(page, codec) {
            let before = page.draft.for_game(&game);
            let mut own = before.clone();
            own.recording.codec = better;
            own.recording.full_chroma &= has_chroma;
            for field in [GameField::Codec, GameField::FullChroma] {
                if field.differs(&before, &own) {
                    page.draft.per_game.set(&game, field, &own);
                }
            }
        }
    }
    if recorded(page, page.recording().codec) == codec {
        let recording = page.recording_mut();
        recording.codec = better;
        recording.full_chroma &= has_chroma;
    }
    page.commit(Field::Codec, When::Now, now);
}

/// The row's line: what the test does, what it found so far, or the codec in use that failed.
pub(crate) fn hint(page: &SettingsPage) -> String {
    let check = &page.codec_check;
    match check.state {
        State::NotAsked => return t!("codec_check.hint").to_owned(),
        State::NotRun => return t!("codec_check.not_run").to_owned(),
        State::Running(..) | State::Done(_) => {}
    }
    if let Some(Broken { codec, games, .. }) = broken(page) {
        let Some(first) = games.first() else {
            return t!("codec_check.in_use", codec = codec.label());
        };
        let tile = page.texts.tile(first);
        let game = tile.map_or(first.as_str(), |tile| tile.game.name.as_str());
        return t!("codec_check.in_use_by", codec = codec.label(), count = games.len(), game);
    }
    let tried = check.tried();
    let named = |wanted: fn(CodecVerdict) -> bool| {
        let found = tried.iter().filter(|(_, verdict)| wanted(*verdict));
        found.map(|(codec, _)| codec.label()).collect::<Vec<_>>().join(", ")
    };
    let failed = named(has_failed);
    let works = named(|verdict| verdict == CodecVerdict::Works);
    let missing = named(|verdict| verdict == CodecVerdict::Missing);
    let mut lines = Vec::new();
    if let Some(next) = EncodeSupport::PREFERENCE.get(tried.len()) {
        lines.push(t!("codec_check.testing", codec = next.label()));
    }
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
