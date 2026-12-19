//! The Export entries' picks as asks to the queue: the clip menu's Export on a clip or a selection,
//! and the editor's Export list on the Viewer's whole clip or Trim's kept part.
//!
//! - **The sound** follows the preset: "Separate" copies the tracks as bytes, "Mixed" mixes them
//!   into one track at the preset's bitrate. From the library every track goes in; from the
//!   editor the stage's gains say which (Trim's keep switches, the Viewer's volumes and mutes):
//!   a copy keeps the tracks whose gain is above 0, a mix takes the gains as they are.
//! - **A clip not in the library** any more (deleted between the pick and now) is left out; a
//!   preset that is gone is the queue's to report (`super::ask`).

use bsp_ipc::SoundAsk;
use bsp_model::clip::Trim;
use bsp_model::ids::ClipId;
use bsp_model::settings::{PresetId, Sound};

use super::{ExportAsk, ask};
use crate::app::App;

/// The clip menu's Export: the clips `clips` whole, with the preset `preset`, as one batch.
pub fn from_library(app: &mut App, clips: &[ClipId], preset: &PresetId) {
    let asks =
        clips.iter().filter_map(|clip| asked(app, *clip, None, preset, Vec::new())).collect();
    ask(app, asks);
}

/// The editor's Export list: `range` of the clip `clip` (`None`: the whole clip) with the
/// stage's `gains` per track, with the preset `preset`.
pub fn from_editor(
    app: &mut App,
    clip: ClipId,
    (range, gains): (Option<Trim>, Vec<u16>),
    preset: &PresetId,
) {
    let asks = asked(app, clip, range, preset, gains).into_iter().collect();
    ask(app, asks);
}

/// The ask for `clip`, or `None` when the library no longer holds it (module doc).
fn asked(
    app: &App,
    clip: ClipId,
    range: Option<Trim>,
    preset: &PresetId,
    gains: Vec<u16>,
) -> Option<ExportAsk> {
    let entry = app.library.entry(clip)?;
    let source = entry.video_path.clone();
    let stem = source.file_stem().map(|stem| stem.to_string_lossy().into_owned())?;
    let presets = &app.settings.settings().export.presets;
    let sound = presets
        .iter()
        .find(|shown| shown.id == *preset)
        .map_or_else(SoundAsk::copy_all, |shown| sound(shown.sound, shown.sound_bitrate, gains));
    Some(ExportAsk { source, stem, range, preset: preset.clone(), sound })
}

/// The preset's sound with the stage's `gains` (module doc); an empty list takes every track.
fn sound(kind: Sound, bitrate: bsp_model::units::Bitrate, gains: Vec<u16>) -> SoundAsk {
    match kind {
        Sound::Separate => SoundAsk::Copy { keep: gains.iter().map(|gain| *gain > 0).collect() },
        Sound::Mixed => SoundAsk::Mix { bitrate, gains },
    }
}

#[cfg(test)]
mod tests {
    use bsp_ipc::SoundAsk;
    use bsp_model::settings::Sound;
    use bsp_model::units::Bitrate;

    use super::sound;

    /// Trim's switches and the Viewer's mutes reach both kinds of sound: a copy drops a track
    /// at 0, a mix takes the gains; the library's empty list keeps every track.
    #[test]
    fn the_stages_gains_become_the_presets_sound() {
        let rate = Bitrate::from_kbps(160);
        assert_eq!(
            sound(Sound::Separate, rate, vec![100, 0]),
            SoundAsk::Copy { keep: vec![true, false] }
        );
        assert_eq!(
            sound(Sound::Mixed, rate, vec![13, 0]),
            SoundAsk::Mix { bitrate: rate, gains: vec![13, 0] }
        );
        assert_eq!(sound(Sound::Separate, rate, Vec::new()), SoundAsk::copy_all());
    }
}
