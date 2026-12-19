//! The AAC round trip: a 1 kHz sine through the Media Foundation encoder, decoded back with
//! symphonia, the player's decoder. Media Foundation needs no audio device, so this
//! runs in the regular checks. It also measures the encoder delay that `AAC_PRIMING` states.

use bsp_audio::{AAC_FRAME, AAC_PRIMING, AacEncoder, AudioBlock, CHANNELS, SAMPLE_RATE};
use bsp_model::clip::AudioTrackKind;
use bsp_model::time::Timestamp;
use bsp_model::units::{Bitrate, TimeBase};
use symphonia::core::codecs::audio::well_known::CODEC_ID_AAC;
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia::core::packet::PacketRef;
use symphonia::core::units::{Duration as SymphoniaDuration, Timestamp as SymphoniaTimestamp};
use symphonia::default::codecs::AacDecoder;

/// 0.25 s of silence first, so the tone's onset marks the delay.
const LEAD_IN: usize = 12_000;
/// 5 s of the tone.
const TONE: usize = 240_000;
const AMPLITUDE: f64 = 0.5;
/// The longest encoder delay the measurement looks for: four AAC frames.
const MAX_LAG: usize = 4_096;

/// Helpers report failures; the test unwraps them (`allow-unwrap-in-tests` covers only it).
type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

struct Encoded {
    asc: Vec<u8>,
    /// `(pts, time, data)` per packet.
    packets: Vec<(i64, Timestamp, Vec<u8>)>,
}

fn tone_input() -> TestResult<Vec<f32>> {
    let mut input = vec![0.0_f32; (LEAD_IN + TONE) * CHANNELS];
    for (n, frame) in input.as_chunks_mut::<CHANNELS>().0.iter_mut().skip(LEAD_IN).enumerate() {
        let phase = std::f64::consts::TAU * 1000.0 * f64::from(u32::try_from(n)?) / 48_000.0;
        #[expect(clippy::cast_possible_truncation, reason = "samples are f32")]
        frame.fill((AMPLITUDE * phase.sin()) as f32);
    }
    Ok(input)
}

fn encode(input: &[f32], start: Timestamp) -> TestResult<Encoded> {
    let mut encoder = AacEncoder::new(Bitrate::from_kbps(192))?;
    let asc = encoder.audio_specific_config().to_vec();
    let base = TimeBase::new(1, SAMPLE_RATE);
    let mut packets = Vec::new();
    // Blocks of 480 frames, as a capture thread delivers them.
    for (i, frames) in input.chunks(480 * CHANNELS).enumerate() {
        let offset = base.span_of(i64::try_from(i * 480)?).ok_or("block offset out of range")?;
        let block = AudioBlock { track: AudioTrackKind::Game, time: start + offset, frames };
        encoder.encode(block, |p| packets.push((p.pts, p.time, p.data.to_vec())))?;
    }
    assert_eq!(encoder.misaligned_blocks(), 0);
    encoder.finish(|p| packets.push((p.pts, p.time, p.data.to_vec())))?;
    Ok(Encoded { asc, packets })
}

fn decode(encoded: &Encoded) -> TestResult<Vec<f32>> {
    let mut params = AudioCodecParameters::new();
    params.for_codec(CODEC_ID_AAC).with_extra_data(encoded.asc.clone().into_boxed_slice());
    let mut decoder = AacDecoder::try_new(&params, &AudioDecoderOptions::default())?;
    let mut out = Vec::new();
    for (pts, _, data) in &encoded.packets {
        let duration = SymphoniaDuration::new(u64::from(AAC_FRAME));
        let packet = PacketRef::new(0, SymphoniaTimestamp::new(*pts), duration, data);
        let buffer = decoder.decode_ref(&packet)?;
        let mut frames = vec![0.0_f32; buffer.frames() * CHANNELS];
        buffer.copy_to_slice_interleaved::<f32, _>(&mut frames);
        out.extend_from_slice(&frames);
    }
    Ok(out)
}

