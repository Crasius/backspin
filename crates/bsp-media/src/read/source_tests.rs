//! The reader over a [`ByteSource`]: a boxed source opens like the file, a fast-start clip opens
//! from the bytes before its `mdat`, a failing read names the source's path, a replaced file has
//! another identity, and reading samples allocates nothing after warm-up.

use std::fs;

use bsp_model::clip::AudioTrackKind;
use bsp_testkit::count_allocations;

use crate::error::MediaError;
use crate::read::{ByteSource, CountingSource, FileSource, Mp4File};
use crate::test_support::{TempDir, record, top_level_boxes, write_clip};

/// The counting allocator proves the read path allocation-free (RS-ENG-02); it counts per
/// thread, so the other tests of this binary do not disturb it.
#[global_allocator]
static ALLOCATOR: bsp_testkit::CountingAllocator = bsp_testkit::CountingAllocator;

/// Every sample of every track, read through `file`.
fn all_samples(file: &Mp4File) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for (track, entry) in file.tracks().iter().enumerate() {
        for index in 0..entry.samples.len() {
            let mut buf = Vec::new();
            file.read_sample(track, index, &mut buf).unwrap();
            out.push(buf);
        }
    }
    out
}

#[test]
fn a_boxed_source_opens_to_the_same_tracks_and_samples_as_the_path() {
    let dir = TempDir::new("source-same");
    let clip = dir.join("clip.mp4");
    write_clip(&clip, &[AudioTrackKind::Game, AudioTrackKind::Microphone], None);
    let recording = dir.join("rec.mp4");
    record(&recording);
    for path in [clip, recording] {
        let by_path = Mp4File::open(&path).unwrap();
        let source = CountingSource::new(fs::read(&path).unwrap(), "tag");
        let by_source = Mp4File::from_source(Box::new(source)).unwrap();
        assert_eq!(by_source.tracks(), by_path.tracks(), "{}", path.display());
        assert_eq!(
            (by_source.file_size(), by_source.is_fragmented(), by_source.truncated()),
            (by_path.file_size(), by_path.is_fragmented(), by_path.truncated()),
        );
        assert_eq!(by_source.duration(), by_path.duration());
        assert_eq!(all_samples(&by_source), all_samples(&by_path), "{}", path.display());
        assert_eq!(by_path.path(), path, "a file's path is the one it was opened with");
    }
}

#[test]
fn a_fast_start_clip_opens_from_the_bytes_before_its_mdat() {
    let dir = TempDir::new("source-fast-start");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    let bytes = fs::read(&path).unwrap();
    assert_eq!(top_level_boxes(&bytes), ["ftyp", "moov", "mdat"]);
    let source = CountingSource::new(bytes, "tag");
    let log = source.log();
    let file = Mp4File::from_source(Box::new(source)).unwrap();
    // One header per box and the moov's body; nothing of the samples.
    assert_eq!(log.count(), 4, "{:?}", log.reads());
    let first = file.tracks().iter().filter_map(|t| t.samples.first()).map(|s| s.offset).min();
    // The last header read is the mdat's: 16 bytes at a header of 8.
    assert!(log.furthest() <= first.unwrap() + 8, "no sample was read: {:?}", log.reads());
}

#[test]
fn a_read_that_fails_is_an_io_error_with_the_sources_path() {
    let dir = TempDir::new("source-fails");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    let bytes = fs::read(&path).unwrap();
    // During the open: the moov's body does not arrive.
    let source = CountingSource::new(bytes.clone(), "tag").failing_from(64);
    let named = source.path().to_path_buf();
    let Err(MediaError::Io { action, path: failed, .. }) = Mp4File::from_source(Box::new(source))
    else {
        panic!("the open went through");
    };
    assert_eq!((action, failed), ("read", named));
    // After the open: the index is there, the samples from an offset on are not.
    let lost = Mp4File::open(&path).unwrap().samples(0)[40].offset;
    let source = CountingSource::new(bytes, "tag").failing_from(lost);
    let file = Mp4File::from_source(Box::new(source)).unwrap();
    let mut buf = Vec::new();
    file.read_sample(0, 39, &mut buf).unwrap();
    assert!(matches!(file.read_sample(0, 40, &mut buf), Err(MediaError::Io { .. })));
}

#[test]
fn a_replaced_file_has_another_identity_and_the_same_file_keeps_its_own() {
    let dir = TempDir::new("source-identity");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    let first = FileSource::open(&path).unwrap();
    let again = FileSource::open(&path).unwrap();
    assert_eq!(first.identity(), again.identity());
    assert_eq!(first.len(), fs::metadata(&path).unwrap().len());
    let before = first.identity().clone();
    drop((first, again));
    fs::remove_file(&path).unwrap();
    write_clip(&path, &[AudioTrackKind::Game, AudioTrackKind::Microphone], None);
    assert_ne!(*FileSource::open(&path).unwrap().identity(), before);
}

#[test]
fn reading_samples_allocates_nothing_after_warm_up() {
    let dir = TempDir::new("source-alloc");
    let path = dir.join("clip.mp4");
    write_clip(&path, &[AudioTrackKind::Game], None);
    let file = Mp4File::open(&path).unwrap();
    let counts = [file.samples(0).len(), file.samples(1).len()];
    let mut buf = Vec::new();
    let mut step = |n: usize| {
        let track = n % 2;
        file.read_sample(track, n % counts[track], &mut buf).unwrap();
    };
    // The warm-up grows the buffer to the largest sample.
    for n in 0..2 * counts[0].max(counts[1]) {
        step(n);
    }
    let ((), allocations) = count_allocations(|| {
        for n in 0..10_000 {
            step(n);
        }
    });
    assert_eq!(allocations, 0, "10,000 sample reads through the boxed source");
}
