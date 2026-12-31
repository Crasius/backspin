//! The recording settings this PC is best served with, for the setup of a first start: worked out
//! from what the recorder's codec test found (`super::codec_test`), the graphics card and the main monitor.
//!
//! They keep clips small: a player shares them more than he studies them.
//!
//! - **Codec**: HEVC where it recorded and played back in the test, for small files that play in
//!   most places; else the first of `ORDER` that did. Untested, the same by what the encoder
//!   offers.
//! - **Picture**: the tallest of `PRESETS` at `FRAME_RATE` that the screen shows, up to `MOST_HEIGHT`.
//! - **Quality**: Balanced (`RatePreset`), whose bitrate follows the picture and the codec by itself.
//! - **Replay buffer**: in RAM where it takes little of it (`storage`), else on the SSD.
//!
//! A first start takes them on its own once the recorder tested the card ([`first_start`]), each only
//! where the user has not chosen yet. The recorder tests no codec beside a game, so a setup that ends
//! before the test is through takes them by what the encoder offers ([`setup_ended`]). Later the setup only
//! offers them. The presets are the shortcuts to other pictures, each in Balanced: one press sets the
//! size, the frame rate, the quality and where the buffer waits.

use bsp_i18n::t;
use bsp_model::clip::VideoCodec;
use bsp_model::control::codec_test::CodecVerdict;
use bsp_model::control::{EncodeSupport, GpuInfo};
use bsp_model::settings::{
    BufferStorage, OutputResolution, RateControl, RatePreset, RecordingSettings,
};
use bsp_model::units::{Bitrate, ByteSize, FrameSize};
use ui_base::platform::Machine;

use super::{CodecTest, codec_test};
use crate::logic::fields::{self, Field};
use crate::page::SettingsPage;
use crate::save::When;

/// The PC, and whether a first start still waits to take what is recommended (module doc).
pub(crate) struct Advice {
    machine: Machine,
    waits: Waits,
    /// What the user chose while it waits, a value that is the default included.
    chosen: Vec<Field>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Waits {
    /// Nothing is taken unasked.
    No,
    /// For every codec's test.
    ForTests,
    /// For the card alone: the setup is over.
    ForCard,
}

impl Advice {
    pub(crate) const fn new(machine: Machine) -> Self {
        Self { machine, waits: Waits::No, chosen: Vec::new() }
    }

    /// The user set `field`: a first start that still waits leaves it alone.
    pub(crate) fn chose(&mut self, field: Field) {
        let field = match field {
            Field::Bitrate | Field::Quality => Field::RateControl,
            field => field,
        };
        if self.waits != Waits::No && !self.chosen.contains(&field) {
            self.chosen.push(field);
        }
    }
}

/// The codecs, the one to recommend first.
const ORDER: [VideoCodec; 3] = [VideoCodec::Hevc, VideoCodec::Av1, VideoCodec::H264];
/// The frame rate recommended: what a shared clip is played at.
const FRAME_RATE: u32 = 60;
/// The tallest picture recommended: 2160p nearly doubles the files, and few watch a clip on such a
/// screen. Ours.
const MOST_HEIGHT: u32 = 1440;
/// The quality of what is recommended and of every preset.
pub(crate) const QUALITY: RateControl = RateControl::Preset(RatePreset::Balanced);
/// The buffer goes to RAM where it takes at most this part of it. Ours: with the recommended
/// picture and two minutes that is from 32 GB of RAM up, and a game needs most of 16 GB.
const RAM_PART: u64 = 64;

/// A picture to record in one press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Preset {
    pub height: u32,
    pub frame_rate: u32,
}

const fn preset(height: u32, frame_rate: u32) -> Preset {
    Preset { height, frame_rate }
}

/// The presets, from the smallest files to the largest. 120 FPS is for slow motion and fast screens.
const PRESETS: [Preset; 6] = [
    preset(720, 60),
    preset(1080, 60),
    preset(1440, 60),
    preset(1080, 120),
    preset(1440, 120),
    preset(2160, 60),
];
/// The height every screen is taken to have at least, so a small one has a preset too.
const LEAST_HEIGHT: u32 = 1080;

