//! The films of an export: which picture shows when, without a card, and the finished video with one on it.

use std::io::BufWriter;

use bsp_draw::reel;
use bsp_media::{ClipTrack, ClipWriter, MediaTime, Sample, Window};
use bsp_model::clip::overlay::films::FilmId;

use super::*;
use crate::export::source::films::Source;

/// The fixture's frames as a video of `fps`, frame `long` of it lasting a tenth of a second, presented in
/// `window` (in its frames).
fn video_at(path: &Path, fps: u32, long: Option<usize>, window: Option<[i64; 2]>) {
    let fixture = fixture();
    let TrackSpec::Video(spec) = &fixture.video else { panic!("the fixture's video") };
    let own = i64::from(spec.timescale / fps);
    let mut pts = 0;
    let samples: Vec<Sample<'_>> = fixture
        .video_samples()
        .into_iter()
        .enumerate()
        .map(|(number, sample)| {
            let ticks =
                if Some(number) == long { spec.timescale / 10 } else { spec.timescale / fps };
            let sample = Sample { pts, duration: ticks, ..sample };
            pts += i64::from(ticks);
            sample
        })
        .collect();
    let spec = TrackSpec::Video(VideoSpec { frame_rate: FrameRate::fps(fps), ..spec.clone() });
    let window = window.map(|frames| {
        let [start, end] = frames.map(|frame| MediaTime::new(frame * own, spec.timescale()));
        Window { start, end }
    });
    let tracks = [ClipTrack { spec: &spec, samples: &samples }];
    ClipWriter { tracks: &tracks, window, created: None }.write(path).unwrap();
}

/// A film `size` large in the middle of `middle`, on a clip of 320 by 180.
fn film(file: &Path, source: reel::Source, (middle, size): ([f32; 2], [f32; 2])) -> reel::Film {
    let stands = Stands { middle, size };
    reel::Film { over: 0, id: 7, file: file.to_owned(), source, shown: None, stands, round: 0.0 }
}

fn reel(films: Vec<reel::Film>) -> Reel {
    Reel { size: [320.0, 180.0], rate: [60, 1], layers: 0, films }
}

/// What the whole of `clip` becomes at `rate` frames a second, or with its own frames.
fn target(clip: &Clip, rate: Option<u32>) -> Target {
    let whole = Target::resolve(&Video::AsSource, &Sound::Copy { keep: Vec::new() }, clip).unwrap();
    let Some(rate) = rate.map(FrameRate::fps) else { return whole };
    let (starts, end) = clip.starts();
    let pick = Pick::at_rate(&starts, end, clip.track.timescale(), rate);
    Target { plan: Plan { frame_rate: rate, ..whole.plan }, pick, paced: true, ..whole }
}

/// Every frame of a new video shows the film's picture of its own time, one that shows the clip's frame
/// once more too.
#[test]
fn a_film_goes_by_the_new_videos_time() {
    let dir = TempDir::new("export-film-times");
    let path = |name: &str| dir.join(name);
    // 144 frames a second, one of them for fourteen; a film of 60, whole and with an edit list.
    video_at(&path("clip.mp4"), 144, Some(40), None);
    video_at(&path("film.mp4"), 60, None, None);
    video_at(&path("cut.mp4"), 60, None, Some([5, 25]));
    let clip = Clip::open(&path("clip.mp4"), None).unwrap();
    let shown = |file: &str, start: i64, on: Option<[i64; 2]>, rate: Option<u32>| {
        let video = reel::Source::Video { start };
        let own = film(&path(file), video, ([0.5; 2], [80.0, 45.0]));
        let reel = reel(vec![reel::Film { shown: on, ..own }]);
        let films = Film::all(&reel, &clip, &target(&clip, rate)).unwrap();
        films.into_iter().next().map(|film| film.pictures)
    };
    let sixty = target(&clip, Some(60)).pick;
    assert!((0..90).any(|frame| sixty.shows(frame) > 1), "the long frame shows several times");
    let count = sixty.frames();
    let ascending = |from: usize, count: usize| (from..from + count).map(Some).collect::<Vec<_>>();

    assert_eq!(shown("film.mp4", 0, None, Some(60)).unwrap(), ascending(0, count));
    // It began 2.5 pictures before the clip, whose first frame shows the rest of the third.
    let early = shown("film.mp4", -416_667, None, Some(60)).unwrap();
    assert_eq!(early, ascending(2, count));
    // It begins with the clip's third frame, or shows from there on only.
    let mut late = vec![None, None];
    late.extend(ascending(0, count - 2));
    assert_eq!(shown("film.mp4", 333_333, None, Some(60)).unwrap(), late);
    let window = shown("film.mp4", 0, Some([333_333, 666_667]), Some(60)).unwrap();
    let expected: Vec<_> =
        (0..count).map(|frame| (2..4).contains(&frame).then_some(frame)).collect();
    assert_eq!(window, expected);
    // What its edit list hides shows nowhere.
    let mut cut = ascending(5, 20);
    cut.resize(count, None);
    assert_eq!(shown("cut.mp4", 0, None, Some(60)).unwrap(), cut);
    // With the clip's own frames: five pictures to twelve of them, until the long one.
    let own = shown("film.mp4", 0, None, None).unwrap();
    let twelve: Vec<_> = (0..41).map(|frame| Some(frame * 5 / 12)).collect();
    assert_eq!((own.len(), &own[..41]), (90, &twelve[..]));
    // Neither before the clip nor after it.
    for start in [-20_000_000, 20_000_000] {
        assert_eq!(shown("film.mp4", start, None, Some(60)), None, "{start}");
    }
}

