//! The upload against the target in memory: the journal, the resume, every error class, what
//! a finished upload is worth, and parts that go up side by side.

use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Barrier, Condvar, Mutex};

use bsp_model::time::TimeSpan;

use super::super::test_support::{Bench, bytes};
use super::super::{ClipUpload, Lanes, TRIES, TransferError, Uploaded, retry::FIRST_WAIT};
use crate::journal::{Journal, MAX_AGE, MAX_STALLED};
use crate::target::fake::{Call, FakeTarget};
use crate::target::{
    ByteRange, ObjectPlan, Piece, PieceDone, Probe, Problem, Proof, Recorded, RemoteRef,
    RemoteStat, Resume, Session, Target, TargetError, TargetTraits, Unfinished,
};
use crate::verify::{Crc64Nvme, Doubt, Md5, Mismatch, Verdict, expected_etag};

const VIDEO: &str = "cs2/clip.mp4";
/// The video's object on the fake, whose first name this is.
const OBJECT: &str = "fake-root/cs2/clip (x0000000000000001).mp4";
/// The name of the upload after it.
const NEXT: &str = "fake-root/cs2/clip (x0000000000000002).mp4";
/// The video's object where names are as in a folder, and the next one there.
const NAMED: &str = "fake-root/cs2/clip.mp4";
const SECOND: &str = "fake-root/cs2/clip (2).mp4";
/// Three whole parts and half a part.
const LEN: usize = 3500;

/// The fake with a hook before every send and a hand on what `stat` reports.
struct Bent<'a> {
    inner: &'a FakeTarget,
    sends: AtomicU32,
    /// Called with the number of the send, from 1; an error fails the send.
    on_send: Box<dyn Fn(u32) -> Result<(), TargetError> + Send + Sync + 'a>,
    /// Called with the number of the part a send carries; an error fails the send.
    on_part: Box<dyn Fn(u32) -> Result<(), TargetError> + Send + Sync + 'a>,
    on_stat: fn(RemoteStat) -> RemoteStat,
    /// Every part of this upload fails, as a target that refuses one upload does.
    refused_upload: Option<String>,
}

impl<'a> Bent<'a> {
    fn on_send(
        inner: &'a FakeTarget,
        hook: impl Fn(u32) -> Result<(), TargetError> + Send + Sync + 'a,
    ) -> Self {
        Self {
            inner,
            sends: AtomicU32::new(0),
            on_send: Box::new(hook),
            on_part: Box::new(|_| Ok(())),
            on_stat: |stat| stat,
            refused_upload: None,
        }
    }

    fn on_part(
        inner: &'a FakeTarget,
        hook: impl Fn(u32) -> Result<(), TargetError> + Send + Sync + 'a,
    ) -> Self {
        Self { on_part: Box::new(hook), ..Self::on_send(inner, |_| Ok(())) }
    }
}

impl Target for Bent<'_> {
    fn traits(&self) -> TargetTraits {
        self.inner.traits()
    }
    fn check(&self) -> Result<Probe, TargetError> {
        self.inner.check()
    }
    fn proof(&self) -> Proof {
        self.inner.proof()
    }
    fn begin(&self, object: &ObjectPlan, resume: Option<&Resume>) -> Result<Session, TargetError> {
        self.inner.begin(object, resume)
    }
    fn send(&self, session: &Session, piece: Piece<'_>) -> Result<PieceDone, TargetError> {
        (self.on_send)(self.sends.fetch_add(1, Ordering::SeqCst) + 1)?;
        (self.on_part)(piece.number)?;
        if session.upload_id.is_some() && session.upload_id == self.refused_upload {
            return Err(error(Problem::Unreachable));
        }
        self.inner.send(session, piece)
    }
    fn finish(
        &self,
        session: &Session,
        pieces: &[PieceDone],
        crc64nvme: Option<u64>,
    ) -> Result<RemoteRef, TargetError> {
        self.inner.finish(session, pieces, crc64nvme)
    }
    fn abort(&self, session: &Session) -> Result<(), TargetError> {
        self.inner.abort(session)
    }
    fn unfinished(&self, object: Option<&str>) -> Result<Vec<Unfinished>, TargetError> {
        self.inner.unfinished(object)
    }
    fn stat(&self, remote: &RemoteRef) -> Result<RemoteStat, TargetError> {
        self.inner.stat(remote).map(self.on_stat)
    }
    fn read(
        &self,
        remote: &RemoteRef,
        range: ByteRange,
        into: &mut [u8],
    ) -> Result<usize, TargetError> {
        self.inner.read(remote, range, into)
    }
    fn delete(&self, own: &Recorded) -> Result<(), TargetError> {
        self.inner.delete(own)
    }
    fn free_name(&self, name: &str) -> Result<String, TargetError> {
        self.inner.free_name(name)
    }
    fn is_once(&self, object: &str) -> bool {
        self.inner.is_once(object)
    }
    fn may_go_on(&self, object: &str) -> bool {
        self.inner.may_go_on(object)
    }
    fn hang_up(&self) {
        self.inner.hang_up();
    }
}

fn error(problem: Problem) -> TargetError {
    TargetError::new(problem, format!("test: {problem:?}"))
}

/// Uploads `video` until its third part is due, then stops as a pause or a kill does: the
/// journal holds two parts, the target an unfinished upload.
fn interrupt(bench: &Bench, target: &FakeTarget, video: &Path, checksum: bool) {
    let stopping = Bent::on_send(target, |send| {
        if send < 3 {
            return Ok(());
        }
        bench.wait.stop();
        Err(error(Problem::Stopped))
    });
    let stopped = bench.upload(&stopping, video, checksum);
    assert!(matches!(stopped, Err(TransferError::Stopped)), "{stopped:?}");
    bench.wait.reset();
    let journal = Journal::load(&bench.journal()).expect("the journal stays for the resume");
    assert_eq!(journal.parts.len(), 2);
    assert_eq!(unfinished(target), 1);
    assert_eq!(target.sent_parts(), [1, 2]);
}

fn unfinished(target: &FakeTarget) -> usize {
    target.unfinished(None).unwrap().len()
}

#[test]
fn a_file_within_one_part_goes_up_as_one_piece() {
    for len in [0, 1, 1000] {
        let bench = Bench::new("single");
        let target = FakeTarget::new();
        let video = bench.file(VIDEO, len);
        let uploaded = bench.upload(&target, &video, true).unwrap();
        assert_eq!(uploaded.verdict, Verdict::Verified, "{len} bytes");
        assert_eq!((uploaded.parts_sent, uploaded.parts_kept), (1, 0));
        assert_eq!(uploaded.remote.etag, Some(format!("\"{}\"", Md5::of(&bytes(len)))));
        assert_eq!(uploaded.crc64nvme, Some(Crc64Nvme::of(&bytes(len))));
        assert_eq!(target.object(OBJECT), Some(bytes(len)));
        let journal = Journal::load(&bench.journal()).expect("stays until the copy is recorded");
        assert_eq!((journal.object.as_str(), journal.parts.len()), (OBJECT, 1));
    }
}