impl Preset {
    /// What it records at in `codec` on `screen`.
    pub(crate) fn bitrate(self, codec: VideoCodec, screen: FrameSize) -> Bitrate {
        self.on(RecordingSettings { codec, ..RecordingSettings::default() }, screen)
            .expected_bitrate(screen)
    }

    /// `recording` in this picture and quality.
    fn on(self, recording: RecordingSettings, screen: FrameSize) -> RecordingSettings {
        RecordingSettings {
            resolution: self.resolution(screen),
            frame_rate: self.frame_rate,
            rate_control: QUALITY,
            ..recording
        }
    }

    fn fits(self, screen: FrameSize) -> bool {
        self.height <= screen.height.max(LEAST_HEIGHT)
    }

    /// The size to record at: the game's own where no taller preset fits the screen, so a picture
    /// between two sizes is not scaled for nothing.
    fn resolution(self, screen: FrameSize) -> OutputResolution {
        let is_topped =
            PRESETS.iter().any(|other| other.height > self.height && other.fits(screen));
        if is_topped { OutputResolution::Height(self.height) } else { OutputResolution::Native }
    }

    fn is_in(self, recording: &RecordingSettings, screen: FrameSize) -> bool {
        *recording == self.on(*recording, screen)
    }
}

/// The presets the screen can show, at its size and its refresh rate.
pub(crate) fn presets(page: &SettingsPage) -> impl Iterator<Item = Preset> + use<> {
    let screen = page.screen();
    // A monitor of 119.88 Hz says 119.
    let most = page.advice.machine.refresh_hz.map_or(u32::MAX, |hz| hz.max(FRAME_RATE) + 1);
    PRESETS.into_iter().filter(move |preset| preset.fits(screen) && preset.frame_rate <= most)
}

/// Whether the settings record `preset`.
pub(crate) fn is_preset(page: &SettingsPage, preset: Preset) -> bool {
    preset.is_in(&page.settings().recording, page.screen())
}

/// What this PC is best served with (module doc).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Recommended {
    pub codec: VideoCodec,
    pub preset: Preset,
    pub resolution: OutputResolution,
    pub storage: BufferStorage,
}

/// The preset for a picture of `screen`.
fn best(screen: FrameSize) -> Preset {
    let is_small = |preset: &Preset| {
        preset.fits(screen) && preset.frame_rate == FRAME_RATE && preset.height <= MOST_HEIGHT
    };
    let [_, smallest, ..] = PRESETS;
    PRESETS.into_iter().rfind(is_small).unwrap_or(smallest)
}

/// Where a buffer of `takes` bytes waits on a PC with `memory` bytes of RAM (module doc).
fn place(takes: ByteSize, memory: Option<u64>, has_ssd: bool) -> BufferStorage {
    let is_little = |memory| takes.as_bytes().saturating_mul(RAM_PART) <= memory;
    if !has_ssd || memory.is_some_and(is_little) {
        BufferStorage::Memory
    } else {
        BufferStorage::Ssd
    }
}

/// What the replay buffer of `recording` takes on this screen; its budget plans for a larger one.
pub(crate) fn buffer_takes(page: &SettingsPage, recording: &RecordingSettings) -> ByteSize {
    let rate_control = RateControl::Bitrate(recording.expected_bitrate(page.screen()));
    let recording = RecordingSettings { rate_control, ..*recording };
    recording.buffer_bytes(&page.settings().audio, recording.replay_buffer)
}

/// Where the replay buffer of `recording` waits best.
pub(crate) fn storage(page: &SettingsPage, recording: &RecordingSettings) -> BufferStorage {
    let takes = buffer_takes(page, recording);
    place(takes, page.advice.machine.memory, page.ssd.is_ssd())
}

/// The recommended values (module doc).
pub(crate) fn of(page: &SettingsPage) -> Recommended {
    let worked =
        |codec: &VideoCodec| codec_test(page, *codec) == CodecTest::Found(CodecVerdict::Works);
    let offered = || {
        let encoder = super::encoder(page)?;
        let is_good = |codec| encoder.encodes(codec) && !encoder.tests.is_broken(codec);
        ORDER.into_iter().find(|codec| is_good(*codec))
    };
    let codec = ORDER.into_iter().find(worked).or_else(offered);
    let codec = codec.unwrap_or(RecordingSettings::default().codec);
    let preset = best(page.screen());
    let recording = RecordingSettings { codec, ..page.settings().recording };
    let recording = preset.on(recording, page.screen());
    Recommended {
        codec,
        preset,
        resolution: recording.resolution,
        storage: storage(page, &recording),
    }
}

