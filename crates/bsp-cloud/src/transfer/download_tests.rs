//! Bringing a video back from the target in memory.

use std::fs;
use std::path::Path;

use crate::CloudCopy;
use bsp_model::time::{Clock as _, TimeSpan};
use bsp_model::units::{Bitrate, ByteSize};

use super::test_support::{Bench, bytes};
use super::{Downloaded, TransferError, file_stamp};
use crate::target::fake::{Call, FakeTarget};
use crate::target::{Problem, TargetError};
use crate::verify::Mismatch;

const VIDEO: &str = "cs2/clip.mp4";
const BACK: &str = "back/cs2/clip.mp4";

fn download(
    bench: &Bench,
    target: &FakeTarget,
    copy: &CloudCopy,
) -> Result<Downloaded, TransferError> {
    bench.with(target, None, |transfer| transfer.download(copy, &bench.path(BACK)))
}

/// The files in the folder of `path`.
fn beside(path: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(path.parent().unwrap()) else {
        return Vec::new();
    };
    entries.map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect()
}

#[test]
fn a_download_is_the_file_that_was_uploaded_with_its_time() {
    for len in [0, 800, 3500] {
        let bench = Bench::new("roundtrip");
        let target = FakeTarget::new();
        let video = bench.file(VIDEO, len);
        let copy = bench.upload_to(&target, &video);
        let size = ByteSize::from_bytes(u64::try_from(len).unwrap());
        assert_eq!(download(&bench, &target, &copy).unwrap(), Downloaded { size, proven: true });
        let back = bench.path(BACK);
        assert!(fs::read(&back).unwrap() == bytes(len), "{len} bytes");
        let stamp = file_stamp(&back).unwrap();
        assert!(copy.matches_video(stamp.size, stamp.modified), "the library sees the same video");
        assert_eq!(beside(&back), ["clip.mp4"], "no temp file stays");
        assert_eq!(bench.progress.bytes(), (size.as_bytes(), size.as_bytes()));
    }
}

/// Regression: Bring back showed no progress. A job hears how far its download is: from nothing,
/// after every read, to the copy's size, and never backwards.
#[test]
fn a_download_tells_how_far_it_is_up_to_the_copys_size() {
    let bench = Bench::new("told");
    let target = FakeTarget::new();
    let copy = bench.upload_to(&target, &bench.file(VIDEO, 3500));
    let heard = std::cell::RefCell::new(Vec::new());
    let told = |done: u64, total: u64| heard.borrow_mut().push((done, total));
    let back = bench.path(BACK);
    bench.with(&target, None, |transfer| transfer.download_told(&copy, &back, &told)).unwrap();
    let heard = heard.into_inner();
    assert_eq!((heard.first(), heard.last()), (Some(&(0, 3500)), Some(&(3500, 3500))));
    assert!(heard.len() > 2, "between the start and the end too: {heard:?}");
    assert!(heard.is_sorted(), "{heard:?}");
}

#[test]
fn a_replaced_object_is_an_error_and_never_a_mix_of_two_files() {
    let bench = Bench::new("replaced");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, 3500);
    let copy = bench.upload_to(&target, &video);
    let back = bench.path(BACK);
    fs::create_dir_all(back.parent().unwrap()).unwrap();
    fs::write(&back, b"what was there").unwrap();

    target.put_object(&copy.object, &bytes(3500)[..3400]);
    let failed = download(&bench, &target, &copy);
    assert!(
        matches!(&failed, Err(TransferError::Target(error)) if error.is(Problem::Replaced)),
        "{failed:?}"
    );
    assert_eq!(fs::read(&back).unwrap(), b"what was there", "the file there is untouched");
    assert_eq!(beside(&back), ["clip.mp4"], "no temp file stays");
}

#[test]
fn bytes_that_do_not_match_the_copy_are_not_put_in_place() {
    let bench = Bench::new("mismatch");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, 3500);
    let copy = bench.upload_to(&target, &video);
    let back = bench.path(BACK);

    // The copy records a checksum the bytes do not have.
    let other_crc = CloudCopy { crc64nvme: Some(1), ..copy.clone() };
    let failed = download(&bench, &target, &other_crc);
    assert!(matches!(failed, Err(TransferError::WrongCopy(Mismatch::Checksum))), "{failed:?}");
    // The copy records more bytes than the object has.
    let longer = CloudCopy { size: ByteSize::from_bytes(4200), ..copy.clone() };
    let failed = download(&bench, &target, &longer);
    assert!(matches!(failed, Err(TransferError::WrongCopy(_))), "{failed:?}");
    // The copy records fewer: the parts' hashes give another ETag.
    let shorter = CloudCopy { size: ByteSize::from_bytes(2500), ..copy };
    let failed = download(&bench, &target, &shorter);
    assert!(matches!(failed, Err(TransferError::WrongCopy(Mismatch::Etag))), "{failed:?}");
    assert!(!back.exists() && beside(&back).is_empty(), "nothing was put in place");
}

#[test]
fn an_unverified_copy_comes_back_checked_by_size_only() {
    let bench = Bench::new("unverified");
    let target = FakeTarget::new();
    target.opaque_etags();
    let video = bench.file(VIDEO, 3500);
    let copy = bench.upload_to(&target, &video);
    assert!(!copy.verified);
    let downloaded = download(&bench, &target, &copy).unwrap();
    assert_eq!(downloaded, Downloaded { size: copy.size, proven: false });
    assert!(fs::read(bench.path(BACK)).unwrap() == bytes(3500), "the bytes as they were");
}

#[test]
fn a_failed_read_is_tried_again_and_a_missing_object_is_not() {
    let bench = Bench::new("retry");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, 3500);
    let copy = bench.upload_to(&target, &video);
    target.fail_next(Call::Read, 2, &TargetError::new(Problem::Unreachable, "test"));
    assert!(download(&bench, &target, &copy).unwrap().proven);
    assert_eq!(bench.wait.waits().len(), 2);

    let gone = CloudCopy { object: "fake-root/cs2/gone.mp4".to_owned(), ..copy };
    let failed = download(&bench, &target, &gone);
    assert!(
        matches!(&failed, Err(TransferError::Target(error)) if error.is(Problem::Missing)),
        "{failed:?}"
    );
    assert_eq!(bench.wait.waits().len(), 2, "no retry for an object that is not there");
}

#[test]
fn a_download_keeps_to_the_rate_and_ends_at_a_stop() {
    let bench = Bench::new("paced");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, 3500);
    let copy = bench.upload_to(&target, &video);
    let back = bench.path(BACK);
    let before = bench.clock.now();
    // 8 kbit/s is 1000 bytes a second: 3500 bytes take 3.5 s on the clock.
    let rate = Some(Bitrate::from_kbps(8));
    let paced = bench.with(&target, rate, |transfer| transfer.download(&copy, &back));
    assert!(paced.unwrap().proven);
    let took = bench.clock.now().since(before);
    assert!(took >= TimeSpan::from_millis(3400) && took <= TimeSpan::from_millis(3600), "{took}");

    fs::remove_file(&back).unwrap();
    bench.wait.stop();
    let stopped = bench.with(&target, rate, |transfer| transfer.download(&copy, &back));
    assert!(matches!(stopped, Err(TransferError::Stopped)), "{stopped:?}");
    assert!(beside(&back).is_empty(), "no temp file stays");
}
