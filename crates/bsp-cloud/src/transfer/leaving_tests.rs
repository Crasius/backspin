use std::collections::BTreeMap;

use bsp_model::time::TimeSpan;

use super::*;
use crate::Objects;
use crate::target::fake::FakeTarget;
use crate::transfer::test_support::Bench;

fn copy_of(video: Recorded) -> CloudCopy {
    CloudCopy {
        target: Bench::target_id(),
        object: video.object,
        beside: BTreeMap::new(),
        sent: BTreeMap::new(),
        objects: Objects::default(),
        size: video.stat.size,
        file_modified: bsp_model::time::WallTime::from_unix_millis(1),
        etag: video.stat.etag,
        crc64nvme: None,
        uploaded: bsp_model::time::WallTime::from_unix_millis(1),
        verified: true,
        left: Vec::new(),
    }
}

/// The word of another PC holds for a day, one's own stops nobody, and one that is taken back is gone.
/// A second word takes the place of the first.
#[test]
fn a_word_is_heard_by_other_pcs_alone_and_for_a_day() {
    let (bench, target) = (Bench::new("leaving"), FakeTarget::new());
    let copy = copy_of(target.put_object("cs2/a.mp4", b"a video"));
    bench.with(&target, |own| {
        assert!(!own.is_going(&copy, "one").unwrap(), "nobody said anything");
        own.says_it_goes(&copy, "one").unwrap().unwrap();
        let word = own.says_it_goes(&copy, "one").unwrap().unwrap();
        assert!(!own.is_going(&copy, "one").unwrap());
        assert!(own.is_going(&copy, "two").unwrap());
        bench.clock.advance(TimeSpan::from_secs(86_400));
        assert!(!own.is_going(&copy, "two").unwrap(), "of a program that ended");
        own.takes_back(&word).unwrap();
        own.takes_back(&word).unwrap();
    });
    assert_eq!(target.objects().len(), 1, "the video alone: {:?}", target.objects());
}