/// The graphics card that records.
fn card(page: &SettingsPage) -> Option<&GpuInfo> {
    fields::gpu_of(page.settings(), page.gpus()?)
}

/// What a row whose value `is_it` says: that it is the recommended one, or which one is.
pub(crate) fn hint(is_it: bool, value: &str) -> String {
    if is_it { t!("setup.recommended").to_owned() } else { t!("setup.recommends", value) }
}

/// The Codec row's hint. On the recommended codec it names the others that work too, so nobody takes
/// it for the only one.
pub(crate) fn codec_hint(page: &SettingsPage) -> String {
    if let Some(why) = no_codec(page) {
        return why;
    }
    let wanted = of(page).codec;
    let is_it = page.settings().recording.codec == wanted;
    let encoder = super::encoder(page).unwrap_or_default();
    let others = EncodeSupport::PREFERENCE.into_iter().filter(|codec| *codec != wanted);
    let others = others.filter(|codec| encoder.encodes(*codec) && !encoder.tests.is_broken(*codec));
    let others: Vec<&str> = others.map(VideoCodec::label).collect();
    if is_it && !others.is_empty() {
        t!("setup.recommended_codec", others = others.join(", "))
    } else {
        hint(is_it, wanted.label())
    }
}

/// Puts `wanted` in `value` unless `keeps` a value the user chose, one other than `default`;
/// whether that changed it.
fn put<T: PartialEq>(value: &mut T, wanted: T, default: &T, keeps: bool) -> bool {
    let changes = *value != wanted && (!keeps || value == default);
    if changes {
        *value = wanted;
    }
    changes
}

/// Takes the recommended values; with `only_untouched`, where the user has not chosen.
fn take(page: &mut SettingsPage, only_untouched: bool, now: f64) {
    let wanted = of(page);
    let base = RecordingSettings::default();
    let keeps = only_untouched;
    let chosen = std::mem::take(&mut page.advice.chosen);
    let recording = &mut page.draft.recording;
    let is_free = |field: Field| !keeps || !chosen.contains(&field);
    let changed = [
        (
            Field::Codec,
            is_free(Field::Codec) && put(&mut recording.codec, wanted.codec, &base.codec, keeps),
        ),
        (
            Field::Resolution,
            is_free(Field::Resolution)
                && put(&mut recording.resolution, wanted.resolution, &base.resolution, keeps),
        ),
        (
            Field::FrameRate,
            is_free(Field::FrameRate)
                && put(
                    &mut recording.frame_rate,
                    wanted.preset.frame_rate,
                    &base.frame_rate,
                    keeps,
                ),
        ),
        (
            Field::RateControl,
            is_free(Field::RateControl)
                && put(&mut recording.rate_control, QUALITY, &base.rate_control, keeps),
        ),
        (
            Field::BufferStorage,
            is_free(Field::BufferStorage)
                && put(&mut recording.buffer_storage, wanted.storage, &base.buffer_storage, keeps),
        ),
    ];
    commit(page, changed, now);
}

fn commit(page: &mut SettingsPage, changed: impl IntoIterator<Item = (Field, bool)>, now: f64) {
    for (field, _) in changed.into_iter().filter(|(_, changed)| *changed) {
        page.commit(field, When::Now, now);
    }
}

/// Records `preset` from now on, in the codec in use.
pub(crate) fn take_preset(page: &mut SettingsPage, preset: Preset, now: f64) {
    let mut recording = preset.on(page.settings().recording, page.screen());
    recording.buffer_storage = storage(page, &recording);
    let was = &page.settings().recording;
    let changed = [
        (Field::Resolution, was.resolution != recording.resolution),
        (Field::FrameRate, was.frame_rate != recording.frame_rate),
        (Field::RateControl, was.rate_control != recording.rate_control),
        (Field::BufferStorage, was.buffer_storage != recording.buffer_storage),
    ];
    for (field, _) in changed {
        page.advice.chose(field);
    }
    page.draft.recording = recording;
    commit(page, changed, now);
}