#[test]
fn a_larger_file_goes_up_in_parts_and_its_journal_follows_by_the_second() {
    let bench = Bench::new("parts");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, LEN);
    // A part takes 0.6 s: the journal on the disk has the first two once the second is there.
    let watching = Bent::on_send(&target, |send| {
        bench.clock.advance(TimeSpan::from_millis(600));
        let journal = Journal::load(&bench.journal()).expect("written when the upload began");
        let named = if send < 3 { 0 } else { 2 };
        assert_eq!(journal.parts.len(), named, "before send {send}");
        assert_eq!(journal.bytes_done(), if send < 3 { 0 } else { 2000 });
        Ok(())
    });
    let uploaded = bench.upload(&watching, &video, false).unwrap();
    assert_eq!(uploaded.verdict, Verdict::Verified);
    assert_eq!((uploaded.parts_sent, uploaded.parts_kept), (4, 0));
    assert_eq!(target.sent_parts(), [1, 2, 3, 4]);
    assert_eq!(target.object(OBJECT), Some(bytes(LEN)));
    let all = bytes(LEN);
    let md5s: Vec<Md5> = all.chunks(1000).map(Md5::of).collect();
    assert_eq!(uploaded.remote.etag, Some(format!("\"{}\"", expected_etag(&md5s, false))));
    assert_eq!(uploaded.crc64nvme, None, "no checksum was asked for");
    assert_eq!(bench.progress.bytes(), (3500, 3500));
    let journal = Journal::load(&bench.journal()).expect("stays until the copy is recorded");
    assert_eq!(journal.parts.len(), 4);
}

#[test]
fn a_stopped_upload_resumes_and_sends_only_the_missing_parts() {
    for checksum in [false, true] {
        let bench = Bench::new("resume");
        let target = FakeTarget::new();
        let video = bench.file(VIDEO, LEN);
        interrupt(&bench, &target, &video, checksum);
        let uploaded = bench.upload(&target, &video, checksum).unwrap();
        assert_eq!((uploaded.parts_sent, uploaded.parts_kept), (2, 2));
        assert_eq!(target.sent_parts(), [1, 2, 3, 4], "parts 1 and 2 went up once");
        assert_eq!(uploaded.verdict, Verdict::Verified);
        assert_eq!(target.object(OBJECT), Some(bytes(LEN)));
        // The checksum of the whole object is joined from the kept parts' and the new ones'.
        assert_eq!(uploaded.crc64nvme, checksum.then(|| Crc64Nvme::of(&bytes(LEN))));
        assert_eq!(bench.progress.bytes(), (3500, 3500), "the kept parts count as done");
    }
}

#[test]
fn a_journal_that_no_longer_fits_starts_the_upload_over_and_aborts_the_old_one() {
    type Bend = fn(&Bench, &FakeTarget, &Path);
    let cases: [(&str, Bend); 6] = [
        ("the target holds another part 2", |_, target, _| target.replace_held_part(2, b"else")),
        ("the target forgot the upload", |_, target, _| target.forget_uploads()),
        ("the journal expired", |bench, _, _| {
            bench.clock.advance(MAX_AGE + TimeSpan::from_secs(1));
        }),
        ("the file's time changed", |_, _, video| {
            let file = fs::File::options().write(true).open(video).unwrap();
            let later =
                file.metadata().unwrap().modified().unwrap() + std::time::Duration::from_secs(5);
            file.set_modified(later).unwrap();
        }),
        ("the journal lacks a part's checksum", |bench, _, _| {
            let mut journal = Journal::load(&bench.journal()).unwrap();
            journal.parts[1].crc64nvme = None;
            journal.save(&bench.journal()).unwrap();
        }),
        ("the journal is damaged", |bench, _, _| fs::write(bench.journal(), "{").unwrap()),
    ];
    for (name, bend) in cases {
        let bench = Bench::new("start-over");
        let target = FakeTarget::new();
        let video = bench.file(VIDEO, LEN);
        interrupt(&bench, &target, &video, true);
        bend(&bench, &target, &video);
        let uploaded = bench.upload(&target, &video, true).unwrap();
        assert_eq!((uploaded.parts_sent, uploaded.parts_kept), (4, 0), "{name}");
        assert_eq!(target.sent_parts(), [1, 2, 1, 2, 3, 4], "{name}");
        assert_eq!(uploaded.verdict, Verdict::Verified, "{name}");
        assert_eq!(uploaded.remote.object, NEXT, "{name}");
        assert_eq!(target.object(NEXT), Some(bytes(LEN)), "{name}");
        // A damaged journal cannot name its upload, which stays for the sweep.
        let left = usize::from(name == "the journal is damaged");
        assert_eq!(unfinished(&target), left, "{name}: the old upload is aborted");
    }
}

/// What is summed up and what goes are the same bytes: no program changes the clip meanwhile. It may
/// still be renamed.
#[test]
fn nobody_writes_to_a_file_while_it_goes_up() {
    let bench = Bench::new("held");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, LEN);
    let elsewhere = bench.path("cs2/other.mp4");
    let writing = Bent::on_send(&target, |send| {
        if send == 2 {
            let refused = fs::File::options().append(true).open(&video).unwrap_err();
            assert_eq!(refused.raw_os_error(), Some(32), "a sharing violation: {refused}");
            fs::rename(&video, &elsewhere).unwrap();
            fs::write(&video, b"another clip under the same name").unwrap();
        }
        Ok(())
    });
    let uploaded = bench.upload(&writing, &video, false).unwrap();
    assert_eq!(uploaded.verdict, Verdict::Verified);
    assert_eq!(target.object(OBJECT), Some(bytes(LEN)), "the clip it began with");
}

/// Puts another file of the same length and time in the place of `video`; its bytes.
fn other_of_the_same_stamp(video: &Path) -> Vec<u8> {
    let time = fs::metadata(video).unwrap().modified().unwrap();
    let mut other = fs::read(video).unwrap();
    other[1500] ^= 1;
    fs::write(video, &other).unwrap();
    fs::File::options().write(true).open(video).unwrap().set_modified(time).unwrap();
    other
}

/// Regression: a resume took the parts that were up for those of the file as it is, by its length
/// and its time alone.
#[test]
fn a_file_with_the_length_and_time_of_the_one_before_starts_over() {
    for proof in [Proof::Ahead, Proof::Checksum] {
        let bench = Bench::new("same-stamp");
        let target = FakeTarget::new();
        target.proves_by(proof);
        let video = bench.file(VIDEO, LEN);
        interrupt(&bench, &target, &video, true);
        let other = other_of_the_same_stamp(&video);

        let failed = bench.upload(&target, &video, true);
        assert!(matches!(failed, Err(TransferError::FileChanged)), "{proof:?}: {failed:?}");
        assert_eq!((unfinished(&target), bench.journal().exists()), (0, false), "{proof:?}");
        assert_eq!(target.objects(), [""; 0], "{proof:?}");
        let uploaded = bench.upload(&target, &video, true).unwrap();
        assert_eq!((uploaded.parts_sent, uploaded.verdict), (4, Verdict::Verified), "{proof:?}");
        assert_eq!(target.object(NEXT), Some(other), "{proof:?}");
    }
}

