//! The upload against the target in memory: the journal, the resume, every error class, what
//! a finished upload is worth, and parts that go up side by side.

use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use bsp_model::time::TimeSpan;

use super::test_support::{Bench, bytes};
use super::{ClipUpload, TransferError, Uploaded};
use crate::journal::{Journal, MAX_AGE, MAX_STALLED};
use crate::target::fake::{Call, FakeTarget, ROOT};
use crate::target::{
    ByteRange, ObjectPlan, Piece, PieceDone, Probe, Problem, RemoteRef, RemoteStat, Resume,
    Session, Target, TargetError, TargetTraits,
};
use crate::verify::{Crc64Nvme, Doubt, Md5, Mismatch, Verdict, expected_etag};
use crate::wait::Wait as _;

const VIDEO: &str = "cs2/clip.mp4";
/// The video's object on the fake.
const OBJECT: &str = "fake-root/cs2/clip.mp4";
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
    fn unfinished(&self, object: Option<&str>) -> Result<Vec<Session>, TargetError> {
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
    fn delete(&self, remote: &RemoteRef) -> Result<(), TargetError> {
        self.inner.delete(remote)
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
fn a_file_within_one_part_goes_up_as_one_piece_without_a_journal() {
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
        assert!(!bench.journal().exists(), "nothing to resume");
    }
}

#[test]
fn a_larger_file_goes_up_in_parts_with_the_journal_written_after_each() {
    let bench = Bench::new("parts");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, LEN);
    // The journal on disk when send `n` begins holds the `n - 1` parts before it.
    let watching = Bent::on_send(&target, |send| {
        let journal = Journal::load(&bench.journal()).expect("written when the upload began");
        assert_eq!(journal.parts.len(), usize::try_from(send - 1).unwrap(), "before send {send}");
        assert_eq!(journal.bytes_done(), u64::from(send - 1) * 1000);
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
        assert_eq!(target.object(OBJECT), Some(bytes(LEN)), "{name}");
        // A damaged journal cannot name its upload; the fresh start aborts it by its object.
        assert_eq!(unfinished(&target), 0, "{name}: the old upload is aborted");
    }
}

#[test]
fn a_file_of_another_length_starts_over_with_its_own_bytes() {
    let bench = Bench::new("rewritten");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, LEN);
    interrupt(&bench, &target, &video, false);
    let video = bench.file(VIDEO, 2200);
    let uploaded = bench.upload(&target, &video, false).unwrap();
    assert_eq!((uploaded.parts_sent, uploaded.parts_kept), (3, 0));
    assert_eq!(target.object(OBJECT), Some(bytes(2200)));
    assert_eq!(unfinished(&target), 0);
}

#[test]
fn a_file_that_changes_while_it_is_read_is_no_copy() {
    let bench = Bench::new("changed-meanwhile");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, LEN);
    let appending = Bent::on_send(&target, |send| {
        if send == 2 {
            fs::File::options().append(true).open(&video).unwrap().write_all(b"more").unwrap();
        }
        Ok(())
    });
    let failed = bench.upload(&appending, &video, false);
    assert!(matches!(failed, Err(TransferError::FileChanged)), "{failed:?}");
    assert!(target.objects().is_empty(), "no object was made");
    assert_eq!(unfinished(&target), 0, "the upload was aborted");
    assert!(!bench.journal().exists(), "the next try starts fresh");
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
    let fulls = [5, 10, 20].map(TimeSpan::from_secs);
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
    let copy = bench.upload_to(&target, &video);
    assert!(!copy.verified, "recorded, and never a reason to remove the file");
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

    // The object was replaced meanwhile: the journal proves nothing, the upload starts over.
    target.put_object(OBJECT, b"something else");
    let anew = bench.upload(&target, &video, true).unwrap();
    assert_eq!((anew.parts_sent, anew.parts_kept), (4, 0));
    assert_eq!(target.object(OBJECT), Some(bytes(LEN)));
}

