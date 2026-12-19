//! [`Layout`]: written, read back and equal to a fresh walk for both file layouts and a cut
//! recording; a file opens from it without a read; it opens only its own object; stored bytes
//! that are not a layout end in errors.

use std::fs;

use bsp_model::clip::AudioTrackKind;

use crate::error::MediaError;
use crate::read::{ByteSource, CountingSource, FileSource, Layout, Mp4File};
use crate::test_support::{TempDir, record, write_clip, write_cut_recording};

#[test]
fn a_layout_is_stored_read_back_and_opens_the_file_as_a_fresh_walk_does() {
    let dir = TempDir::new("layout-round-trip");
    let (clip, recording, cut) = (dir.join("clip.mp4"), dir.join("rec.mp4"), dir.join("cut.mp4"));
    write_clip(&clip, &[AudioTrackKind::Game], None);
    record(&recording);
    write_cut_recording(&cut);
    for (path, fragments) in [(clip, 0), (recording, 3), (cut, 2)] {
        let name = path.display();
        let local = FileSource::open(&path).unwrap();
        let walked = Layout::walk(&local).unwrap();
        assert!(walked.describes(&local), "{name}");
        // Stored beside the object and read back.
        let stored = path.with_extension("layout");
        fs::write(&stored, walked.encode().unwrap()).unwrap();
        let read_back = Layout::decode(&fs::read(&stored).unwrap()).unwrap();
        assert_eq!(read_back, walked, "{name}");

        let fresh = Mp4File::open(&path).unwrap();
        let source = CountingSource::new(fs::read(&path).unwrap(), "etag-1");
        let log = source.log();
        let bound = read_back.bound_to(source.identity().clone());
        let laid = Mp4File::from_layout(Box::new(source), &bound).unwrap();
        assert_eq!(log.count(), 0, "{name}: opened without a read");
        assert_eq!(laid.tracks(), fresh.tracks(), "{name}");
        assert_eq!(
            (laid.is_fragmented(), laid.truncated(), laid.duration(), laid.file_size()),
            (fresh.is_fragmented(), fresh.truncated(), fresh.duration(), fresh.file_size()),
            "{name}"
        );
        assert_eq!((laid.is_fragmented(), laid.truncated()), (fragments > 0, fragments == 2));
        let frames = if fragments == 0 { 90 } else { 30 * fragments };
        assert_eq!(laid.samples(0).len(), frames, "{name}");
        // The samples come from the object, at the offsets the layout gave.
        let (mut from_layout, mut from_walk) = (Vec::new(), Vec::new());
        laid.read_sample(0, frames - 1, &mut from_layout).unwrap();
        fresh.read_sample(0, frames - 1, &mut from_walk).unwrap();
        assert_eq!(from_layout, from_walk, "{name}");
        assert_eq!(log.count(), 1, "{name}: one read for one sample");
    }
}

#[test]
fn a_walk_of_a_recording_reads_every_fragment_and_its_layout_is_its_index() {
    let dir = TempDir::new("layout-size");
    let path = dir.join("rec.mp4");
    record(&path);
    let bytes = fs::read(&path).unwrap();
    let source = CountingSource::new(bytes.clone(), "etag-1");
    let log = source.log();
    let layout = Layout::walk(&source).unwrap();
    // ftyp, moov, three times moof and mdat, mfra: nine headers, and four bodies.
    assert_eq!(log.count(), 13, "{:?}", log.reads());
    let headers = log.reads().iter().filter(|range| range.end - range.start <= 16).count();
    assert_eq!(headers, 9, "a header read per top-level box, across the whole file");
    let stored = layout.encode().unwrap().len();
    let file = Mp4File::from_source(Box::new(source)).unwrap();
    let samples: usize = file.tracks().iter().map(|track| track.samples.len()).sum();
    eprintln!(
        "layout: {stored} bytes for {} bytes of recording, 3 fragments, {samples} samples",
        bytes.len()
    );
    assert!(stored < bytes.len() / 4, "{stored} of {}", bytes.len());
}

#[test]
fn a_layout_opens_only_the_object_it_describes() {
    let dir = TempDir::new("layout-bound");
    let path = dir.join("rec.mp4");
    record(&path);
    let bytes = fs::read(&path).unwrap();
    let layout = Layout::walk(&CountingSource::new(bytes.clone(), "etag-1")).unwrap();
    let open = |source: CountingSource| Mp4File::from_layout(Box::new(source), &layout);
    assert!(open(CountingSource::new(bytes.clone(), "etag-1")).is_ok());
    // The object was replaced: another entity tag, or another length.
    let replaced = open(CountingSource::new(bytes.clone(), "etag-2"));
    assert!(matches!(replaced, Err(MediaError::InvalidInput(_))));
    let shorter = open(CountingSource::new(bytes[..bytes.len() - 1].to_vec(), "etag-1"));
    assert!(matches!(shorter, Err(MediaError::InvalidInput(_))));
    // The local file's layout does not open the object until it is bound to it.
    let local = Layout::walk(&FileSource::open(&path).unwrap()).unwrap();
    let object = CountingSource::new(bytes, "etag-1");
    assert!(!local.describes(&object));
    assert_eq!(local.bound_to(object.identity().clone()), layout);
}

#[test]
fn stored_bytes_that_are_no_layout_end_in_errors() {
    let dir = TempDir::new("layout-hostile");
    let path = dir.join("rec.mp4");
    record(&path);
    let source = CountingSource::new(fs::read(&path).unwrap(), "etag-1");
    let good = Layout::walk(&source).unwrap().encode().unwrap();
    assert!(Layout::decode(&good).is_ok());
    // Cut anywhere: an error, never a panic and never a shorter layout.
    for cut in 0..good.len() {
        assert!(Layout::decode(&good[..cut]).is_err(), "cut at {cut}");
    }
    let patched = |at: usize, value: &[u8]| {
        let mut bytes = good.clone();
        bytes[at..at + value.len()].copy_from_slice(value);
        Layout::decode(&bytes)
    };
    assert!(matches!(patched(0, b"moov"), Err(MediaError::Malformed(_))), "magic");
    assert!(matches!(patched(4, &2u32.to_be_bytes()), Err(MediaError::Unsupported(_))), "version");
    assert!(matches!(patched(16, &[2]), Err(MediaError::Malformed(_))), "flag");
    // After the flag: the identity's length (4 bytes) and its six bytes ("etag-1"), the box
    // count, then the first box: its kind, its offset and its body's length.
    let huge = u32::MAX.to_be_bytes();
    assert!(patched(17, &huge).is_err(), "identity length");
    assert!(patched(27, &huge).is_err(), "box count");
    assert!(matches!(patched(31, &[9]), Err(MediaError::Malformed(_))), "box kind");
    assert!(patched(40, &huge).is_err(), "body length");
    let mut longer = good.clone();
    longer.push(0);
    assert!(matches!(Layout::decode(&longer), Err(MediaError::Malformed(_))), "trailing byte");
}