/// A target that sums up what it holds gets the bytes alone, and its sum is the proof, also where
/// its `ETag` says nothing.
#[test]
fn a_target_with_a_checksum_of_its_own_gets_no_sums_and_proves_the_copy_by_it() {
    let bench = Bench::new("own-checksum").lanes(3);
    let target = FakeTarget::new();
    target.proves_by(Proof::Checksum);
    target.opaque_etags();
    let video = bench.file(VIDEO, LEN);
    let uploaded = bench.upload(&target, &video, true).unwrap();
    assert_eq!(uploaded.verdict, Verdict::Verified);
    assert_eq!(uploaded.crc64nvme, Some(Crc64Nvme::of(&bytes(LEN))));
    let journal = Journal::load(&bench.journal()).unwrap();
    assert!(journal.parts.iter().all(|part| part.md5.is_none() && part.crc64nvme.is_some()));

    // One that no longer says a sum proves nothing.
    fs::remove_file(bench.journal()).unwrap();
    target.no_checksums();
    let doubtful = bench.upload(&target, &video, true).unwrap();
    assert_eq!(doubtful.verdict, Verdict::Unverified(Doubt::ChecksumMissing));
}

/// A part that arrives with a bit turned goes again when the target says what it got, and before
/// there is an object. Where it says nothing the object tells, and there is no copy.
#[test]
fn a_part_that_arrives_damaged_never_becomes_a_copy() {
    for (proof, is_told) in [(Proof::Ahead, true), (Proof::Checksum, true)] {
        let bench = Bench::new("damaged");
        let target = FakeTarget::new();
        target.proves_by(proof);
        target.damage_next(is_told);
        let video = bench.file(VIDEO, LEN);
        let uploaded = bench.upload(&target, &video, true).unwrap();
        assert_eq!(uploaded.verdict, Verdict::Verified, "{proof:?}");
        assert_eq!(bench.wait.waits().len(), 1, "{proof:?}: the part went once more");
        assert_eq!(bench.progress.bytes(), (3500, 3500), "{proof:?}");
        assert_eq!(target.object(OBJECT), Some(bytes(LEN)), "{proof:?}");
    }
    let bench = Bench::new("damaged-silently");
    let target = FakeTarget::new();
    target.proves_by(Proof::Checksum);
    target.damage_next(false);
    let video = bench.file(VIDEO, LEN);
    let failed = bench.upload(&target, &video, true);
    assert!(matches!(failed, Err(TransferError::WrongCopy(Mismatch::Checksum))), "{failed:?}");
    assert!(!bench.journal().exists(), "the next try starts fresh");
}

/// The parts of an upload carry the sums of one proof, so another test's finding ends it.
#[test]
fn an_upload_does_not_go_on_with_another_proof() {
    let bench = Bench::new("other-proof");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, LEN);
    interrupt(&bench, &target, &video, true);
    target.proves_by(Proof::Checksum);
    let uploaded = bench.upload(&target, &video, true).unwrap();
    assert_eq!((uploaded.parts_sent, uploaded.parts_kept), (4, 0));
    assert_eq!((uploaded.verdict, unfinished(&target)), (Verdict::Verified, 0));
}

#[test]
fn a_failure_that_may_pass_is_waited_out_with_the_back_off() {
    let bench = Bench::new("later");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, LEN);
    for problem in [Problem::Busy, Problem::Unreachable, Problem::Damaged] {
        target.fail_next(Call::Send, 1, &error(problem));
    }
    let uploaded = bench.upload(&target, &video, false).unwrap();
    assert_eq!(uploaded.verdict, Verdict::Verified);
    assert_eq!(target.sent_parts(), [1, 2, 3, 4], "each part arrived once");
    let waits = bench.wait.waits();
    let fulls = [1, 2, 4].map(|times| FIRST_WAIT.mul(times));
    assert_eq!(waits.len(), 3);
    for (wait, full) in waits.iter().zip(fulls) {
        let least = TimeSpan::from_hns(full.as_hns() / 4 * 3);
        assert!(*wait > least && *wait <= full, "{wait} of {full}");
    }
    assert_eq!(bench.progress.bytes(), (3500, 3500), "a failed part is not counted twice");
    assert_eq!(bench.progress.problem(), None, "the problem is gone once a call passes");

    // What the target asks for is the least wait.
    let mut slow_down = error(Problem::Busy);
    slow_down.retry_after = Some(TimeSpan::from_secs(120));
    target.fail_next(Call::Stat, 1, &slow_down);
    bench.upload(&target, &video, false).unwrap();
    assert_eq!(bench.wait.waits().last(), Some(&TimeSpan::from_secs(120)));
}

#[test]
fn a_stop_ends_the_wait_of_a_back_off() {
    let bench = Bench::new("stop-in-back-off");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, LEN);
    let failing = Bent::on_send(&target, |send| {
        if send == 2 {
            bench.wait.stop();
            return Err(error(Problem::Busy));
        }
        Ok(())
    });
    let stopped = bench.upload(&failing, &video, false);
    assert!(matches!(stopped, Err(TransferError::Stopped)), "{stopped:?}");
    assert!(bench.wait.waits().is_empty(), "no wait was begun");
    assert_eq!(Journal::load(&bench.journal()).unwrap().parts.len(), 1);
}

#[test]
fn refused_keys_end_the_upload_at_once_and_leave_it_for_the_resume() {
    for problem in
        [Problem::KeysRefused, Problem::NoBucket, Problem::BadSetup, Problem::Unsupported]
    {
        let bench = Bench::new("refused");
        let target = FakeTarget::new();
        let video = bench.file(VIDEO, LEN);
        let refusing =
            Bent::on_send(&target, |send| if send == 3 { Err(error(problem)) } else { Ok(()) });
        let failed = bench.upload(&refusing, &video, false);
        assert!(
            matches!(&failed, Err(TransferError::Target(error)) if error.is(problem)),
            "{failed:?}"
        );
        assert!(bench.wait.waits().is_empty(), "{problem:?}: no retry");
        assert_eq!(unfinished(&target), 1, "{problem:?}: the upload stays");
        // The user mended the keys: the upload goes on.
        let uploaded = bench.upload(&target, &video, false).unwrap();
        assert_eq!((uploaded.parts_sent, uploaded.parts_kept), (2, 2), "{problem:?}");
    }
}

#[test]
fn a_clip_the_target_will_not_take_is_given_up_and_its_upload_aborted() {
    let bench = Bench::new("rejected");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, LEN);
    let refusing =
        Bent::on_send(
            &target,
            |send| {
                if send == 3 { Err(error(Problem::Rejected)) } else { Ok(()) }
            },
        );
    let failed = bench.upload(&refusing, &video, false);
    assert!(
        matches!(&failed, Err(TransferError::Target(error)) if error.is(Problem::Rejected)),
        "{failed:?}"
    );
    assert!(bench.wait.waits().is_empty(), "no retry");
    assert_eq!(unfinished(&target), 0, "nothing stays on the target");
    assert!(!bench.journal().exists());
    assert_eq!(target.objects(), [""; 0], "no object was made");
}