/// The decoded stream's lag behind the input in frames, searched up to [`MAX_LAG`]: the lag
/// with the least squared error over a window around the tone's onset. A steady sine alone
/// fits every whole period equally; the silence before the onset leaves only the true lag.
fn measure_delay(left: &[f32], input_left: &[f32]) -> Option<usize> {
    let window = LEAD_IN - 2_048..LEAD_IN + 2_048;
    let error = |lag: usize| -> f64 {
        window
            .clone()
            .map(|i| {
                let got = f64::from(left.get(i + lag).copied().unwrap_or(0.0));
                let diff = got - f64::from(input_left[i]);
                diff * diff
            })
            .sum()
    };
    (0..=MAX_LAG)
        .map(|lag| (lag, error(lag)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(lag, _)| lag)
}

#[test]
fn a_1khz_sine_survives_the_aac_round_trip_and_the_priming_is_measured() {
    let start = Timestamp::from_hns(9_000_000_000);
    let input = tone_input().unwrap();
    let encoded = encode(&input, start).unwrap();
    assert_eq!(encoded.asc, [0x11, 0x90], "AAC-LC, 48 kHz, stereo");

    // Packets: consecutive 1024-frame pts after AAC_PRIMING, stamped on the QPC timeline.
    let base = TimeBase::new(1, SAMPLE_RATE);
    for (k, (pts, time, data)) in encoded.packets.iter().enumerate() {
        let k = i64::try_from(k).unwrap();
        assert_eq!(*pts, k * i64::from(AAC_FRAME) - i64::from(AAC_PRIMING));
        assert_eq!(*time, start + base.span_of(*pts).unwrap());
        assert!(!data.is_empty() && data.len() <= 1536, "packet {k}: {} bytes", data.len());
    }
    let total: usize = encoded.packets.iter().map(|p| p.2.len()).sum();
    let bits = f64::from(u32::try_from(total * 8).unwrap());
    let seconds = f64::from(u32::try_from(LEAD_IN + TONE).unwrap()) / 48_000.0;
    let kbps = bits / seconds / 1000.0;
    eprintln!("packets {}, {total} bytes, {kbps:.0} kbps", encoded.packets.len());

    let decoded = decode(&encoded).unwrap();
    let left: Vec<f32> = decoded.as_chunks::<CHANNELS>().0.iter().map(|f| f[0]).collect();
    let right: Vec<f32> = decoded.as_chunks::<CHANNELS>().0.iter().map(|f| f[1]).collect();
    let input_left: Vec<f32> = input.as_chunks::<CHANNELS>().0.iter().map(|f| f[0]).collect();
    let delay = measure_delay(&left, &input_left).unwrap();

    // Signal-to-error ratio over the steady part of the tone.
    let steady = LEAD_IN + 4_800..LEAD_IN + TONE - 4_800;
    let (mut signal, mut error, mut channel_gap) = (0.0, 0.0, 0.0_f64);
    for i in steady {
        let want = f64::from(input_left[i]);
        let got = f64::from(left[i + delay]);
        signal += want * want;
        error += (got - want) * (got - want);
        channel_gap = channel_gap.max((got - f64::from(right[i + delay])).abs());
    }
    let snr_db = 10.0 * (signal / error).log10();
    eprintln!("decoded {} frames, delay {delay} frames, SNR {snr_db:.1} dB", left.len());

    assert_eq!(delay, usize::try_from(AAC_PRIMING).unwrap(), "the encoder delay");
    assert!(snr_db > 30.0, "SNR {snr_db:.1} dB");
    assert!(channel_gap < 0.01, "left and right carry the same tone: {channel_gap}");
    // Every input frame is covered by a packet after the drain.
    assert!(left.len() >= LEAD_IN + TONE + delay, "{} decoded frames", left.len());
}