#[test]
fn a_clip_goes_up_as_video_then_picture_then_sidecar() {
    let bench = Bench::new("clip");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, LEN);
    let picture = bench.file("cs2/clip.jpg", 300);
    let sidecar = bench.path("cs2/clip.json");
    fs::write(&sidecar, Bench::SIDECAR).unwrap();
    let (id, journal) = (Bench::target_id(), bench.journal());
    let clip = ClipUpload {
        clip: Bench::CLIP,
        target: &id,
        video: &video,
        picture: Some(&picture),
        sidecar: &sidecar,
        recording: false,
        journal: &journal,
        checksum: true,
    };

    // The sidecar is the sixth send; without it the bucket shows no whole clip.
    let failing =
        Bent::on_send(
            &target,
            |send| {
                if send == 6 { Err(error(Problem::Rejected)) } else { Ok(()) }
            },
        );
    let failed = bench.with(&failing, None, |transfer| transfer.upload_clip(&clip));
    assert!(matches!(failed, Err(TransferError::Target(_))), "{failed:?}");
    assert_eq!(target.objects(), [format!("{ROOT}/cs2/clip.jpg"), OBJECT.to_owned()]);

    let copy = bench.with(&target, None, |transfer| transfer.upload_clip(&clip)).unwrap();
    let names = ["clip.jpg", "clip.json", "clip.mp4"].map(|name| format!("{ROOT}/cs2/{name}"));
    assert_eq!(target.objects(), names);
    assert_eq!(target.sent_parts().len(), 4 + 1 + 2, "the video's parts went up once");
    let mut read = String::new();
    target.object(&names[1]).unwrap().as_slice().read_to_string(&mut read).unwrap();
    assert_eq!(read, Bench::SIDECAR);
    assert!(copy.verified);
    assert_eq!((copy.target.as_str(), copy.object.as_str()), ("fake", OBJECT));
    assert_eq!(copy.size.as_bytes(), 3500);
    assert_eq!(copy.crc64nvme, Some(Crc64Nvme::of(&bytes(LEN))));
    assert_eq!(copy.uploaded, bsp_model::time::Clock::wall_now(&bench.clock));
    let stamp = super::file_stamp(&video).unwrap();
    assert!(copy.matches_video(stamp.size, stamp.modified), "the copy is of the file as it is");
    assert_eq!(copy.sibling("json").as_deref(), Some(names[1].as_str()));
}