#[test]
fn a_target_with_another_kind_of_etag_gives_an_unverified_copy() {
    let bench = Bench::new("unverified");
    let target = FakeTarget::new();
    target.opaque_etags();
    let video = bench.file(VIDEO, LEN);
    let uploaded = bench.upload(&target, &video, false).unwrap();
    assert_eq!(uploaded.verdict, Verdict::Unverified(Doubt::OtherKindOfEtag));
    let bench = Bench::new("unverified-clip");
    let target = FakeTarget::new();
    target.opaque_etags();
    let video = bench.file(VIDEO, LEN);
    let copy = bench.upload_to(&target, &video);
    assert!(!copy.verified, "recorded, and never a reason to remove the file");
    assert_eq!(target.objects(), [OBJECT], "no sidecar tells other PCs of it");
    assert_eq!(copy.etag, "\"opaque-4\"", "the ETag the target reports, for the reads");
}

#[test]
fn an_object_that_is_not_what_was_sent_fails_the_upload() {
    let bench = Bench::new("wrong-copy");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, LEN);
    let mut lying = Bent::on_send(&target, |_| Ok(()));
    lying.on_stat =
        |stat| RemoteStat { size: bsp_model::units::ByteSize::from_bytes(3499), ..stat };
    let failed = bench.upload(&lying, &video, false);
    assert!(matches!(failed, Err(TransferError::WrongCopy(Mismatch::Size))), "{failed:?}");
    assert!(!bench.journal().exists(), "the next try starts fresh");

    lying.on_stat = |stat| RemoteStat { etag: format!("\"{}-4\"", Md5::of(b"other")), ..stat };
    let failed = bench.upload(&lying, &video, false);
    assert!(matches!(failed, Err(TransferError::WrongCopy(Mismatch::Etag))), "{failed:?}");
}

#[test]
fn a_journal_that_outlived_its_finished_upload_is_held_against_the_object() {
    let bench = Bench::new("finished-before");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, LEN);
    let first = bench.upload(&target, &video, true).unwrap();
    // A crash before the copy was recorded: the journal is still there.
    let again: Uploaded = bench.upload(&target, &video, true).unwrap();
    assert_eq!((again.parts_sent, again.parts_kept), (0, 4));
    assert_eq!(target.sent_parts().len(), 4, "nothing was sent again");
    assert_eq!(
        (again.remote, again.verdict, again.crc64nvme),
        (first.remote, first.verdict, first.crc64nvme)
    );

    // The object was replaced meanwhile: the journal proves nothing, the upload starts over, and
    // what is there stays.
    target.put_object(OBJECT, b"something else");
    let anew = bench.upload(&target, &video, true).unwrap();
    assert_eq!((anew.parts_sent, anew.parts_kept), (4, 0));
    assert_eq!(target.object(OBJECT), Some(b"something else".to_vec()));
    assert_eq!((anew.remote.object.as_str(), target.object(NEXT)), (NEXT, Some(bytes(LEN))));
}

/// Regression: two PCs with the same video. This one stopped before its last answer came, and the other one
/// put the very bytes there. This one went on, found them, took them for its copy and let its file go. Then
/// the clip of the other PC was cut and its old video went from the storage, and nobody had it any more.
/// Whose an object is its name says, or in a folder the share, and never its bytes.
#[test]
fn two_pcs_with_the_same_video_never_share_an_object() {
    for (len, is_folder) in [(800, false), (LEN, false), (800, true), (LEN, true)] {
        for keeps_versions in [false, true] {
            let name = format!("{len} bytes, a folder: {is_folder}, versions: {keeps_versions}");
            let (here, there) = (Bench::new("one-pc"), Bench::new("the-other-pc"));
            let target = FakeTarget::new();
            if keeps_versions {
                target.keep_versions();
            }
            if is_folder {
                target.names_as_a_folder();
            }
            let video = here.file(VIDEO, len);
            let call = if is_folder || len == LEN { Call::Finish } else { Call::Send };
            target.fail_next(call, usize::try_from(TRIES).unwrap(), &error(Problem::Unreachable));
            assert!(here.upload(&target, &video, false).is_err(), "{name}");
            assert!(here.journal().exists(), "{name}");
            target.forget_uploads();
            let theirs = there.upload(&target, &there.file(VIDEO, len), true).unwrap();

            let copy = here.upload_to(&target, &video);
            assert!(copy.verified && copy.object != theirs.remote.object, "{name}");
            let stat = target.stat(&theirs.remote).unwrap();
            target.delete(&Recorded { object: theirs.remote.object, stat }).unwrap();
            assert_eq!(target.object(&copy.object), Some(bytes(len)), "{name}: they cut theirs");
        }
    }
}

/// Regression: a video that changed before its copy was recorded made its own journal delete the object that
/// was up, by its version where there is one. Another PC may have it for its copy. No journal deletes an object
/// that is whole, and the new cut goes beside it.
#[test]
fn no_journal_deletes_an_object_that_is_whole() {
    let cases = [(800, false, false), (800, true, true), (LEN, true, false), (LEN, false, true)];
    for (len, keeps_versions, is_told) in cases {
        let bench = Bench::new("the-maker");
        let target = FakeTarget::new();
        if keeps_versions {
            target.keep_versions();
        }
        let video = bench.file(VIDEO, len);
        bench.upload(&target, &video, true).unwrap();
        let time = fs::metadata(&video).unwrap().modified().unwrap();
        fs::write(&video, vec![9; len]).unwrap();
        let time = time + std::time::Duration::from_secs(if is_told { 5 } else { 0 });
        fs::File::options().write(true).open(&video).unwrap().set_modified(time).unwrap();
        if !is_told {
            let failed = bench.upload(&target, &video, true);
            assert!(matches!(failed, Err(TransferError::FileChanged)), "{failed:?}");
        }
        let next = bench.upload(&target, &video, true).unwrap();
        assert_eq!((next.remote.object.as_str(), target.deleted()), (NEXT, 0), "{len} bytes");
        assert_eq!(target.object(OBJECT), Some(bytes(len)), "{len} bytes");
        assert_eq!((target.versions_of(OBJECT), unfinished(&target)), (1, 0));
    }
}

/// In a folder the name of the sidecar is taken after the rest of the clip went: all of it goes under another
/// name.
/// What went stays there, for the same reason, and so does what the journal knows nothing of.
#[test]
fn a_clip_that_goes_under_another_name_leaves_what_went() {
    let bench = Bench::new("left-beside");
    let target = FakeTarget::new();
    target.names_as_a_folder();
    let video = bench.file(VIDEO, 800);
    bench.file("cs2/clip.jpg", 300);
    bench.file("cs2/clip.bspinput", 500);
    let sidecar = bench.path("cs2/clip.json");
    fs::write(&sidecar, Bench::sidecar()).unwrap();
    let (id, journal) = (Bench::target_id(), bench.journal());
    let clip = ClipUpload {
        clip: Bench::clip(),
        target: &id,
        video: &video,
        recording: false,
        journal: &journal,
        checksum: false,
    };
    let beside = |extension: &str| NAMED.replace("mp4", extension);
    let taking = Bent::on_send(&target, |send| {
        if send == 4 {
            target.put_object(&beside("json"), b"theirs");
        }
        Ok(())
    });
    let copy = bench.with(&taking, |transfer| transfer.upload_clip(&clip)).unwrap();
    assert_eq!((copy.object.as_str(), copy.verified), (SECOND, true));
    assert_eq!(target.object(&beside("json")), Some(b"theirs".to_vec()));
    let left = [NAMED.to_owned(), beside("jpg"), beside("bspinput")].map(|own| target.object(&own));
    assert_eq!(left, [800, 300, 500].map(|len| Some(bytes(len))));
    assert_eq!((target.objects().len(), target.deleted()), (2 * 4, 0));
}

