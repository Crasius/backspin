//! A track with other sound: its own frames change, all else stays, and nothing moves.

use bsp_media::test_support::{TempDir, write_clip};
use bsp_media::{MediaError, Mp4File, resound, sound};
use bsp_model::clip::AudioTrackKind::{Game, Microphone, System};

#[test]
fn only_the_named_track_changes() {
    let dir = TempDir::new("resound");
    let (src, dst) = (dir.join("a.mp4"), dir.join("b.mp4"));
    write_clip(&src, &[Game, Microphone], None);
    let from = Mp4File::open(&src).unwrap();
    let track = from.track(2).unwrap();
    let asc = track.spec.as_audio().unwrap().asc.clone();
    let frames: Vec<Vec<u8>> = (0..track.samples.len()).map(|at| vec![7; 10 + at % 5]).collect();
    assert!(matches!(
        resound(&src, &dst, Microphone, (&asc, &frames[1..])),
        Err(MediaError::InvalidInput(_))
    ));
    assert!(resound(&src, &dst, System, (&asc, &frames)).is_err(), "no such track");
    assert!(!dst.exists());
    resound(&src, &dst, Microphone, (&asc, &frames)).unwrap();
    let made = Mp4File::open(&dst).unwrap();
    assert_eq!(made.tracks().len(), 3);
    assert_eq!(made.duration(), from.duration());
    let (mut old, mut new) = (Vec::new(), Vec::new());
    for index in 0..3 {
        let (was, is) = (from.track(index).unwrap(), made.track(index).unwrap());
        assert_eq!(was.samples.len(), is.samples.len(), "track {index}");
        for at in 0..was.samples.len() {
            from.read_sample(index, at, &mut old).unwrap();
            made.read_sample(index, at, &mut new).unwrap();
            let wanted = if index == 2 { frames.get(at) } else { Some(&old) };
            assert_eq!(Some(&new), wanted);
            let time = |track: &bsp_media::Track| track.presentation_time(track.samples[at].pts);
            assert_eq!(time(was), time(is), "track {index}, sample {at}");
        }
    }
}

#[test]
fn the_sound_comes_out_whole() {
    let dir = TempDir::new("resound-sound");
    let src = dir.join("a.mp4");
    write_clip(&src, &[Microphone], None);
    let track = Mp4File::open(&src).unwrap().track(1).unwrap().samples.len();
    match sound(&src, Microphone) {
        Ok(sound) => {
            assert_eq!((sound.channels, sound.sample_rate), (2, 48_000));
            assert_eq!(sound.samples.len(), track * 1024 * 2);
        }
        Err(error) => panic!("{error}"),
    }
}