/// Whether the card and the drive are known, which the values follow from.
fn is_known(page: &SettingsPage) -> bool {
    page.gpus().is_some() && page.ssd.is_known()
}

/// Takes the values a first start waits for, once what they follow from is known (module doc).
pub(crate) fn poll(page: &mut SettingsPage, ctx: &egui::Context) {
    if page.advice.waits == Waits::No || !is_known(page) || no_codec(page).is_some() {
        return;
    }
    let tests = super::encoder(page).map_or_default(|encoder| encoder.tests);
    let is_tested = tests.is_complete() && tests.running.is_none();
    // After the setup, what is held is the user's own and waits for their Apply.
    let may_apply = page.advice.waits == Waits::ForTests || !page.live.is_held();
    if is_tested || page.advice.waits == Waits::ForCard {
        page.advice.waits = Waits::No;
        // The welcome shows no row, so nothing else asked for the monitor's size yet.
        super::screen::take(page, ctx);
        let now = ctx.input(|input| input.time);
        take(page, true, now);
        // Nobody has a clip to lose yet, and the setup has no Apply.
        if may_apply && page.live.is_held() {
            page.apply_held(now);
        }
    }
}

/// Takes the recommended values the user has not chosen once the recorder tested the codecs: a first
/// start (module doc).
pub const fn first_start(page: &mut SettingsPage) {
    page.advice.waits = Waits::ForTests;
}

/// Whether a first start still waits to take its values.
pub fn is_waiting(page: &SettingsPage) -> bool {
    page.advice.waits != Waits::No
}

/// The setup is over: a first start that still waits for the codec test takes the values without it
/// (module doc).
pub fn setup_ended(page: &mut SettingsPage) {
    if page.advice.waits == Waits::ForTests {
        page.advice.waits = Waits::ForCard;
    }
}

/// Draws a page of the setup at `ui`'s cursor and runs [`SettingsPage::poll`], as [`SettingsPage::show`]
/// does for a settings page.
pub fn show(
    page: &mut SettingsPage,
    ui: &mut egui::Ui,
    which: crate::SetupPage,
    link: &dyn crate::RecorderLink,
) -> Option<crate::Action> {
    super::screen::take(page, ui.ctx());
    page.poll(ui.ctx(), link);
    let now = ui.input(|input| input.time);
    crate::ui::setup(ui, page, which, now);
    page.action.take()
}

/// Draws the choice of the language at `ui`'s cursor.
pub fn language(page: &mut SettingsPage, ui: &mut egui::Ui) {
    let now = ui.input(|input| input.time);
    crate::ui::bind::setup::language(ui, page, now);
}

/// Draws the key that saves a clip at `ui`'s cursor; a click on it takes another.
pub fn save_key(page: &mut SettingsPage, ui: &mut egui::Ui) {
    let now = ui.input(|input| input.time);
    crate::ui::bind::setup::save_key(ui, page, now);
}

/// Why there is no codec to recommend: the card that records encodes none, or each one failed its test.
fn no_codec(page: &SettingsPage) -> Option<String> {
    page.gpus()?;
    // A card without an encoder is none here (`fields::gpu_of`).
    let Some(encoder) = super::encoder(page) else { return Some(super::backend_words(page)) };
    encoder.is_all_broken().then(|| t!("codec_test.none_works").to_owned())
}

/// Whether the recording settings are the recommended ones, or nothing can be recommended (yet).
pub fn is_taken(page: &SettingsPage) -> bool {
    if !is_known(page) || no_codec(page).is_some() {
        return true;
    }
    let (wanted, recording) = (of(page), &page.settings().recording);
    recording.codec == wanted.codec
        && wanted.preset.is_in(recording, page.screen())
        && (recording.buffer_storage == wanted.storage || !page.ssd.is_ssd())
}

/// Takes every recommended value.
pub fn take_all(page: &mut SettingsPage, now: f64) {
    page.advice.waits = Waits::No;
    take(page, false, now);
}

