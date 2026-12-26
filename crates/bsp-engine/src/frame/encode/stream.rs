//! The stream an encoder open writes: its video spec, and the level and tier it keeps from the
//! stream the ring holds (`super`, The kept level).

use bsp_encode::{EncodeError, Encoder, EncoderConfig, StreamLevel};
use bsp_gpu::GpuDevice;
use bsp_i18n::t;
use bsp_media::{TrackSpec, VideoSpec};
use bsp_model::units::FrameRate;

use crate::clips::timeline::SessionSpecs;

/// A new encoder for `config` on `device` and the video spec of its stream header, at the level
/// of the stream `specs` holds where the open continues it; where the encoder refuses that level
/// (`EncodeError::LevelRefused`), at its own choice with one log line (`super`, The kept level).
pub(super) fn open(
    device: &GpuDevice,
    mut config: EncoderConfig,
    specs: &SessionSpecs,
    rate: FrameRate,
) -> Result<(Encoder, TrackSpec), String> {
    let kept = kept(specs, &config, rate);
    let device = device.device();
    config.level = kept.as_ref().map(|(_, level)| *level);
    let encoder = match Encoder::open(device, config) {
        Err(refused @ EncodeError::LevelRefused { .. }) => {
            tracing::warn!(
                "the encoder did not open at the replay buffer's level {:?} ({refused:?}); it opens \
                 at its own, and the replay buffer starts over at the next keyframe",
                config.level
            );
            Encoder::open(device, EncoderConfig { level: None, ..config })
        }
        opened => opened,
    }
    .map_err(|e| e.to_string())?;
    let spec = spec_of(&encoder, rate)?;
    if let Some((kept, _)) = kept
        && encoder.config().level.is_some()
        && kept != spec
    {
        tracing::warn!(
            "the encoder opened at the replay buffer's level with another stream header; the \
             replay buffer starts over at the next keyframe"
        );
    }
    Ok((encoder, spec))
}

/// The video spec `specs` holds and its level and tier, when an open of `config` at `rate`
/// continues that stream: the same codec, size and frame rate.
fn kept(
    specs: &SessionSpecs,
    config: &EncoderConfig,
    rate: FrameRate,
) -> Option<(TrackSpec, StreamLevel)> {
    let kept = specs.tracks()?.video;
    let video = kept.as_video()?;
    let continues = video.config.codec() == config.codec
        && (video.width, video.height) == (config.width, config.height)
        && video.frame_rate == rate;
    if !continues {
        return None;
    }
    match StreamLevel::of_header(config.codec, video.config.decoder_header()) {
        Ok(level) => Some((kept, level)),
        Err(error) => {
            tracing::warn!("the replay buffer's stream header names no level: {error}");
            None
        }
    }
}

/// The video spec of the sequence header or parameter sets `encoder` writes now.
pub(super) fn spec_of(encoder: &Encoder, rate: FrameRate) -> Result<TrackSpec, String> {
    let header = encoder.sequence_header().map_err(|e| e.to_string())?;
    let spec = VideoSpec::from_encoder(encoder.config().codec, &header, rate)
        .map_err(|e| t!("video.header", error = e.to_string()))?;
    Ok(TrackSpec::Video(spec))
}

#[cfg(test)]
mod tests {
    use bsp_model::clip::VideoCodec;
    use bsp_model::control::EncoderBackend;
    use bsp_model::settings::RecordingSettings;

    use super::*;

    /// An AV1 sequence header NVENC wrote for 1280 x 720 at 60 fps and 5 Mbit/s: level index 8,
    /// main tier (bsp-encode's `obu` tests).
    const AV1_720P: [u8; 16] = [
        0x0a, 0x0e, 0x00, 0x00, 0x00, 0x42, 0xa6, 0x7f, 0xd9, 0xe0, 0x10, 0xcc, 0x80, 0x80, 0x80,
        0x82,
    ];
    /// HEVC parameter sets NVENC wrote for 2560 x 1440 at 144 fps: level 153, high tier.
    const HEVC_1440P: &[u8] =
        include_bytes!("../../../../bsp-encode/tests/fixtures/hevc_1440p144_sets.bin");

    fn specs_of(codec: VideoCodec, header: &[u8], rate: FrameRate) -> SessionSpecs {
        let specs = SessionSpecs::default();
        specs.set_video(TrackSpec::Video(VideoSpec::from_encoder(codec, header, rate).unwrap()));
        specs
    }

    fn config(codec: VideoCodec, width: u32, height: u32) -> EncoderConfig {
        let settings = RecordingSettings { codec, ..RecordingSettings::default() };
        EncoderConfig::from_settings(&settings, EncoderBackend::Nvenc, width, height)
    }

    #[test]
    fn an_open_of_the_rings_codec_size_and_rate_keeps_its_level_and_any_other_does_not() {
        let fps60 = FrameRate::fps(60);
        let av1 = specs_of(VideoCodec::Av1, &AV1_720P, fps60);
        let level = |specs, config, rate| kept(specs, &config, rate).map(|(_, level)| level);
        let main_8 = Some(StreamLevel { level: 8, tier: 0 });
        assert_eq!(level(&av1, config(VideoCodec::Av1, 1280, 720), fps60), main_8);
        assert_eq!(level(&av1, config(VideoCodec::Hevc, 1280, 720), fps60), None, "codec");
        assert_eq!(level(&av1, config(VideoCodec::Av1, 1920, 1080), fps60), None, "size");
        assert_eq!(level(&av1, config(VideoCodec::Av1, 1280, 720), FrameRate::fps(144)), None);
        let fps144 = FrameRate::fps(144);
        let hevc = specs_of(VideoCodec::Hevc, HEVC_1440P, fps144);
        let high_153 = Some(StreamLevel { level: 153, tier: 1 });
        assert_eq!(level(&hevc, config(VideoCodec::Hevc, 2560, 1440), fps144), high_153);
        assert_eq!(
            level(&SessionSpecs::default(), config(VideoCodec::Av1, 1280, 720), fps60),
            None
        );
    }
}
