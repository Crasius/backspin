//! Fragmented recordings: one fragment per GOP, round trip, crash cuts, allocation-free push.

use std::fs;

use bsp_media::codec::av1::strip_temporal_delimiters;
use bsp_media::test_support::{
    PRIMING, TempDir, fixture, moof_offsets, push_fixture, record, recording_writer,
    top_level_boxes,
};
use bsp_media::{Durability, Edit, FragmentWriter, MediaError, Mp4File, Sample};
use bsp_model::time::TimeSpan;
use bsp_testkit::count_allocations;

#[test]
fn a_recording_has_one_fragment_per_gop_and_reads_back_every_sample() {
    let dir = TempDir::new("frag-round-trip");
    let path = dir.join("rec.mp4");
    let summary = record(&path);
    let fx = fixture();
    assert_eq!((summary.fragments, summary.dropped), (3, 0));
    assert_eq!(summary.samples, [90, u64::try_from(fx.aac.len()).unwrap()]);
    let boxes = top_level_boxes(&fs::read(&path).unwrap());
    assert_eq!(boxes, ["ftyp", "moov", "moof", "mdat", "moof", "mdat", "moof", "mdat", "mfra"]);

    let file = Mp4File::open(&path).unwrap();
    assert!(file.is_fragmented() && !file.truncated());
    let video = file.track(0).unwrap();
    assert_eq!(video.spec, fx.video);
    assert_eq!(video.samples.len(), 90);
    assert!(video.samples.iter().enumerate().all(|(i, s)| s.keyframe == (i % 30 == 0)));
    assert!(
        video.samples.iter().enumerate().all(|(i, s)| s.pts == i64::try_from(i).unwrap() * 3000)
    );
    let mut buf = Vec::new();
    for (i, frame) in fx.frames.iter().enumerate() {
        file.read_sample(0, i, &mut buf).unwrap();
        assert_eq!(buf, strip_temporal_delimiters(frame), "video sample {i}");
    }
    let audio = file.track(1).unwrap();
    assert_eq!(audio.samples.len(), fx.aac.len());
    file.read_sample(1, 7, &mut buf).unwrap();
    assert_eq!(buf, fx.aac[7]);
    // Presentation starts at the first keyframe; the audio's priming is hidden; durations were
    // patched in at finish.
    assert_eq!(video.edit, Edit { empty: 0, media_time: 0, duration: 270_000 });
    assert_eq!(audio.edit.media_time, i64::from(PRIMING));
    assert_eq!(audio.presentation_time(i64::from(PRIMING)), TimeSpan::ZERO);
    assert_eq!(summary.duration, file.duration());
    assert!(file.duration() >= TimeSpan::from_secs(3));
}

#[test]
fn a_recording_cut_mid_write_opens_to_its_last_whole_fragment() {
    let dir = TempDir::new("frag-cut");
    let path = dir.join("rec.mp4");
    record(&path);
    let bytes = fs::read(&path).unwrap();
    // A cut anywhere in fragment k keeps fragments 0..k.
    let cut = dir.join("cut.mp4");
    for (fragment, start) in moof_offsets(&bytes).iter().enumerate() {
        for offset in [1, 9, 200, 4000] {
            fs::write(&cut, &bytes[..start + offset]).unwrap();
            let file = Mp4File::open(&cut).unwrap();
            assert!(file.truncated(), "fragment {fragment} cut at +{offset}");
            assert_eq!(
                file.track(0).unwrap().samples.len(),
                30 * fragment,
                "fragment {fragment} cut at +{offset}"
            );
        }
    }
    // Cut right after the last fragment: the mfra is gone, everything else is there.
    fs::write(&cut, &bytes[..bytes.len() - 100]).unwrap();
    assert_eq!(Mp4File::open(&cut).unwrap().track(0).unwrap().samples.len(), 90);
}

#[test]
fn a_writer_dropped_without_finish_leaves_a_playable_file() {
    let dir = TempDir::new("frag-crash");
    let path = dir.join("rec.mp4");
    let mut writer = recording_writer(&path, Durability::PowerLoss);
    push_fixture(&mut writer);
    assert_eq!(writer.fragments(), 2, "the third GOP is still open");
    drop(writer);
    let file = Mp4File::open(&path).unwrap();
    let video = file.track(0).unwrap();
    assert_eq!(video.samples.len(), 60);
    assert_eq!(video.edit.duration, 0, "open length until finish");
    assert_eq!(video.presented_duration(), TimeSpan::from_secs(2));
}

#[test]
fn video_before_the_first_keyframe_is_dropped_and_bad_input_is_refused() {
    let dir = TempDir::new("frag-input");
    let fx = fixture();
    let video = fx.video_samples();
    let mut writer = FragmentWriter::create(
        &dir.join("rec.mp4"),
        std::slice::from_ref(&fx.video),
        Durability::default(),
        None,
    )
    .unwrap();
    writer.push(0, video[29]).unwrap();
    writer.push(0, video[30]).unwrap();
    assert!(matches!(writer.push(0, video[30]), Err(MediaError::InvalidInput(_))));
    assert!(writer.push(1, video[31]).is_err(), "no such track");
    let empty = Sample { data: &[], ..video[31] };
    assert!(writer.push(0, empty).is_err());
    let summary = writer.finish().unwrap();
    assert_eq!((summary.dropped, summary.samples.as_slice()), (1, &[1][..]));
    assert!(
        FragmentWriter::create(
            &dir.join("rec.mp4"),
            std::slice::from_ref(&fx.video),
            Durability::default(),
            None
        )
        .is_err(),
        "never overwrites"
    );
    assert!(
        FragmentWriter::create(&dir.join("none.mp4"), &[], Durability::default(), None).is_err()
    );
}

#[test]
fn push_and_fragment_writes_allocate_nothing_after_warm_up() {
    let dir = TempDir::new("frag-alloc");
    let fx = fixture();
    let frame = fx.frame_ticks();
    let mut writer = recording_writer(&dir.join("rec.mp4"), Durability::ProcessCrash);
    // Real bytes, synthetic timing: GOPs of 30 frames, two audio packets of 800 ticks (1/60 s)
    // per video frame.
    let step = |n: i64, writer: &mut FragmentWriter| {
        let index = usize::try_from(n % 90).unwrap();
        let keyframe = n % 30 == 0;
        let data = if keyframe { &fx.frames[0] } else { &fx.frames[index.max(1)] };
        writer.push(0, Sample { data, pts: n * frame, duration: 3000, keyframe }).unwrap();
        for k in 0..2 {
            let packet = n * 2 + k;
            let data = &fx.aac[usize::try_from(packet % 100).unwrap()];
            writer
                .push(1, Sample { data, pts: packet * 800, duration: 800, keyframe: true })
                .unwrap();
        }
    };
    for n in 0..300 {
        step(n, &mut writer);
    }
    let ((), allocations) = count_allocations(|| {
        for n in 300..3634 {
            step(n, &mut writer);
        }
    });
    assert_eq!(allocations, 0, "10,000 pushes and their fragment writes");
    writer.finish().unwrap();
}