#[test]
fn a_recording_gets_its_layout_object_and_any_other_video_goes_without_one() {
    let bench = Bench::new("layout");
    let target = FakeTarget::new();
    let sidecar = bench.path("cs2/clip.json");
    fs::create_dir_all(sidecar.parent().unwrap()).unwrap();
    fs::write(&sidecar, Bench::SIDECAR).unwrap();
    let video = bench.path(VIDEO);
    bsp_media::test_support::record(&video);
    let (id, journal) = (Bench::target_id(), bench.journal());
    let mut clip = ClipUpload {
        clip: Bench::CLIP,
        target: &id,
        video: &video,
        picture: None,
        sidecar: &sidecar,
        recording: true,
        journal: &journal,
        checksum: false,
    };
    let copy = bench.with(&target, None, |transfer| transfer.upload_clip(&clip)).unwrap();
    assert!(copy.verified);
    let named = crate::source::layout_object(&copy).unwrap();
    assert!(target.objects().contains(&named), "{named} is not in {:?}", target.objects());
    let layout = crate::source::fetch_layout(&target, &copy).unwrap();
    assert!(layout.is_some(), "the app finds the layout of this copy: {:?}", target.objects());

    // Bytes no layout can be made from: the clip goes up all the same, without one.
    let plain = bench.file("cs2/plain.mp4", LEN);
    clip.video = &plain;
    fs::remove_file(&journal).unwrap();
    let copy = bench.with(&target, None, |transfer| transfer.upload_clip(&clip)).unwrap();
    assert!(copy.verified);
    assert!(!target.objects().contains(&format!("{ROOT}/cs2/plain.bsplayout")));
    assert!(target.objects().contains(&format!("{ROOT}/cs2/clip.json")), "the sidecar went up");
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
/// transfer that sent one part after another would hang here, and the watchdog would end it.
#[test]
fn parts_go_up_side_by_side_on_as_many_connections_as_there_are_lanes() {
    const LANES: usize = 4;
    let _watchdog = bsp_testkit::Watchdog::new("parts-overlap", Duration::from_secs(60));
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
    let _watchdog = bsp_testkit::Watchdog::new("parts-gap", Duration::from_secs(60));
    for checksum in [false, true] {
        let bench = Bench::new("gap").lanes(2);
        let target = FakeTarget::new();
        let video = bench.file(VIDEO, 2500);
        let refusing = Bent::on_part(&target, |part| {
            if part != 2 {
                return Ok(());
            }
            // Until the parts on both sides of this one are up.
            while target.sent_parts().len() < 2 {
                std::thread::yield_now();
            }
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
    let _watchdog = bsp_testkit::Watchdog::new("parts-stop", Duration::from_secs(60));
    let bench = Bench::new("stop-parts").lanes(3);
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, 8500);
    let arrived = AtomicU32::new(0);
    // Part 1 goes up; then three parts are inside the target at once and the stop comes.
    let stopping = Bent::on_part(&target, |part| {
        if part == 1 {
            return Ok(());
        }
        while target.sent_parts().is_empty() {
            std::thread::yield_now();
        }
        if arrived.fetch_add(1, Ordering::SeqCst) + 1 == 3 {
            bench.wait.stop();
        }
        while !bench.wait.stopped() {
            std::thread::yield_now();
        }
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

/// A part that fails every try in a way that may pass ends the upload after its tries instead
/// of waiting forever on its lane (`super::retry`, Giving up; eight clips once
/// held every lane for hours, the share done frozen). The lane comes free, the journal and the
/// upload at the target stay, and the clip's next try resumes with the parts that are missing.
#[test]
fn a_part_that_keeps_failing_ends_the_upload_after_its_tries_and_the_next_try_resumes() {
    let _watchdog = bsp_testkit::Watchdog::new("parts-give-up", Duration::from_secs(60));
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
    assert_eq!(waits.len(), usize::try_from(super::TRIES - 1).unwrap(), "{waits:?}");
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

/// A clip whose video is up but whose sidecar keeps failing ends too, and leaves the lanes and
/// the target as they were: nothing half-written stays where the library would read it.
#[test]
fn a_sidecar_that_keeps_failing_ends_the_clip_after_its_tries() {
    let _watchdog = bsp_testkit::Watchdog::new("sidecar-give-up", Duration::from_secs(60));
    let bench = Bench::new("sidecar-give-up");
    let target = FakeTarget::new();
    let video = bench.file(VIDEO, LEN);
    let sidecar = bench.path("cs2/clip.json");
    fs::write(&sidecar, Bench::SIDECAR).unwrap();
    let (id, journal) = (Bench::target_id(), bench.journal());
    let clip = ClipUpload {
        clip: Bench::CLIP,
        target: &id,
        video: &video,
        picture: None,
        sidecar: &sidecar,
        recording: false,
        journal: &journal,
        checksum: false,
    };
    // Sends 1 to 4 are the video's parts; every send after them is the sidecar's.
    let failing =
        Bent::on_send(&target, |send| if send > 4 { Err(error(Problem::Busy)) } else { Ok(()) });
    let failed = bench.with(&failing, None, |transfer| transfer.upload_clip(&clip));
    assert!(
        matches!(&failed, Err(TransferError::Target(error)) if error.is(Problem::Busy)),
        "{failed:?}"
    );
    assert_eq!(target.objects(), [OBJECT], "the sidecar is not there, so no whole clip is");
    let copy = bench.with(&target, None, |transfer| transfer.upload_clip(&clip)).unwrap();
    assert!(copy.verified, "the next try finds the video up and sends the sidecar");
    assert_eq!(target.sent_parts().len(), 4 + 1, "the video went up once");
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
    let _watchdog = bsp_testkit::Watchdog::new("stuck-empty", Duration::from_secs(60));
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
    assert_eq!(target.object(OBJECT), Some(bytes(LEN)));
    assert_eq!(unfinished(&target), 0, "the old upload is aborted");
}

/// An upload that landed parts and then lands none for `MAX_STALLED` rounds in a row starts
/// over with a new upload; one round with a landed part sets the count back.
#[test]
fn an_upload_with_parts_that_lands_none_for_its_rounds_starts_over() {
    let _watchdog = bsp_testkit::Watchdog::new("stuck-parts", Duration::from_secs(60));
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
    assert_eq!(target.object(OBJECT), Some(bytes(LEN)));
    assert_eq!(unfinished(&target), 0, "the old upload is aborted");
}