/// "2560 x 1440 at 240 Hz": the main screen.
pub(crate) fn screen_words(page: &SettingsPage) -> String {
    let FrameSize { width, height } = page.screen();
    match page.advice.machine.refresh_hz {
        Some(hz) => t!("setup.screen", width, height, hz),
        None => t!("setup.screen_only", width, height),
    }
}

/// This PC, as the shell read it.
pub(crate) const fn machine(page: &SettingsPage) -> &ui_base::platform::Machine {
    &page.advice.machine
}

/// The graphics card's name, once the recorder said it.
pub(crate) fn card_words(page: &SettingsPage) -> Option<String> {
    card(page).map(|card| card.name.clone())
}

/// "We recommend HEVC at 1440p, 60 FPS and 20 Mbps, with the replay buffer in RAM."
/// Or why this PC records nothing.
pub fn words(page: &SettingsPage) -> String {
    if let Some(why) = no_codec(page) {
        return why;
    }
    let wanted = of(page);
    let height = match wanted.resolution {
        OutputResolution::Native => page.screen().height,
        OutputResolution::Height(height) => height,
    };
    let place = match wanted.storage {
        BufferStorage::Memory => "ram",
        BufferStorage::Ssd => "ssd",
    };
    let bitrate = wanted.preset.bitrate(wanted.codec, page.screen()).to_string();
    let (codec, fps) = (wanted.codec.label(), wanted.preset.frame_rate);
    t!("setup.we_recommend", codec, height, fps, bitrate, place)
}

#[cfg(test)]
mod tests {
    use super::*;

    const QHD: FrameSize = FrameSize::new(2560, 1440);
    const UHD: FrameSize = FrameSize::new(3840, 2160);

    #[test]
    fn the_picture_follows_the_screen_and_its_files_stay_small() {
        let said = |width, height, codec| {
            let screen = FrameSize::new(width, height);
            let best = best(screen);
            (best.resolution(screen), best.frame_rate, best.bitrate(codec, screen))
        };
        let mbps = Bitrate::from_mbps;
        let native = OutputResolution::Native;
        assert_eq!(said(1920, 1080, VideoCodec::Hevc), (native, 60, mbps(13)));
        assert_eq!(said(1920, 1080, VideoCodec::H264), (native, 60, mbps(18)), "it needs more");
        assert_eq!(said(1366, 768, VideoCodec::Hevc), (native, 60, mbps(8)));
        assert_eq!(said(2560, 1440, VideoCodec::Hevc), (native, 60, mbps(20)));
        assert_eq!(said(2560, 1600, VideoCodec::Hevc), (native, 60, mbps(22)), "not scaled");
        let scaled = OutputResolution::Height(1440);
        assert_eq!(said(3840, 2160, VideoCodec::Hevc), (scaled, 60, mbps(20)), "never taller");
    }

    #[test]
    fn a_smaller_preset_scales_and_the_screens_own_does_not() {
        let [small, _, own, ..] = PRESETS;
        assert_eq!(small.resolution(QHD), OutputResolution::Height(720));
        assert_eq!(own.resolution(QHD), OutputResolution::Native);
        assert_eq!(own.resolution(UHD), OutputResolution::Height(1440));
        for preset in PRESETS {
            assert!(
                crate::logic::limits::RESOLUTIONS
                    .contains(&OutputResolution::Height(preset.height))
            );
        }
    }

    #[test]
    fn the_buffer_waits_in_ram_only_where_it_takes_little_of_it() {
        let recording = RecordingSettings {
            rate_control: RateControl::Bitrate(Bitrate::from_mbps(20)),
            ..Default::default()
        };
        let audio = bsp_model::settings::AudioSettings::default();
        let takes = recording.buffer_bytes(&audio, recording.replay_buffer);
        let gib = |gib| Some(ByteSize::from_gib(gib).as_bytes());
        assert_eq!(place(takes, gib(32), true), BufferStorage::Memory);
        assert_eq!(place(takes, gib(16), true), BufferStorage::Ssd);
        assert_eq!(place(takes, gib(16), false), BufferStorage::Memory, "no SSD to spare it");
        assert_eq!(place(takes, None, true), BufferStorage::Ssd, "not known");
    }
}