/// Regression: the input track went beside the picture at the same time, also into a folder, where another PC
/// may take the picture's name meanwhile. The clip went under another name, and its input track stayed behind
/// under the first one, where nobody removes it with the clip.
#[test]
fn an_input_track_does_not_stay_where_the_picture_was_refused() {
    let bench = Bench::new("left-input").lanes(2);
    let target = FakeTarget::new();
    target.names_as_a_folder();
    let video = bench.file(VIDEO, 800);
    bench.file("cs2/clip.jpg", 300);
    bench.file("cs2/clip.bspinput", 500);
    let taking = Bent::on_send(&target, |send| {
        if send == 2 {
            target.put_object(&NAMED.replace("mp4", "jpg"), b"theirs");
        }
        Ok(())
    });
    let copy = bench.upload_to(&taking, &video);
    assert_eq!((copy.object.as_str(), copy.verified), (SECOND, true));
    let has_track = |name: &str| target.object(&name.replace("mp4", "bspinput")).is_some();
    assert_eq!((has_track(NAMED), has_track(SECOND)), (false, true));
}

/// Regression: a service has one upload of a job open at a time, and the picture and the input track each ended
/// the other one's. They go one after the other there, on the thread of the clip.
#[test]
fn a_service_gets_what_lies_beside_the_video_one_after_the_other() {
    let threads = Arc::new(Mutex::new(Vec::new()));
    let begins = Arc::clone(&threads);
    let mut bench = Bench::new("beside-in-turn");
    bench.lanes = Arc::new(Lanes::new(2).entering(move || {
        begins.lock().unwrap().push(std::thread::current().name().map(str::to_owned));
    }));
    let target = FakeTarget::new();
    target.go_by_id();
    let video = bench.file(VIDEO, 800);
    bench.file("cs2/clip.jpg", 300);
    bench.file("cs2/clip.bspinput", 500);
    let copy = bench.upload_to(&target, &video);
    assert!(["jpg", "bspinput", "json"].iter().all(|own| copy.stored(own).is_some()));
    let beside = Some("bsp-upload-beside".to_owned());
    assert!(!threads.lock().unwrap().contains(&beside));
}

/// Another PC's clip in the folder, under the name this one is to have: a video and its sidecar. What lies
/// there.
fn others(target: &FakeTarget) -> [Option<Vec<u8>>; 2] {
    target.put_object(NAMED, b"their clip");
    target.put_object(&NAMED.replace("mp4", "json"), b"their sidecar");
    lying(target)
}

fn lying(target: &FakeTarget) -> [Option<Vec<u8>>; 2] {
    [target.object(NAMED), target.object(&NAMED.replace("mp4", "json"))]
}

/// Regression: a clip of another PC with the same game folder and file name was overwritten before
/// anything of the new one was proven, and its own PC had let its file go already. It stays with its
/// sidecar, whatever comes of the upload: a copy, a damaged one that nobody told of, or a program that
/// dies right after the object is made.
#[test]
fn a_clip_that_has_the_name_already_keeps_its_bytes_and_its_sidecar() {
    for len in [800, LEN] {
        let bench = Bench::new("theirs");
        let target = FakeTarget::new();
        target.names_as_a_folder();
        // As a share numbers its files.
        target.keep_versions();
        target.proves_by(Proof::Checksum);
        let theirs = others(&target);
        let video = bench.file(VIDEO, len);
        if len == LEN {
            target.damage_next(false);
            let failed = bench.upload(&target, &video, false);
            assert!(matches!(failed, Err(TransferError::WrongCopy(_))), "{failed:?}");
            assert_eq!((lying(&target), target.objects().len()), (theirs.clone(), 3));
            let broken = target.stat(&RemoteRef::named(SECOND.to_owned())).unwrap();
            target.delete(&Recorded { object: SECOND.to_owned(), stat: broken }).unwrap();
        }
        // It dies before it asks what the target holds, and the next run finds its own object.
        target.fail_next(Call::Stat, usize::try_from(TRIES).unwrap(), &error(Problem::Busy));
        assert!(bench.upload(&target, &video, false).is_err());
        let sent = target.sent_parts().len();
        let copy = bench.upload_to(&target, &video);
        assert!(copy.verified);
        assert_eq!((copy.object.as_str(), target.object(SECOND)), (SECOND, Some(bytes(len))));
        assert_eq!(target.sent_parts().len(), sent + 1, "only the sidecar went");
        assert_eq!((lying(&target), target.objects().len()), (theirs, 4), "{len} bytes");
    }
}

/// The same when the other clip comes after the look for a free name, right before the file gets it. Whoever was first has the name, and nothing of the try stays.
#[test]
fn a_name_that_is_taken_while_the_clip_goes_up_stays_with_who_has_it() {
    for len in [800, LEN] {
        let bench = Bench::new("taken");
        let target = FakeTarget::new();
        target.names_as_a_folder();
        let video = bench.file(VIDEO, len);
        target.meanwhile(Call::Finish, |target| {
            others(target);
        });
        let copy = bench.upload_to(&target, &video);
        assert_eq!((copy.object.as_str(), target.object(SECOND)), (SECOND, Some(bytes(len))));
        assert_eq!(lying(&target), others(&target));
        assert_eq!((target.objects().len(), unfinished(&target)), (4, 0), "{len} bytes");
    }
    // The end of the parts did not arrive, and with the next try the name is taken: that is no
    // answer that was lost.
    let bench = Bench::new("taken-again");
    let target = FakeTarget::new();
    target.names_as_a_folder();
    let video = bench.file(VIDEO, LEN);
    target.fail_next(Call::Finish, 1, &error(Problem::Unreachable));
    target.meanwhile(Call::Finish, |target| {
        others(target);
    });
    let copy = bench.upload_to(&target, &video);
    assert_eq!((copy.object.as_str(), target.object(SECOND)), (SECOND, Some(bytes(LEN))));
    assert_eq!((lying(&target), unfinished(&target)), (others(&target), 0));
}

/// The name of a file beside the video is taken in between: the clip goes under another name as a
/// whole, with its video.
#[test]
fn a_clip_goes_as_a_whole_when_the_name_of_its_sidecar_is_taken() {
    let bench = Bench::new("taken-beside");
    let target = FakeTarget::new();
    target.names_as_a_folder();
    let video = bench.file(VIDEO, 800);
    let sidecar = NAMED.replace("mp4", "json");
    let taking = Bent::on_send(&target, |send| {
        if send == 2 {
            target.put_object(&sidecar, b"theirs");
        }
        Ok(())
    });
    let copy = bench.upload_to(&taking, &video);
    assert_eq!((copy.object.as_str(), copy.verified), (SECOND, true));
    let next = SECOND.replace("mp4", "json");
    assert_eq!(target.objects(), [next, SECOND.to_owned(), sidecar.clone(), NAMED.to_owned()]);
    assert_eq!(target.object(&sidecar), Some(b"theirs".to_vec()));
}