/// A part of the clip: the film's times are the whole clip's.
#[test]
fn a_film_on_a_part_shows_what_it_showed_there_and_is_missed_only_where_it_shows() {
    let dir = TempDir::new("export-film-part");
    let source = pattern_clip(&dir, &[]);
    let film_of = |name: &str| {
        let video = reel::Source::Video { start: 0 };
        film(&dir.join(name), video, ([0.25, 0.5], [160.0, 90.0]))
    };
    let clip = Clip::open(&source, Some(second_part())).unwrap();
    let all = |film: reel::Film| Film::all(&reel(vec![film]), &clip, &target(&clip, None));
    let [on_part] = &all(reel::Film { round: 9.0, ..film_of("clip.mp4") }).unwrap()[..] else {
        panic!("one film")
    };
    assert_eq!(on_part.pictures, (30..60).map(Some).collect::<Vec<_>>());
    let own = bsp_gpu::Stands { corner: [0.0, 45.0], size: [160.0, 90.0], radius: 9.0 };
    assert_eq!((on_part.stands, on_part.place), (own, 0));
    let Source::Video(video) = &on_part.source else { panic!("a video") };
    assert_eq!((video.key, video.first, video.last), (30, 30, 59), "only what shows is decoded");

    // With fewer frames too: every second of its pictures, from the part's start on.
    let films = reel(vec![film_of("clip.mp4")]);
    let halved = Film::all(&films, &clip, &target(&clip, Some(15))).unwrap();
    assert_eq!(halved[0].pictures, (30..60).step_by(2).map(Some).collect::<Vec<_>>());

    let gone = all(film_of("gone.mp4")).err().expect("it is missing");
    assert!(matches!(&gone, ExportError::Film { id, .. } if *id == FilmId::from_u32(7)), "{gone}");
    // It ends before the part begins.
    let before = reel::Film { shown: Some([0, 5_000_000]), ..film_of("gone.mp4") };
    assert!(all(before).unwrap().is_empty());
}

#[test]
fn a_still_picture_is_read_as_colours_and_alpha_whatever_its_file_holds() {
    use png::ColorType::{Grayscale, GrayscaleAlpha, Rgb, Rgba};
    let dir = TempDir::new("export-film-still");
    let clip = Clip::open(&pattern_clip(&dir, &[]), None).unwrap();
    let cases: [(_, &[u8], &[u8]); 4] = [
        (Grayscale, &[9, 200], &[9, 9, 9, 255, 200, 200, 200, 255]),
        (GrayscaleAlpha, &[9, 0, 200, 40], &[9, 9, 9, 0, 200, 200, 200, 40]),
        (Rgb, &[1, 2, 3, 4, 5, 6], &[1, 2, 3, 255, 4, 5, 6, 255]),
        (Rgba, &[1, 2, 3, 0, 4, 5, 6, 90], &[1, 2, 3, 0, 4, 5, 6, 90]),
    ];
    for (kind, samples, expected) in cases {
        let path = dir.join("logo.png");
        let mut encoder =
            png::Encoder::new(BufWriter::new(std::fs::File::create(&path).unwrap()), 2, 1);
        encoder.set_color(kind);
        encoder.write_header().unwrap().write_image_data(samples).unwrap();
        let logo = film(&path, reel::Source::Picture, ([0.5; 2], [2.0, 1.0]));
        let logo = reel::Film { shown: Some([0, 10_000_000]), ..logo };
        let films = Film::all(&reel(vec![logo]), &clip, &target(&clip, None)).unwrap();
        let [Film { source: Source::Still { size, pixels }, pictures, .. }] = &films[..] else {
            panic!("a still picture")
        };
        assert_eq!((*size, &pixels[..]), (FrameSize::new(2, 1), expected), "{kind:?}");
        let shows = pictures.iter().filter(|picture| **picture == Some(0)).count();
        assert_eq!((shows, pictures.len()), (30, 90), "a second of three");
    }
    std::fs::write(dir.join("logo.png"), b"no picture").unwrap();
    let logo = film(&dir.join("logo.png"), reel::Source::Picture, ([0.5; 2], [2.0, 1.0]));
    let failed = Film::all(&reel(vec![logo]), &clip, &target(&clip, None));
    assert!(matches!(failed, Err(ExportError::Film { .. })));
}

