//! A clip's sound track as samples from its first frame on.

use bsp_media::sound::{SOUND_RATE, SoundReader};
use bsp_media::test_support::{TempDir, frames, write_clip};
use bsp_media::trim;
use bsp_model::clip::AudioTrackKind::{Game, Microphone, System};

/// How far two readings of a frame differ: the decoder makes up the noise an encoder left out
/// (perceptual noise substitution), and never the same twice.
const NOISE: f32 = 5e-3;

fn read(reader: &mut SoundReader, from: u64, count: usize) -> Vec<f32> {
    let mut out = vec![9.0; count];
    reader.read(from, &mut out).unwrap();
    out
}

fn off_by(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}

#[test]
fn any_stretch_reads_as_the_same_samples_as_the_whole() {
    let dir = TempDir::new("sound-read");
    let clip = dir.join("clip.mp4");
    write_clip(&clip, &[Game, Microphone], None);
    assert!(SoundReader::open(&clip, System).unwrap().is_none(), "no such track");
    let mut reader = SoundReader::open(&clip, Microphone).unwrap().unwrap();
    // Ninety frames at thirty a second.
    assert_eq!(reader.total(), 3 * u64::from(SOUND_RATE));
    let whole = read(&mut reader, 0, 144_000);
    assert!(whole.iter().any(|sample| sample.abs() > 0.05), "the tone");
    // In a row in odd blocks, then back and forth.
    let blocks: Vec<f32> =
        (0..288u64).flat_map(|block| read(&mut reader, block * 500, 500)).collect();
    let off = off_by(&blocks, &whole);
    assert!(off < NOISE, "blocks in a row: {off}");
    for (from, count) in [(100_000, 3_000), (7, 1_000), (50_000, 1), (50_001, 5_000)] {
        let part = read(&mut reader, from as u64, count);
        let off = off_by(&part, &whole[from..from + count]);
        assert!(off < NOISE, "from {from}: {off}");
    }
    let end = read(&mut reader, 143_990, 20);
    assert_eq!(end[10..], [0.0; 10], "silent behind the end");
    assert_eq!(read(&mut reader, u64::MAX - 5, 4), [0.0; 4]);
}

#[test]
fn a_trimmed_clips_sound_starts_with_its_first_frame() {
    let dir = TempDir::new("sound-trimmed");
    let (clip, cut) = (dir.join("clip.mp4"), dir.join("cut.mp4"));
    write_clip(&clip, &[Game], None);
    trim(&clip, &cut, frames(45), frames(74), &[true]).unwrap();
    let whole = read(&mut SoundReader::open(&clip, Game).unwrap().unwrap(), 0, 144_000);
    let mut reader = SoundReader::open(&cut, Game).unwrap().unwrap();
    assert_eq!(reader.total(), 48_000);
    let part = read(&mut reader, 0, 48_000);
    assert!(off_by(&part, &whole[72_000..120_000]) < NOISE, "from the frame at 1.5 s on");
}