/// The answer that made the object was lost, in this run or before the program died. In a bucket its name was
/// given once, so it is the upload's and nothing goes again. In a folder nobody can tell it from one of
/// another PC with the same clip: it stays, and the clip goes up once more under the next name.
#[test]
fn an_object_whose_answer_was_lost_is_known_by_its_name_alone() {
    for (len, is_folder) in [(800, false), (LEN, false), (800, true), (LEN, true)] {
        for is_this_run in [true, false] {
            let bench = Bench::new("lost-answer");
            let target = FakeTarget::new();
            if is_folder {
                target.names_as_a_folder();
            }
            let call = if is_folder || len == LEN { Call::Finish } else { Call::Send };
            let video = bench.file(VIDEO, len);
            target.lose_answer(call);
            if !is_this_run {
                // The object is made, and the line stays away until the tries are over.
                let away = |target: &FakeTarget, call: Call| {
                    let tries = usize::try_from(TRIES).unwrap();
                    target.fail_next(call, tries, &error(Problem::Unreachable));
                };
                if call == Call::Finish {
                    target.meanwhile(call, move |target| {
                        target.meanwhile(call, move |target| away(target, call));
                    });
                } else {
                    away(&target, Call::Stat);
                }
                let failed = bench.upload(&target, &video, false).unwrap_err();
                assert!(
                    matches!(failed, TransferError::Target(own) if own.is(Problem::Unreachable))
                );
            }
            let copy = bench.upload_to(&target, &video);
            let name = format!("{len} bytes, a folder: {is_folder}, this run: {is_this_run}");
            let (parts, first) =
                (if len == LEN { 4 } else { 1 }, if is_folder { NAMED } else { OBJECT });
            let (object, times) = if is_folder { (SECOND, 2) } else { (OBJECT, 1) };
            assert_eq!((copy.object.as_str(), copy.verified), (object, true), "{name}");
            assert_eq!(target.objects().len(), times + 1, "{name}");
            assert_eq!(target.object(first), Some(bytes(len)), "{name}");
            assert_eq!(target.sent_parts().len(), times * parts + 1, "{name}");
        }
    }
}

/// Which file the share made of an upload is in the journal: a program that died before it recorded the copy
/// goes on with that file. One that another PC made since, of the very same bytes, is another file. Where the
/// share numbers no files nobody can tell, and the clip goes once more.
#[test]
fn a_file_the_share_named_in_the_journal_is_the_uploads_own() {
    for len in [800, LEN] {
        let bench = Bench::new("told-answer");
        let target = FakeTarget::new();
        target.names_as_a_folder();
        target.keep_versions();
        let video = bench.file(VIDEO, len);
        let first = bench.upload(&target, &video, false).unwrap();
        let again = bench.upload(&target, &video, false).unwrap();
        assert_eq!((again.remote, again.parts_sent), (first.remote.clone(), 0), "{len} bytes");
        let stat = target.stat(&first.remote).unwrap();
        target.delete(&Recorded { object: NAMED.to_owned(), stat }).unwrap();
        let other = Bench::new("told-answer-other");
        other.upload(&target, &other.file(VIDEO, len), false).unwrap();
        let anew = bench.upload(&target, &video, false).unwrap();
        assert_eq!(anew.remote.object, SECOND, "{len} bytes");
    }
    let (bench, target) = (Bench::new("no-numbers"), FakeTarget::new());
    target.names_as_a_folder();
    let video = bench.file(VIDEO, 800);
    bench.upload(&target, &video, false).unwrap();
    assert_eq!(bench.upload(&target, &video, false).unwrap().remote.object, SECOND);
}

#[test]
fn a_clip_goes_up_with_all_that_belongs_to_it_and_its_sidecar_last() {
    let bench = Bench::new("clip");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, LEN);
    bench.file("cs2/clip.jpg", 300);
    // Longer than a part.
    bench.file("cs2/clip.bspinput", 2500);
    let sidecar = bench.path("cs2/clip.json");
    fs::write(&sidecar, Bench::sidecar()).unwrap();
    let (id, journal) = (Bench::target_id(), bench.journal());
    let clip = ClipUpload {
        clip: Bench::clip(),
        target: &id,
        video: &video,
        recording: false,
        journal: &journal,
        checksum: true,
    };

    // The sidecar is the ninth send; without it the bucket shows no whole clip.
    let failing =
        Bent::on_send(
            &target,
            |send| {
                if send == 9 { Err(error(Problem::Rejected)) } else { Ok(()) }
            },
        );
    let failed = bench.with(&failing, |transfer| transfer.upload_clip(&clip));
    assert!(matches!(failed, Err(TransferError::Target(_))), "{failed:?}");
    let others = ["bspinput", "jpg", "mp4"].map(|name| OBJECT.replace("mp4", name));
    assert_eq!(target.objects(), others);

    let copy = bench.with(&target, |transfer| transfer.upload_clip(&clip)).unwrap();
    let names = ["bspinput", "jpg", "json", "mp4"].map(|name| OBJECT.replace("mp4", name));
    assert_eq!(target.objects(), names);
    assert_eq!(target.sent_parts().len(), 4 + 4 + 1, "what was there did not go again");
    let mut read = String::new();
    target.object(&names[2]).unwrap().as_slice().read_to_string(&mut read).unwrap();
    assert_eq!(read, Bench::sidecar());
    assert!(copy.verified);
    assert_eq!((copy.target.as_str(), copy.object.as_str()), ("fake", OBJECT));
    assert_eq!(copy.size.as_bytes(), 3500);
    assert_eq!(copy.crc64nvme, Some(Crc64Nvme::of(&bytes(LEN))));
    assert_eq!(copy.uploaded, bsp_model::time::Clock::wall_now(&bench.clock));
    let stamp = super::super::file_stamp(&video).unwrap();
    assert!(copy.matches_video(stamp.size, stamp.modified), "the copy is of the file as it is");
    assert_eq!(copy.sibling("json").as_deref(), Some(names[2].as_str()));
    let mark = crate::beside::digest_of(Bench::sidecar().as_bytes()).unwrap();
    let sent = [("bspinput", 2500), ("jpg", 300), ("json", mark)];
    assert_eq!(copy.sent, sent.map(|(extension, mark)| (extension.to_owned(), mark)).into());
}