/// The finished video, decoded again: beside the film the clip's picture, in its place the film's of that
/// frame's time and neither the one before nor the one after, over or under what an add-on drew.
#[test]
#[ignore = "gpu: a D3D11 device on the high-performance adapter, its hardware encoder and decoder"]
fn an_exported_film_shows_the_picture_of_every_new_frames_time() {
    const PLACE: Area = [160, 90, 320, 180];
    let dir = TempDir::new("export-film");
    let (source, other) = (dir.join("clip.mp4"), dir.join("film.mp4"));
    video_at(&source, 144, Some(40), None);
    video_at(&other, 60, None, None);
    // The film began ten pictures before the clip.
    let video = reel::Source::Video { start: -1_666_667 };
    let friend = film(&other, video, ([0.75, 0.75], [160.0, 90.0]));
    let clip = Clip::open(&source, None).unwrap();
    let sixty = target(&clip, Some(60)).pick;
    let frames = sixty.frames();
    let pictures: Vec<Shown> = decoded(&other, &(0..test_support::FRAMES).collect::<Vec<_>>());
    let small: Vec<Shown> = pictures.iter().map(|picture| picture.at(160, 90)).collect();
    // A white key from an add-on, once under the film and once over it, on its left upper corner.
    for over in [1, 0] {
        let layers = dir.join("over.bin");
        let friend = reel::Film { over, ..friend.clone() };
        let head = Reel { layers: 1, ..reel(vec![friend]) };
        let mut writer = Writer::new(std::fs::File::create(&layers).unwrap(), &head).unwrap();
        let key = Drawing::new(40.0, 40.0).rect([0.0; 2], [40.0; 2], 0.0, WHITE);
        let stands = Stands { middle: [0.5, 0.5], size: [40.0, 40.0] };
        let drawn = vec![key; 240];
        writer.add(&Stretch { layer: 0, stands, first: 0, frames: drawn }).unwrap();
        writer.finish().unwrap();
        let destination = dir.join(&format!("out-{over}.mp4"));
        let job = Job {
            video: Video::Preset {
                codec: VideoCodec::Hevc,
                limit: Limit::Bitrate(Bitrate::from_mbps(40)),
                picture: bsp_model::settings::Picture::Source,
                frame_rate: bsp_model::settings::RateCap::Fps60,
            },
            sound: Sound::Copy { keep: Vec::new() },
            ..overlay_job(&source, destination.clone(), layers)
        };
        let report = run(&job, &still(), &Control::new(), &mut |_| {}).expect("the export runs");
        assert_eq!(usize::try_from(report.frames).unwrap(), frames);
        let exported = decoded(&destination, &(0..frames).collect::<Vec<_>>());
        for (frame, exported) in exported.iter().enumerate() {
            let film = exported.part(PLACE);
            // Beside the key, which covers the corner or is covered there.
            let off =
                |picture: usize| luma_difference(&film, &small[picture], &[[0, 0, 24, 24]], false);
            let own = frame + 10;
            let (is, before, after) = (off(own), off(own - 1), off(own + 1));
            assert!(
                is < before && is < after,
                "frame {frame}: the film's picture {own} is off by {is:.2}, its neighbours by \
                 {before:.2} and {after:.2}"
            );
            let corner =
                [[162, 92, 178, 108], [142, 72, 158, 88]].map(|at| mean_luma(exported, at));
            let is_covered = corner[0] < 200.0;
            assert!(corner[1] > 225.0, "frame {frame}: the key stands beside the film");
            assert_eq!(is_covered, over == 1, "frame {frame}: {corner:?}, the film over {over}");
        }
    }
}
