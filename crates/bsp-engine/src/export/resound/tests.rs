//! The copy with other sound, on a generated clip: no graphics card is asked.

use std::path::Path;

use bsp_media::Mp4File;
use bsp_media::sound::SoundReader;
use bsp_media::test_support::{TempDir, write_clip};
use bsp_model::clip::AudioTrackKind::{self, Game, Microphone, System};
use bsp_model::time::{ManualClock, TimeSpan, Timestamp, WallTime};

use super::*;

const SECOND: usize = SAMPLE_RATE as usize;

/// Every sample of `track` of the file at `path`: its bytes and when it is.
fn samples(path: &Path, track: usize) -> Vec<(i64, Vec<u8>)> {
    let file = Mp4File::open(path).unwrap();
    let all = file.samples(track).iter().enumerate();
    all.map(|(at, sample)| {
        let mut bytes = Vec::new();
        file.read_sample(track, at, &mut bytes).unwrap();
        (sample.pts, bytes)
    })
    .collect()
}

fn heard(path: &Path, kind: AudioTrackKind) -> Vec<f32> {
    let mut reader = SoundReader::open(path, kind).unwrap().unwrap();
    let mut sound = vec![0.0; usize::try_from(reader.total()).unwrap()];
    reader.read(0, &mut sound).unwrap();
    sound
}

#[test]
fn one_track_gets_the_new_sound_at_its_time_and_the_rest_stays_byte_for_byte() {
    let dir = TempDir::new("resound");
    let (source, sound) = (dir.join("clip.mp4"), dir.join("new.sound"));
    write_clip(&source, &[Game, Microphone], None);
    // A second of a tone, a second of silence, a broken sample, and nothing for the last second.
    #[expect(clippy::cast_precision_loss, reason = "a second of samples")]
    let tone = |at: usize| (at as f32 * std::f32::consts::TAU * 440.0 / SAMPLE_RATE as f32).sin();
    let mut new: Vec<f32> = (0..SECOND).map(|at| tone(at) * 0.5).collect();
    new.resize(2 * SECOND, 0.0);
    let wanted: Vec<f32> = new.iter().copied().chain(std::iter::repeat_n(0.0, SECOND)).collect();
    new.push(f32::NAN);
    let bytes: Vec<u8> = new.iter().flat_map(|sample| sample.to_le_bytes()).collect();
    std::fs::write(&sound, bytes).unwrap();
    let job = ResoundJob { source, destination: dir.join("made.mp4"), track: Microphone, sound };

    let clock = ManualClock::new(Timestamp::default(), WallTime::default());
    let mut steps = Vec::new();
    let made = run(&job, (&clock, &Control::new()), &mut |done| steps.push(done)).unwrap();
    assert_eq!((made.duration, made.tracks), (TimeSpan::from_secs(3), vec![Game, Microphone]));
    assert!(steps.is_sorted() && steps.last() == Some(&WHOLE), "{steps:?}");
    for track in [0, 1] {
        assert_eq!(samples(&job.destination, track), samples(&job.source, track), "track {track}");
    }
    let heard = heard(&job.destination, Microphone);
    assert_eq!(heard.len(), wanted.len());
    // Without the edges of the tone, where a codec's echo is.
    for (from, to) in [(2_048, SECOND - 2_048), (SECOND + 2_048, 3 * SECOND)] {
        let pairs = heard[from..to].iter().zip(&wanted[from..to]);
        let off = pairs.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(off < 0.03, "from sample {from}: off by {off}");
    }

    // A track the clip lacks, and a cancel, leave nothing.
    let missing = ResoundJob { track: System, destination: dir.join("none.mp4"), ..job.clone() };
    assert!(run(&missing, (&clock, &Control::new()), &mut |_| {}).is_err());
    let control = Control::new();
    let ended = run(
        &ResoundJob { destination: dir.join("none.mp4"), ..job },
        (&clock, &control),
        &mut |done| {
            if done >= FILE_FROM {
                control.cancel();
            }
        },
    );
    assert!(matches!(ended, Err(ExportError::Cancelled)), "{ended:?}");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 3);
}