#[test]
fn a_recording_gets_its_layout_object_and_any_other_video_goes_without_one() {
    let bench = Bench::new("layout");
    let target = FakeTarget::new();
    let sidecar = bench.path("cs2/clip.json");
    fs::create_dir_all(sidecar.parent().unwrap()).unwrap();
    fs::write(&sidecar, Bench::sidecar()).unwrap();
    let video = bench.path(VIDEO);
    bsp_media::test_support::record(&video);
    let (id, journal) = (Bench::target_id(), bench.journal());
    let mut clip = ClipUpload {
        clip: Bench::clip(),
        target: &id,
        video: &video,
        recording: true,
        journal: &journal,
        checksum: false,
    };
    let copy = bench.with(&target, |transfer| transfer.upload_clip(&clip)).unwrap();
    assert!(copy.verified);
    let named = crate::source::layout_object(&copy).unwrap();
    assert!(target.objects().contains(&named), "{named} is not in {:?}", target.objects());
    let layout = crate::source::fetch_layout(&target, &copy).unwrap();
    assert!(layout.is_some(), "the app finds the layout of this copy: {:?}", target.objects());

    // Bytes no layout can be made from: the clip goes up all the same, without one.
    let plain = bench.file("cs2/plain.mp4", LEN);
    fs::write(plain.with_extension("json"), Bench::sidecar()).unwrap();
    clip.video = &plain;
    fs::remove_file(&journal).unwrap();
    let copy = bench.with(&target, |transfer| transfer.upload_clip(&clip)).unwrap();
    assert!(copy.verified);
    let there = |extension: &str| target.object(&copy.sibling(extension).unwrap()).is_some();
    assert_eq!(["bsplayout", "json"].map(there), [false, true], "the sidecar went up");
}

#[test]
fn a_target_that_takes_no_checksum_gives_a_copy_verified_by_size_and_etag() {
    let bench = Bench::new("no-checksum");
    let target = FakeTarget::new();
    target.no_checksums();
    let video = bench.file(VIDEO, LEN);
    // The settings still say the target stores a checksum; its sessions say otherwise.
    let uploaded = bench.upload(&target, &video, true).unwrap();
    assert_eq!(uploaded.verdict, Verdict::Verified);
    assert_eq!(uploaded.crc64nvme, None, "no checksum is recorded for the copy");
    assert_eq!(target.object(OBJECT).unwrap(), fs::read(&video).unwrap());
}

/// Parts really go up side by side: with four lanes, four sends are inside the target
/// at the same moment, never more, and the object, its `ETag` and its checksum are those of the
/// file whatever order the parts finished in. Each send is held until four are inside, so a
/// transfer that sent one part after another would hang here.
#[test]
fn parts_go_up_side_by_side_on_as_many_connections_as_there_are_lanes() {
    const LANES: usize = 4;
    let bench = Bench::new("overlap").lanes(LANES);
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, 8500);
    // Sends inside the target now, and whether four were inside at once.
    let (inside, met) = (Mutex::new((0_usize, false)), Condvar::new());
    let most = AtomicU32::new(0);
    let holding = Bent::on_send(&target, |_| {
        let mut held = inside.lock().unwrap();
        held.0 += 1;
        most.fetch_max(u32::try_from(held.0).unwrap(), Ordering::SeqCst);
        if held.0 == LANES {
            held.1 = true;
            met.notify_all();
        }
        let mut held = met.wait_while(held, |held| !held.1).unwrap();
        held.0 -= 1;
        Ok(())
    });
    let uploaded = bench.upload(&holding, &video, true).unwrap();
    assert_eq!(most.load(Ordering::SeqCst), 4, "four sends at once, and never a fifth");
    assert_eq!((uploaded.parts_sent, uploaded.parts_kept), (9, 0));
    assert_eq!(uploaded.verdict, Verdict::Verified);
    assert_eq!(target.object(OBJECT), Some(bytes(8500)), "the parts stand in their order");
    assert_eq!(uploaded.crc64nvme, Some(Crc64Nvme::of(&bytes(8500))), "joined from the parts'");
    let mut sent = target.sent_parts();
    sent.sort_unstable();
    assert_eq!(sent, [1, 2, 3, 4, 5, 6, 7, 8, 9], "each part went up once");
    let journal = Journal::load(&bench.journal()).expect("stays until the copy is recorded");
    let numbers: Vec<u32> = journal.parts.iter().map(|part| part.number).collect();
    assert_eq!(
        numbers,
        [1, 2, 3, 4, 5, 6, 7, 8, 9],
        "written whole by parts that finished together"
    );
    assert_eq!(bench.progress.bytes(), (8500, 8500));
}

/// An upload that ends with a gap in its parts resumes with exactly the missing ones:
/// part 2 is on its way while parts 1 and 3 finish, then the target refuses it. The journal
/// holds parts 1 and 3; the resume sends part 2 and nothing else.
#[test]
fn an_upload_that_stopped_with_a_gap_in_its_parts_resumes_with_exactly_the_missing_ones() {
    for checksum in [false, true] {
        let bench = Bench::new("gap").lanes(2);
        let target = FakeTarget::new();
        let video = bench.file(VIDEO, 2500);
        let refusing = Bent::on_part(&target, |part| {
            if part != 2 {
                return Ok(());
            }
            // Until the parts on both sides of this one are up.
            target.await_sent_parts(2);
            Err(error(Problem::KeysRefused))
        });
        let failed = bench.upload(&refusing, &video, checksum);
        assert!(
            matches!(&failed, Err(TransferError::Target(error)) if error.is(Problem::KeysRefused)),
            "{failed:?}"
        );
        let journal = Journal::load(&bench.journal()).expect("the journal stays for the resume");
        assert!(journal.has(1) && !journal.has(2) && journal.has(3), "{:?}", journal.parts);
        assert_eq!(target.sent_parts(), [1, 3]);
        assert_eq!(bench.progress.bytes(), (1500, 2500), "the refused part is not counted");

        let uploaded = bench.upload(&target, &video, checksum).unwrap();
        assert_eq!((uploaded.parts_sent, uploaded.parts_kept), (1, 2));
        assert_eq!(target.sent_parts(), [1, 3, 2], "only the missing part went up");
        assert_eq!(uploaded.verdict, Verdict::Verified);
        assert_eq!(target.object(OBJECT), Some(bytes(2500)));
        assert_eq!(uploaded.crc64nvme, checksum.then(|| Crc64Nvme::of(&bytes(2500))));
        assert_eq!(bench.progress.bytes(), (2500, 2500));
    }
}

/// A stop reaches every part on its way and the thread that waits for a lane: the upload ends
/// stopped, and what finished before stays in the journal.
#[test]
fn a_stop_ends_every_part_on_its_way_and_the_wait_for_a_lane() {
    let bench = Bench::new("stop-parts").lanes(3);
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, 8500);
    let (arrived, inside) = (AtomicU32::new(0), Barrier::new(3));
    // Part 1 goes up; then three parts are inside the target at once and the stop comes.
    let stopping = Bent::on_part(&target, |part| {
        if part == 1 {
            return Ok(());
        }
        target.await_sent_parts(1);
        arrived.fetch_add(1, Ordering::SeqCst);
        inside.wait();
        bench.wait.stop();
        Err(error(Problem::Stopped))
    });
    let stopped = bench.upload(&stopping, &video, false);
    assert!(matches!(stopped, Err(TransferError::Stopped)), "{stopped:?}");
    assert_eq!(arrived.load(Ordering::SeqCst), 3, "no part started after the stop");
    assert_eq!(target.sent_parts(), [1]);
    assert_eq!(Journal::load(&bench.journal()).unwrap().parts.len(), 1);
    assert_eq!(unfinished(&target), 1, "the upload stays for the resume");
    assert!(bench.wait.waits().is_empty(), "no back-off was begun");
}

/// Regression: an upload that goes on with every part at the target read the whole file again before it heard
/// a stop or a game, since nobody waited for a lane.
#[test]
fn a_stop_ends_the_sums_of_an_upload_that_lacks_no_part() {
    let (bench, target) = (Bench::new("stop-sums"), FakeTarget::new());
    let video = bench.file(VIDEO, LEN);
    target.fail_next(Call::Finish, usize::try_from(TRIES).unwrap(), &error(Problem::Busy));
    assert!(bench.upload(&target, &video, true).is_err());
    let has_every_part = || Journal::load(&bench.journal()).unwrap().parts.len() == 4;
    assert!(has_every_part());

    bench.wait.stop();
    let stopped = bench.upload(&target, &video, true);
    assert!(matches!(stopped, Err(TransferError::Stopped)), "{stopped:?}");
    assert!(has_every_part() && unfinished(&target) == 1, "they stay for the next try");

    bench.wait.reset();
    let uploaded = bench.upload(&target, &video, true).unwrap();
    assert_eq!((uploaded.parts_sent, uploaded.verdict), (0, Verdict::Verified));
}

/// A part that fails every try in a way that may pass ends the upload after its tries instead
/// of waiting forever on its lane (`super::retry`, Giving up; eight clips once
/// held every lane for hours, the share done frozen). The lane comes free, the journal and the
/// upload at the target stay, and the clip's next try resumes with the parts that are missing.
#[test]
fn a_part_that_keeps_failing_ends_the_upload_after_its_tries_and_the_next_try_resumes() {
    let bench = Bench::new("give-up");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, LEN);
    let cut_off =
        Bent::on_part(
            &target,
            |part| {
                if part == 3 { Err(error(Problem::Unreachable)) } else { Ok(()) }
            },
        );
    let failed = bench.upload(&cut_off, &video, false);
    assert!(
        matches!(&failed, Err(TransferError::Target(error)) if error.is(Problem::Unreachable)),
        "{failed:?}"
    );
    let waits = bench.wait.waits();
    assert_eq!(waits.len(), usize::try_from(TRIES - 1).unwrap(), "{waits:?}");
    let waited = waits.iter().fold(TimeSpan::ZERO, |sum, wait| sum + *wait);
    assert!(waited <= TimeSpan::from_secs(155), "a bad line holds a part {waited} at most");
    assert_eq!(target.sent_parts(), [1, 2], "part 4 never started");
    let journal = Journal::load(&bench.journal()).expect("the journal stays for the resume");
    assert_eq!(journal.parts.len(), 2);
    assert_eq!(unfinished(&target), 1, "the upload stays for the resume");
    assert_eq!(bench.progress.bytes(), (2000, 3500), "the failed part is not counted");

    // The line is back: the next try takes the one lane again and sends only what is missing.
    let uploaded = bench.upload(&target, &video, false).unwrap();
    assert_eq!((uploaded.parts_sent, uploaded.parts_kept), (2, 2));
    assert_eq!(target.sent_parts(), [1, 2, 3, 4]);
    assert_eq!(uploaded.verdict, Verdict::Verified);
    assert_eq!(target.object(OBJECT), Some(bytes(LEN)));
}

/// Refuses every part of the upload the journal names, and only that upload.
fn refusing<'a>(target: &'a FakeTarget, journal: &Journal) -> Bent<'a> {
    Bent { refused_upload: journal.upload_id.clone(), ..Bent::on_send(target, |_| Ok(())) }
}

/// Every upload in flight is refused, so none lands a part and none can be held against
/// another (once seen: eight resumed uploads in every place, each "0 of N parts
/// done", every part send cut). The round ends after its tries with the journal kept; the
/// next round does not resume the upload that landed nothing but begins a new one, which the
/// target takes, and aborts the old one.
#[test]
fn an_upload_that_landed_no_part_starts_over_with_a_new_upload_in_the_next_round() {
    let bench = Bench::new("stuck-empty").lanes(3);
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, LEN);
    let cut_off = Bent::on_part(&target, |_| Err(error(Problem::Unreachable)));
    let failed = bench.upload(&cut_off, &video, false);
    assert!(
        matches!(&failed, Err(TransferError::Target(error)) if error.is(Problem::Unreachable)),
        "{failed:?}"
    );
    let journal = Journal::load(&bench.journal()).expect("the round keeps its journal");
    assert_eq!((journal.parts.len(), journal.stalled), (0, 1));
    assert_eq!(unfinished(&target), 1);

    // The target goes on refusing that upload; a new one it takes.
    let uploaded = bench.upload(&refusing(&target, &journal), &video, false).unwrap();
    assert_eq!((uploaded.parts_sent, uploaded.parts_kept), (4, 0));
    assert_eq!(uploaded.verdict, Verdict::Verified);
    assert_eq!(target.object(NEXT), Some(bytes(LEN)));
    assert_eq!(unfinished(&target), 0, "the old upload is aborted");
}

/// An upload that landed parts and then lands none for `MAX_STALLED` rounds in a row starts
/// over with a new upload; one round with a landed part sets the count back.
#[test]
fn an_upload_with_parts_that_lands_none_for_its_rounds_starts_over() {
    let bench = Bench::new("stuck-parts");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, LEN);
    let after_two =
        Bent::on_send(
            &target,
            |send| if send > 2 { Err(error(Problem::Unreachable)) } else { Ok(()) },
        );
    assert!(bench.upload(&after_two, &video, false).is_err());
    let journal = Journal::load(&bench.journal()).unwrap();
    assert_eq!((journal.parts.len(), journal.stalled), (2, 0), "a part landed this round");
    let refused = refusing(&target, &journal);
    for round in 1..=MAX_STALLED {
        assert!(bench.upload(&refused, &video, false).is_err());
        let journal = Journal::load(&bench.journal()).expect("resumed, not started over");
        assert_eq!((journal.parts.len(), journal.stalled), (2, round));
    }
    let uploaded = bench.upload(&refused, &video, false).unwrap();
    assert_eq!((uploaded.parts_sent, uploaded.parts_kept), (4, 0), "begun anew");
    assert_eq!(target.object(NEXT), Some(bytes(LEN)));
    assert_eq!(unfinished(&target), 0, "the old upload is aborted");
}

/// A target has every part and never finishes the upload: it starts over after `MAX_STALLED` rounds that
/// got no further, and not sooner.
#[test]
fn an_upload_that_is_never_finished_starts_over() {
    let (bench, target) = (Bench::new("stuck-finish"), FakeTarget::new());
    let video = bench.file(VIDEO, LEN);
    for round in 0..=MAX_STALLED {
        target.fail_next(Call::Finish, usize::try_from(TRIES).unwrap(), &error(Problem::Busy));
        assert!(bench.upload(&target, &video, false).is_err());
        let journal = Journal::load(&bench.journal()).expect("it goes on");
        assert_eq!((journal.parts.len(), journal.stalled), (4, round));
    }
    assert_eq!(target.sent_parts(), [1, 2, 3, 4], "no part went again");
    let uploaded = bench.upload(&target, &video, false).unwrap();
    assert_eq!((uploaded.parts_sent, uploaded.parts_kept), (4, 0), "begun anew");
    assert_eq!(unfinished(&target), 0, "the old upload is aborted");
}
