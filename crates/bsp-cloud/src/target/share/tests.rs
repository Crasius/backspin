//! The share target against a temp folder of the test's own as the "share": the copy
//! through the transfer, the resume after a cut, ranged reads, a proof that finds other bytes, a
//! folder that cannot be reached, the rename at the end and the hang-up.

use std::fs;
use std::io::Read;
use std::os::windows::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bsp_model::time::{Clock, WallTime};
use bsp_model::units::{Bitrate, ByteSize};

use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_SPARSE_FILE;

use super::*;
use crate::journal::MAX_AGE;
use crate::limit::Limit;
use crate::pages::PAGE;
use crate::platform::room_of;
use crate::target::Over;
use crate::transfer::test_support::{Bench, PART, bytes};
use crate::transfer::{TransferError, sweep_leftovers};
use crate::verify::{Crc64Nvme, Md5, Mismatch, Sent, Verdict, expected_etag, judge};
use crate::wait::StepClock;

/// The bench's share folder and a target on it that cuts as the bench does.
fn share(bench: &Bench) -> (PathBuf, ShareTarget) {
    let folder = bench.path("share");
    fs::create_dir_all(&folder).unwrap();
    let target = ShareTarget::new(&folder.to_string_lossy(), None).unwrap().with_part_size(PART);
    (folder, target)
}

/// Every file under `folder`, by its path under it with `/`.
fn files_under(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut open = vec![folder.to_path_buf()];
    while let Some(dir) = open.pop() {
        for entry in fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                open.push(path);
            } else {
                let relative = path.strip_prefix(folder).unwrap().to_string_lossy();
                found.push(relative.replace('\\', "/"));
            }
        }
    }
    found.sort();
    found
}

/// A copy in four parts goes through the transfer, is proven by reading it back (size, the
/// parts' `ETag`, CRC64NVME), lies under its final name with no temp file beside it and reads
/// in any range.
#[test]
fn a_clip_is_copied_proven_by_reading_it_back_and_read_in_ranges() {
    let bench = Bench::new("share-copy");
    let (folder, target) = share(&bench);
    let video = bench.file("clips/cs2/clip.mp4", 3500);
    let uploaded = bench.upload(&target, &video, true).unwrap();
    assert_eq!(uploaded.verdict, Verdict::Verified);
    assert_eq!((uploaded.parts_sent, uploaded.parts_kept), (4, 0));
    assert_eq!(files_under(&folder), ["cs2/clip.mp4"], "no temp file stays");
    let held = fs::read(folder.join("cs2").join("clip.mp4")).unwrap();
    assert_eq!(held, bytes(3500));
    assert_eq!(uploaded.crc64nvme, Some(Crc64Nvme::of(&held)));

    let remote = uploaded.remote;
    let mut into = vec![0_u8; 600];
    let read = target.read(&remote, ByteRange { start: 1200, len: 500 }, &mut into).unwrap();
    assert_eq!(into.get(..read), bytes(3500).get(1200..1700), "500 bytes from 1200");
    let tail = target.read(&remote, ByteRange { start: 3300, len: 900 }, &mut into).unwrap();
    assert_eq!(tail, 200, "fewer at the end");
    let past = target.read(&remote, ByteRange { start: 3500, len: 1 }, &mut into).unwrap_err();
    assert_eq!(past.problem, Problem::PastEnd);
}

/// A copy cut after its second part keeps its temp file and its journal; the next run reads the
/// two parts back from the temp file, agrees with the journal and sends only the other two.
#[test]
fn a_cut_copy_resumes_from_the_parts_its_temp_file_holds() {
    let bench = Bench::new("share-resume");
    let (folder, target) = share(&bench);
    let video = bench.file("clips/cs2/clip.mp4", 3500);
    let cut = Cut { inner: &target, at: 3 };
    let failed = bench.upload(&cut, &video, true).unwrap_err();
    assert!(matches!(failed, TransferError::Target(ref e) if e.is(Problem::KeysRefused)));
    assert!(bench.journal().exists(), "the journal stays for the resume");
    let left = files_under(&folder);
    assert!(
        left.len() == 1 && left[0].starts_with("cs2/clip.mp4.bsppart-"),
        "only a temp file, never the final name: {left:?}"
    );

    // A target of a new run knows nothing of the first one's uploads but what the share holds.
    let (_, fresh) = share(&bench);
    let uploaded = bench.upload(&fresh, &video, true).unwrap();
    assert_eq!((uploaded.parts_sent, uploaded.parts_kept), (2, 2));
    assert_eq!(uploaded.verdict, Verdict::Verified);
    assert_eq!(files_under(&folder), ["cs2/clip.mp4"]);
    assert_eq!(fs::read(folder.join("cs2").join("clip.mp4")).unwrap(), bytes(3500));
}

/// Regression: every folder an add-on ever had goes by one id. An upload to one of them was up and not
/// recorded yet when the user took another folder, a mirror of the first, where the same clip lies: its
/// video there was taken for the upload's own, and the next cut of the clip retired it.
#[test]
fn an_upload_to_one_folder_says_nothing_about_its_mirror() {
    for len in [3500, 700] {
        let bench = Bench::new("share-mirror");
        let (folder, target) = share(&bench);
        let video = bench.file("clips/cs2/clip.mp4", len);
        let first = bench.upload(&target, &video, true).unwrap();
        let (held, mirror) = (folder.join(&first.remote.object), bench.path("mirror"));
        fs::create_dir_all(mirror.join("cs2")).unwrap();
        fs::copy(&held, mirror.join("cs2/clip.mp4")).unwrap();
        let other = ShareTarget::new(&mirror.to_string_lossy(), None).unwrap().with_part_size(PART);
        let again = bench.upload(&other, &video, true).unwrap();
        assert_eq!(again.remote.object, "cs2/clip (2).mp4", "{len}: what lies there stays");
        assert_eq!(files_under(&mirror), ["cs2/clip (2).mp4", "cs2/clip.mp4"]);
        // The same folder still finishes what it began.
        let own = bench.upload(&other, &video, true).unwrap();
        assert_eq!((own.remote, own.parts_sent), (again.remote, 0), "{len}");
    }
}

/// Regression: the journal of an upload that nobody went on with ran out after the user had taken another
/// folder, a mirror of the first with the same unfinished file in it: the sweep deleted that one. Only what
/// went to the folder at hand goes, and a journal of an earlier build does not say where it went.
#[test]
fn a_journal_that_ran_out_gives_up_nothing_in_another_folder() {
    let bench = Bench::new("share-expired");
    let (folder, target) = share(&bench);
    let video = bench.file("clips/cs2/clip.mp4", 3500);
    let journals = bench.journal().parent().unwrap().to_owned();
    let left = |place: &Path| files_under(place).len();
    for says_where in [true, false] {
        bench.upload(&Cut { inner: &target, at: 3 }, &video, true).unwrap_err();
        let mirror = bench.path(if says_where { "mirror" } else { "another" });
        fs::create_dir_all(mirror.join("cs2")).unwrap();
        for name in files_under(&folder) {
            fs::copy(folder.join(&name), mirror.join(&name)).unwrap();
        }
        let other = ShareTarget::new(&mirror.to_string_lossy(), None).unwrap().with_part_size(PART);
        if !says_where {
            let json = fs::read_to_string(bench.journal()).unwrap();
            let mut before: serde_json::Value = serde_json::from_str(&json).unwrap();
            assert!(before.as_object_mut().unwrap().remove("place").is_some());
            fs::write(bench.journal(), before.to_string()).unwrap();
        }
        let now = bench.clock.wall_now().as_unix_millis() + MAX_AGE.as_millis() + 1;
        let now = WallTime::from_unix_millis(now);
        assert_eq!(sweep_leftovers(&other, &journals, now), Ok(0));
        assert_eq!((left(&mirror), bench.journal().exists()), (1, false), "{says_where}");
        fs::remove_dir_all(folder.join("cs2")).unwrap();
    }
    // In its own folder it goes.
    bench.upload(&Cut { inner: &target, at: 3 }, &video, true).unwrap_err();
    let now = bench.clock.wall_now().as_unix_millis() + MAX_AGE.as_millis() + 1;
    assert_eq!(sweep_leftovers(&target, &journals, WallTime::from_unix_millis(now)), Ok(1));
    assert_eq!(left(&folder), 0);
}

/// Everything under the names of `folder`, with its bytes.
fn held_in(folder: &Path) -> Vec<(String, Vec<u8>)> {
    let read = |name: String| (name.clone(), fs::read(folder.join(name)).unwrap());
    files_under(folder).into_iter().map(read).collect()
}

/// Regression: an upload took the place of whatever had its name, unless a sidecar beside it named
/// another clip. A newer cut of the same clip, a video nobody says anything of and one whose sidecar
/// does not read may each be the only copy: they stay as they are, and the upload gets the next name.
#[test]
fn what_has_the_name_already_stays_and_the_upload_gets_the_next_one() {
    let (own, theirs) = (Bench::sidecar(), Bench::theirs());
    for sidecar in [Some(own.as_str()), Some(theirs.as_str()), Some("{\"id\":"), None] {
        let bench = Bench::new("share-occupied");
        let (folder, target) = share(&bench);
        // Windows takes the names for the same.
        bench.file("share/cs2/Clip.mp4", 1800);
        if let Some(sidecar) = sidecar {
            fs::write(folder.join("cs2/Clip.json"), sidecar).unwrap();
        }
        let before = held_in(&folder);
        let copy = bench.upload_to(&target, &bench.file("clips/cs2/clip.mp4", 3500));
        assert_eq!(copy.object, "cs2/clip (2).mp4", "{sidecar:?}");
        assert_eq!(copy.sibling("json").as_deref(), Some("cs2/clip (2).json"));
        let now = held_in(&folder);
        assert_eq!(now.len(), before.len() + 2, "{sidecar:?}: {:?}", files_under(&folder));
        assert!(before.iter().all(|own| now.contains(own)), "{sidecar:?}");
        assert_eq!(fs::read(folder.join("cs2/clip (2).mp4")).unwrap(), bytes(3500));
    }
}

/// A plan of `len` bytes in one piece as `cs2/clip.mp4`.
fn one_piece(len: u64, over: Option<Over>) -> ObjectPlan {
    ObjectPlan {
        name: "cs2/clip.mp4".to_owned(),
        is_full_name: true,
        size: ByteSize::from_bytes(len),
        part_size: ByteSize::from_bytes(PART),
        checksum: false,
        over,
    }
}

/// Sends `data` as the one piece of `session`.
fn send_whole(target: &ShareTarget, session: &Session, data: &[u8]) -> PieceDone {
    send(target, session, (1, data))
}

fn send(target: &ShareTarget, session: &Session, (number, data): (u32, &[u8])) -> PieceDone {
    let (len, mut body) = (data.len() as u64, data);
    let piece = Piece { number, len, md5: None, crc64nvme: None, body: &mut body, cut: None };
    target.send(session, piece).unwrap()
}

/// Regression: a piece that came before those in front of it made the drive write zeros up to it, so nearly
/// all of a big file was written twice while its other pieces waited. The last one comes first here, and the
/// file never takes more room than what was sent. Once it is whole it is a file like any other.
#[test]
fn a_piece_that_comes_early_is_written_once_and_nothing_before_it() {
    const MIB: usize = 1 << 20;
    let bench = Bench::new("share-gap");
    let (folder, target) = share(&bench);
    let all = bytes(4 * MIB - 100);
    let part_size = ByteSize::from_bytes(MIB as u64);
    let plan = ObjectPlan { part_size, ..one_piece(all.len() as u64, None) };
    let session = target.begin(&plan, None).unwrap();
    let temp = folder.join(&files_under(&folder)[0]);
    let mut sent = Vec::new();
    for (number, piece) in [4, 3, 2, 1].into_iter().zip(all.chunks(MIB).rev()) {
        sent.push(send(&target, &session, (number, piece)));
        let room = room_of(&fs::File::open(&temp).unwrap()).unwrap();
        assert!(room <= (sent.len() * MIB) as u64, "piece {number}: {room} bytes on the drive");
    }
    sent.reverse();
    target.finish(&session, &sent, None).unwrap();
    let path = folder.join("cs2/clip.mp4");
    assert_eq!(fs::read(&path).unwrap(), all);
    let is_sparse = fs::metadata(&path).unwrap().file_attributes() & FILE_ATTRIBUTE_SPARSE_FILE.0;
    assert_eq!(is_sparse, 0, "it is a file like any other");
}

/// A file is as long as the whole clip from the moment its last piece came, so its length says nothing.
/// Until every piece is there it has no name of a clip, it is not finished, and an upload that goes on finds
/// none of the pieces it lacks in it.
#[test]
fn a_file_of_full_length_that_lacks_pieces_is_nowhere_a_whole_one() {
    let bench = Bench::new("share-lacks");
    let (folder, target) = share(&bench);
    let size = 2 * PAGE;
    let all = bytes(4 * size);
    let part_size = ByteSize::from_bytes(size as u64);
    let plan = ObjectPlan { part_size, ..one_piece(all.len() as u64, None) };
    let session = target.begin(&plan, None).unwrap();
    let last = send(&target, &session, (4, &all[3 * size..]));
    let left = files_under(&folder);
    assert!(left.len() == 1 && left[0].starts_with("cs2/clip.mp4.bsppart-"), "{left:?}");
    assert_eq!(fs::metadata(folder.join(&left[0])).unwrap().len(), all.len() as u64);

    let clip = RemoteRef { object: "cs2/clip.mp4".to_owned(), etag: None, version: None };
    assert_eq!(target.stat(&clip).unwrap_err().problem, Problem::Missing);
    let refused = target.finish(&session, &[last], None).unwrap_err();
    assert_eq!(refused.problem, Problem::Damaged);
    assert_eq!(files_under(&folder), left);

    let resume = Resume { upload_id: session.upload_id.unwrap() };
    let held = target.begin(&plan, Some(&resume)).unwrap().held;
    let marks: Vec<String> = all.chunks(size).map(|piece| mark_of(Crc64Nvme::of(piece))).collect();
    let is_there: Vec<bool> =
        held.iter().zip(&marks).map(|(own, mark)| own.etag == *mark).collect();
    assert_eq!(is_there, [false, false, false, true]);
}

/// Regression: two copies in one piece under one name wrote into one temp file, and the second one's
/// begin cut the first one's bytes off. Each has its own; the first that is whole has the name, and
/// nobody takes it from it.
#[test]
fn two_sends_of_one_name_do_not_touch_each_other() {
    let bench = Bench::new("share-two");
    let (folder, target) = share(&bench);
    let (first, second) = (bytes(800), vec![7; 700]);
    let one = target.begin(&one_piece(800, None), None).unwrap();
    let sent = send_whole(&target, &one, &first);
    let other = target.begin(&one_piece(700, None), None).unwrap();
    let late = send_whole(&target, &other, &second);
    target.finish(&one, &[sent], None).unwrap();
    assert_eq!(fs::read(folder.join("cs2/clip.mp4")).unwrap(), first);
    let refused = target.finish(&other, &[late], None).unwrap_err();
    assert_eq!(refused.problem, Problem::Taken, "{refused}");
    assert_eq!(fs::read(folder.join("cs2/clip.mp4")).unwrap(), first);
    target.abort(&other).unwrap();
    assert_eq!(files_under(&folder), ["cs2/clip.mp4"]);
}

/// A file goes in the place of the one it names and of no other: a file that somebody changed since
/// stays, and nothing is left of the try.
#[test]
fn a_file_takes_the_place_of_the_very_one_that_is_meant() {
    let bench = Bench::new("share-over");
    let (folder, target) = share(&bench);
    let there = folder.join("cs2/clip.mp4");
    let put = |data: &[u8], over: Option<RemoteStat>| {
        let over = over.map(Over::One);
        let session = target.begin(&one_piece(data.len() as u64, over), None).unwrap();
        let sent = send_whole(&target, &session, data);
        let ended = target.finish(&session, &[sent], None);
        if ended.is_err() {
            target.abort(&session).unwrap();
        }
        ended.map(|own| target.stat(&own).unwrap())
    };
    let first = put(b"first", None).unwrap();
    let second = put(b"second", Some(first.clone())).unwrap();
    assert_eq!(fs::read(&there).unwrap(), b"second");
    assert_eq!(put(b"third", Some(first)).unwrap_err().problem, Problem::Taken);
    assert_eq!(fs::read(&there).unwrap(), b"second");
    fs::remove_file(&there).unwrap();
    assert_eq!(put(b"third", Some(second)).unwrap_err().problem, Problem::Missing);
    assert_eq!(files_under(&folder), [""; 0], "neither a temp file nor the one before");
}

/// Regression: a delete took what lay under the name. A newer cut of the same clip that another PC put
/// there stays, also one as long and written at the same time, and so does whatever anybody writes to
/// the file; the recorded file goes, and without a word of its sum where nobody touched it.
#[test]
fn a_delete_takes_the_recorded_file_and_no_other_one() {
    let bench = Bench::new("share-delete");
    let (folder, target) = share(&bench);
    let there = folder.join("cs2").join("clip.mp4");
    let send = |len| {
        let video = bench.file("clips/cs2/clip.mp4", len);
        let remote = bench.upload(&target, &video, true).unwrap().remote;
        let stat = target.stat(&remote).unwrap();
        assert!(remote.version.is_some() && stat.version == remote.version);
        Recorded { object: remote.object, stat }
    };
    let first = send(3500);
    fs::remove_file(&there).unwrap();
    fs::remove_file(bench.journal()).unwrap();
    let second = send(1800);
    assert_eq!(target.delete(&first).unwrap_err().problem, Problem::Replaced);
    assert_eq!(fs::read(&there).unwrap(), bytes(1800), "the newer cut is another PC's");

    let mut other = bytes(1800);
    other[1200] ^= 1;
    let written = fs::metadata(&there).unwrap().modified().unwrap();
    fs::write(&there, &other).unwrap();
    fs::File::options().write(true).open(&there).unwrap().set_modified(written).unwrap();
    assert_eq!(target.delete(&second).unwrap_err().problem, Problem::Replaced);
    assert_eq!(fs::read(&there).unwrap(), other, "as long and as old, and another one");

    // A backup program that touches the file leaves its bytes, and those are what was recorded.
    fs::write(&there, bytes(1800)).unwrap();
    target.delete(&second).unwrap();
    assert!(!there.exists());
    assert_eq!(target.delete(&second).unwrap_err().problem, Problem::Missing);

    // Nobody touched this one: a record whose sum is nonsense shows that it is not read back.
    let mut own = send(1800);
    own.stat.crc64nvme = Some(1);
    target.delete(&own).unwrap();
    assert!(!there.exists());
    fs::write(&there, b"").unwrap();
    let nothing = Recorded { object: own.object, ..Recorded::default() };
    assert_eq!(target.delete(&nothing).unwrap_err().problem, Problem::Replaced, "says nothing");
}

/// While somebody writes the file, it is neither deleted nor taken for the recorded one.
#[test]
fn a_file_somebody_has_open_stays() {
    let bench = Bench::new("share-open");
    let (folder, target) = share(&bench);
    let video = bench.file("clips/cs2/clip.mp4", 1800);
    let remote = bench.upload(&target, &video, true).unwrap().remote;
    let own = Recorded { object: remote.object.clone(), stat: target.stat(&remote).unwrap() };
    let there = folder.join("cs2").join("clip.mp4");
    let open = fs::File::options().write(true).open(&there).unwrap();
    assert_eq!(target.delete(&own).unwrap_err().class(), crate::target::ErrorClass::Later);
    assert!(there.exists());
    drop(open);
    target.delete(&own).unwrap();
    assert!(!there.exists());
}

/// Whose a video is says the sidecar beside it alone; without one, or with one that does not read, it
/// is somebody else's.
#[test]
fn a_video_without_a_sidecar_that_reads_is_nobodys() {
    let bench = Bench::new("share-names");
    let (folder, target) = share(&bench);
    let there = folder.join("cs2");
    let names = || target.names("cs2/clip.mp4", Bench::clip());
    assert_eq!(names(), Ok(true), "nothing is there");
    fs::create_dir_all(&there).unwrap();
    fs::write(there.join("clip.mp4"), b"video").unwrap();
    assert_eq!(names(), Ok(false));
    fs::write(there.join("clip.json"), b"{\"id\":").unwrap();
    assert_eq!(names(), Ok(false));
    fs::write(there.join("clip.json"), Bench::sidecar()).unwrap();
    assert_eq!(names(), Ok(true));
}

/// The share target with part `at` refused as a cut line would: the transfer stops there and
/// keeps its journal.
struct Cut<'a> {
    inner: &'a ShareTarget,
    at: u32,
}

impl Target for Cut<'_> {
    fn proof(&self) -> Proof {
        self.inner.proof()
    }
    fn place(&self) -> Option<String> {
        self.inner.place()
    }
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
        if piece.number == self.at {
            return Err(TargetError::new(Problem::KeysRefused, "access denied"));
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
        self.inner.stat(remote)
    }
    fn read(&self, r: &RemoteRef, range: ByteRange, into: &mut [u8]) -> Result<usize, TargetError> {
        self.inner.read(r, range, into)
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

/// A file changed on the share after its proof is no copy of what was sent: the next proof
/// reads it back and finds another CRC64NVME.
#[test]
fn a_file_changed_on_the_share_fails_its_proof() {
    let bench = Bench::new("share-proof");
    let (folder, target) = share(&bench);
    let video = bench.file("clips/cs2/clip.mp4", 2500);
    let uploaded = bench.upload(&target, &video, true).unwrap();
    let sent = Sent { size: ByteSize::from_bytes(2500), etag: None, crc64nvme: uploaded.crc64nvme };
    let held = folder.join("cs2").join("clip.mp4");
    let mut changed = fs::read(&held).unwrap();
    changed[1500] ^= 0xff;
    fs::write(&held, &changed).unwrap();
    let stat = target.stat(&uploaded.remote).unwrap();
    assert_eq!(judge(&sent, &stat), Verdict::Wrong(Mismatch::Checksum));
    changed.truncate(2400);
    fs::write(&held, &changed).unwrap();
    let shorter = target.stat(&uploaded.remote).unwrap();
    assert_eq!(judge(&sent, &shorter), Verdict::Wrong(Mismatch::Size));
}

/// A copy an earlier build made is named as an S3 target names the same bytes, in one piece or in
/// parts, and is proven by that; one of today by its checksum.
#[test]
fn a_copy_of_an_earlier_build_is_still_proven_by_the_name_it_has() {
    let bench = Bench::new("share-etag");
    let (_, target) = share(&bench);
    let data = bytes(800);
    bench.file("share/cs2/one.mp4", 800);
    bench.file("share/cs2/two.mp4", 1800);
    let stat = |name: &str, etag: Option<String>| {
        target.stat(&RemoteRef { etag, ..RemoteRef::named(format!("cs2/{name}.mp4")) }).unwrap()
    };
    let one = expected_etag(&[Md5::of(&data)], true);
    let more = bytes(1800);
    let two = expected_etag(&[Md5::of(&more[..1000]), Md5::of(&more[1000..])], false);
    assert_eq!(stat("one", Some(one.clone())).etag, one);
    assert_eq!(stat("two", Some(two.clone())).etag, two);
    let today = stat("one", None);
    assert_eq!(today.crc64nvme, Some(Crc64Nvme::of(&data)));
    assert_eq!(today.etag, mark_of(Crc64Nvme::of(&data)));
}

/// An upload that began and wrote a part has only its temp file on the share; the sweep's
/// listing names it and its abort removes it. A piece whose bytes differ from its checksum is
/// refused as damaged.
#[test]
fn an_unfinished_copy_is_a_temp_file_the_sweep_finds_and_removes() {
    let bench = Bench::new("share-temp");
    let (folder, target) = share(&bench);
    let plan = ObjectPlan {
        name: "cs2/clip.mp4".to_owned(),
        is_full_name: false,
        size: ByteSize::from_bytes(2000),
        part_size: ByteSize::from_bytes(PART),
        checksum: false,
        over: None,
    };
    let session = target.begin(&plan, None).unwrap();
    let data = bytes(1000);
    let mut body = data.as_slice();
    let piece = Piece {
        number: 1,
        len: 1000,
        md5: Some(Md5::of(&data)),
        crc64nvme: None,
        body: &mut body,
        cut: None,
    };
    target.send(&session, piece).unwrap();
    assert!(!folder.join("cs2").join("clip.mp4").exists(), "never the final name");
    let listed = target.unfinished(None).unwrap();
    assert_eq!(listed.len(), 1);
    let listed = &listed[0].session;
    assert_eq!((&listed.object, &listed.upload_id), (&plan.name, &session.upload_id));
    assert_eq!(target.unfinished(Some("cs2/other.mp4")).unwrap().len(), 0);

    let mut damaged = data.as_slice();
    let wrong = Some(Crc64Nvme::of(b"other bytes"));
    let piece =
        Piece { number: 2, len: 1000, md5: None, crc64nvme: wrong, body: &mut damaged, cut: None };
    assert_eq!(target.send(&session, piece).unwrap_err().problem, Problem::Damaged);

    target.abort(listed).unwrap();
    assert_eq!(files_under(&folder), Vec::<String>::new());
    assert_eq!(target.abort(listed).unwrap_err().problem, Problem::Missing);
}

/// Regression: the user names a clip as they like, and the sweep took `Ace.bsppart-final.mp4` for the
/// unfinished copy `final.mp4` of `Ace`: a week later the finished video and its sidecar were gone, and
/// the look for a free name did not see them. The same for what other programs put there.
#[test]
fn the_sweep_takes_unfinished_copies_of_ours_and_no_other_file() {
    let bench = Bench::new("share-sweep");
    let (folder, target) = share(&bench);
    fs::create_dir_all(folder.join("cs2")).unwrap();
    let id = names::new_id().unwrap();
    let own = [
        format!("cs2/a.mp4.bsppart-{id}"),
        format!("cs2/Ace.bsppart-final.mp4.bsppart-{id}"),
        format!("cs2/v1.2 b.json.bsppart-{id}"),
        format!("c.bsplayout.bsppart-{id}"),
        format!("cs2/a.JPG.bsppart-{id}"),
        format!("cs2/a.bspinput.bsppart-{id}"),
        format!("cs2/a.mp4.bsppart-{}", "f".repeat(34)),
    ];
    let mut stay = [
        "cs2/Ace.bsppart-final.mp4".to_owned(),
        "cs2/Ace.bsppart-final.json".to_owned(),
        format!("cs2/Ace.bsppart-{id}.mp4"),
        format!("cs2/Ace.mp4.bsppart-{id}.mp4"),
        format!("cs2/Ace.bsppart-{id}"),
        format!("cs2/notes.txt.bsppart-{id}"),
        "cs2/b.mp4.bsppart-notes".to_owned(),
        "cs2/b.mp4.bsppart-".to_owned(),
        "cs2/b.mp4.bsppart-0123456789AB".to_owned(),
        "cs2/b.mp4.bsppart-beef".to_owned(),
        format!("cs2/b.mp4.bsppart-{}", "a".repeat(11)),
        format!("cs2/b.mp4.bsppart-{}", "a".repeat(35)),
        format!("cs2/b.mp4.bsppart-{}", "0123456789abcdef".repeat(4)),
    ];
    stay.sort();
    // Longer ago than any PC goes on with one.
    let written = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    for name in own.iter().chain(&stay) {
        let file = folder.join(name);
        fs::write(&file, name).unwrap();
        fs::File::options().write(true).open(&file).unwrap().set_modified(written).unwrap();
    }
    let journals = bench.path("journals");
    let sweep =
        || crate::transfer::sweep_leftovers(&target, &journals, bench.clock.wall_now()).unwrap();
    assert_eq!(sweep(), 7);
    assert_eq!(files_under(&folder), stay);
    let free = target.free_name("cs2/Ace.bsppart-final.mp4").unwrap();
    assert_eq!(free, "cs2/Ace.bsppart-final (2).mp4", "its name is taken");
    assert_eq!(target.free_name("cs2/a.mp4").unwrap(), "cs2/a.mp4");
}

/// The recorded file at `name` under `folder`.
fn recorded(folder: &Path, target: &ShareTarget, name: &str, bytes: &[u8]) -> Recorded {
    fs::create_dir_all(folder.join(name).parent().unwrap()).unwrap();
    fs::write(folder.join(name), bytes).unwrap();
    let stat = target.stat(&RemoteRef::named(name.to_owned())).unwrap();
    Recorded { object: name.to_owned(), stat }
}

/// Regression: the storage was looked at, and while the old copy was read back, which takes minutes for a
/// long one, a restore took the new one away. The new one is held for that long: nobody deletes it, writes
/// to it or gives its name to another file, and anybody reads it.
#[test]
fn a_file_that_is_held_stays_until_it_is_let_go() {
    let bench = Bench::new("share-held");
    let (folder, target) = share(&bench);
    let own = recorded(&folder, &target, "cs2/b.mp4", b"two");
    let (file, other) = (folder.join("cs2/b.mp4"), folder.join("cs2/other"));
    fs::write(&other, b"other").unwrap();
    let held = target.hold(&own).unwrap().expect("it is there");
    assert!(fs::remove_file(&file).is_err() && fs::rename(&other, &file).is_err());
    assert!(fs::File::options().write(true).open(&file).is_err());
    assert_eq!(fs::read(&file).unwrap(), b"two");
    // By another name of the very file too.
    assert!(target.is_one("CS2/B.mp4", "cs2/b.mp4").unwrap());
    let alias = Recorded { object: "CS2/B.mp4".to_owned(), ..own.clone() };
    assert_eq!(target.retire(&alias).unwrap_err().problem, Problem::Busy);
    drop(held);
    fs::remove_file(&file).unwrap();
    assert!(target.hold(&own).unwrap().is_none(), "it is gone");
    assert!(!target.is_one("cs2/b.mp4", "cs2/b.mp4").unwrap(), "nor is it any other one");
}

/// What nobody asked to delete goes only as the very file that was recorded: the same bytes in another
/// file are another copy, a backup for one, and a record that names no file says nothing. The user's own
/// delete takes both.
#[test]
fn a_file_goes_by_itself_only_as_the_one_that_was_recorded() {
    let bench = Bench::new("share-retire");
    let (folder, target) = share(&bench);
    let name = "cs2/a.mp4";
    let own = recorded(&folder, &target, name, b"one");
    let unnamed =
        Recorded { stat: RemoteStat { version: None, ..own.stat.clone() }, ..own.clone() };
    assert_eq!(target.retire(&unnamed).unwrap_err().problem, Problem::Replaced);
    // Touched and nothing else: still the file.
    let file = fs::File::options().write(true).open(folder.join(name)).unwrap();
    file.set_modified(std::time::UNIX_EPOCH).unwrap();
    drop(file);
    target.retire(&own).unwrap();

    let own = recorded(&folder, &target, name, b"one");
    // The one that was recorded stays, so its number is not given again.
    fs::rename(folder.join(name), folder.join("cs2/before")).unwrap();
    fs::copy(folder.join("cs2/before"), folder.join(name)).unwrap();
    assert_eq!(target.retire(&own).unwrap_err().problem, Problem::Replaced);
    assert_eq!(fs::read(folder.join(name)).unwrap(), b"one");
    target.delete(&own).unwrap();
}

/// A folder that is not there cannot be reached: the test says so, and an upload waits as for
/// a server that does not answer, instead of making the folder anew.
#[test]
fn a_folder_that_is_gone_is_unreachable_and_never_made_anew() {
    let bench = Bench::new("share-gone");
    let gone = bench.path("no-share");
    let target = ShareTarget::new(&gone.to_string_lossy(), None).unwrap();
    let checked = target.check().unwrap_err();
    assert_eq!(checked.problem, Problem::Unreachable);
    assert!(checked.what.source().contains("was not found"), "{checked}");
    let plan = ObjectPlan {
        name: "cs2/clip.mp4".to_owned(),
        is_full_name: false,
        size: ByteSize::from_bytes(10),
        part_size: ByteSize::from_bytes(PART),
        checksum: false,
        over: None,
    };
    assert_eq!(target.begin(&plan, None).unwrap_err().problem, Problem::Unreachable);
    assert!(!gone.exists(), "not made");
    let read = target.stat(&RemoteRef::named("cs2/clip.mp4".to_owned())).unwrap_err();
    assert_eq!(read.problem, Problem::Unreachable, "the folder's trouble, not the object's");
}

/// The test of a folder writes, reads back and removes a file of its own; nothing stays.
#[test]
fn the_test_writes_reads_back_and_removes_its_own_file() {
    let bench = Bench::new("share-check");
    let (folder, target) = share(&bench);
    assert_eq!(
        target.check(),
        Ok(Probe { can_delete: true, stores_crc64nvme: true, proof: Proof::Checksum })
    );
    assert_eq!(files_under(&folder), Vec::<String>::new());
    assert!(target.free_space().unwrap() > ByteSize::from_bytes(0));
}

/// A hang-up ends a write in flight at its next step, as [`Problem::Stopped`].
#[test]
fn a_hang_up_stops_a_write_in_flight() {
    let bench = Bench::new("share-hang-up");
    let (_, target) = share(&bench);
    let len = (2 * files::STEP) as u64;
    let plan = ObjectPlan {
        name: "cs2/big.mp4".to_owned(),
        is_full_name: false,
        size: ByteSize::from_bytes(len),
        part_size: ByteSize::from_bytes(len),
        checksum: false,
        over: None,
    };
    let session = target.begin(&plan, None).unwrap();
    let data = vec![1_u8; 2 * files::STEP];
    let mut body = HangsUp { bytes: data.as_slice(), target: &target };
    let piece = Piece {
        number: 1,
        len,
        md5: Some(Md5::of(&data)),
        crc64nvme: None,
        body: &mut body,
        cut: None,
    };
    assert_eq!(target.send(&session, piece).unwrap_err().problem, Problem::Stopped);
}

/// A body that hangs its target up while it is read.
struct HangsUp<'a> {
    bytes: &'a [u8],
    target: &'a ShareTarget,
}

impl Read for HangsUp<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.target.hang_up();
        self.bytes.read(buf)
    }
}

/// What goes to a share and what comes back is paid for as on a connection. The clock stands still,
/// so there is what a rest leaves and not a byte more.
#[test]
fn a_copy_and_its_proof_use_up_the_users_limits() {
    const LEN: u32 = 6 * 4096;
    let bench = Bench::new("share-limit");
    let (_, mut target) = share(&bench);
    let clock = StepClock::new();
    let limits = Limits::on(&(Arc::new(clock.clone()) as Arc<dyn Clock>), &clock.timing());
    // Sixty milliseconds of it are the copy.
    let rate = Bitrate::from_bps(LEN * 8 / 6 * 100);
    limits.up.set(Some(rate));
    limits.down.set(Some(rate));
    target.limits = limits.clone();
    let target = target.with_part_size(u64::from(LEN));
    let plan = ObjectPlan {
        name: "clip.mp4".to_owned(),
        is_full_name: false,
        size: ByteSize::from_bytes(LEN.into()),
        part_size: ByteSize::from_bytes(LEN.into()),
        checksum: false,
        over: None,
    };
    let session = target.begin(&plan, None).unwrap();
    let data = bytes(usize::try_from(LEN).unwrap());
    let mut body = data.as_slice();
    let len = LEN.into();
    let piece = Piece {
        number: 1,
        len,
        md5: Some(Md5::of(&data)),
        crc64nvme: None,
        body: &mut body,
        cut: None,
    };
    let sent = target.send(&session, piece).unwrap();
    let remote = target.finish(&session, &[sent], None).unwrap();
    // The next byte goes, the one after it waits for its turn.
    let used_up = |limit: &Limit| limit.pay(1, &|| true) && !limit.pay(1, &|| true);
    assert!(used_up(&limits.up), "the copy");
    let sum = Some(Crc64Nvme::of(&data));
    assert_eq!(target.stat(&remote).unwrap().crc64nvme, sum, "a look, which reads nothing");
    assert_eq!(target.stat(&remote).unwrap().crc64nvme, sum);
    assert!(used_up(&limits.down), "what was read back, once");
}

/// The look right after an upload is for that file alone: one that changed since is read, and so is
/// one that is asked for again.
#[test]
fn a_look_takes_no_file_for_the_one_that_was_written() {
    let bench = Bench::new("share-look");
    let (folder, target) = share(&bench);
    // Parts of whole pages go past the cache; the last one ends within a page.
    let target = target.with_part_size(8192);
    let data = bytes(20_000);
    let plan = ObjectPlan {
        name: "cs2/clip.mp4".to_owned(),
        is_full_name: false,
        size: ByteSize::from_bytes(20_000),
        part_size: ByteSize::from_bytes(8192),
        checksum: true,
        over: None,
    };
    let place = folder.join("cs2").join("clip.mp4");
    for is_changed in [false, true] {
        let session = target.begin(&plan, None).unwrap();
        let sent: Vec<_> = (1..)
            .zip(data.chunks(8192))
            .map(|(number, own)| {
                let (mut body, len) = (own, own.len() as u64);
                let piece =
                    Piece { number, len, md5: None, crc64nvme: None, body: &mut body, cut: None };
                target.send(&session, piece).unwrap()
            })
            .collect();
        let remote = target.finish(&session, &sent, None).unwrap();
        assert!(fs::read(&place).unwrap() == data, "whole, and no page's rest behind it");
        let mut there = data.clone();
        if is_changed {
            there[9000] ^= 1;
            let later = fs::metadata(&place).unwrap().modified().unwrap();
            fs::write(&place, &there).unwrap();
            let later = later + std::time::Duration::from_secs(2);
            fs::File::options().write(true).open(&place).unwrap().set_modified(later).unwrap();
        }
        let sum = Some(Crc64Nvme::of(&there));
        assert_eq!(target.stat(&remote).unwrap().crc64nvme, sum, "changed: {is_changed}");
        // A program that puts the time back deceives a look, and no reading.
        let time = fs::metadata(&place).unwrap().modified().unwrap();
        there[1] ^= 1;
        fs::write(&place, &there).unwrap();
        fs::File::options().write(true).open(&place).unwrap().set_modified(time).unwrap();
        assert_eq!(target.stat(&remote).unwrap().crc64nvme, Some(Crc64Nvme::of(&there)));
        fs::remove_file(&place).unwrap();
    }
}

/// Regression: the target remembered the last file alone, so of clips that ended together all but one
/// were read back whole. A look that reads nothing is the one a changed byte under the old time deceives.
#[test]
fn clips_that_end_together_are_each_looked_at_without_a_read() {
    let bench = Bench::new("share-together");
    let (folder, target) = share(&bench);
    let data = bytes(900);
    let sum = Some(Crc64Nvme::of(&data));
    let finished = ["cs2/one.mp4", "cs2/two.mp4", "cs2/three.mp4"].map(|name| {
        let plan = ObjectPlan { name: name.to_owned(), ..one_piece(900, None) };
        let session = target.begin(&plan, None).unwrap();
        let sent = send_whole(&target, &session, &data);
        target.finish(&session, &[sent], None).unwrap()
    });
    for remote in &finished {
        let place = folder.join(&remote.object);
        let time = fs::metadata(&place).unwrap().modified().unwrap();
        fs::write(&place, &bytes(901)[1..]).unwrap();
        fs::File::options().write(true).open(&place).unwrap().set_modified(time).unwrap();
        assert_eq!(target.stat(remote).unwrap().crc64nvme, sum, "{}", remote.object);
    }
}

#[test]
fn a_folder_is_a_unc_path_with_a_share_or_a_drives_folder() {
    let folder = folder_of;
    assert_eq!(
        folder(" //nas/clips/backspin/ "),
        Some((PathBuf::from(r"\\nas\clips\backspin"), Some(r"\\nas\clips".to_owned())))
    );
    assert_eq!(
        folder(r"\\nas\clips"),
        Some((PathBuf::from(r"\\nas\clips"), Some(r"\\nas\clips".to_owned())))
    );
    assert_eq!(folder(r"Z:\clips\"), Some((PathBuf::from(r"Z:\clips"), None)));
    assert_eq!(folder("z:"), Some((PathBuf::from(r"z:\"), None)));
    for refused in ["", r"\\nas", r"\\nas\", "clips", r"\\nas\clips\..\x", "1:"] {
        assert_eq!(folder(refused), None, "{refused:?}");
        assert!(ShareTarget::new(refused, None).is_err());
    }
    let target = ShareTarget::new(r"\\nas\clips", None).unwrap();
    assert_eq!(target.path_of("cs2/a.mp4").unwrap(), PathBuf::from(r"\\nas\clips\cs2\a.mp4"));
    for name in ["../x.mp4", "cs2//a.mp4", "./a.mp4", ""] {
        assert_eq!(target.path_of(name).unwrap_err().problem, Problem::Rejected, "{name:?}");
    }
}

/// Regression: what a copy elsewhere is deleted on was the sum of what was sent. Here it is what the share
/// has on its disk, also right after the upload, and nobody changes it while the answer is held.
#[test]
fn a_proof_is_read_from_the_share_and_holds_the_file() {
    let bench = Bench::new("share-prove");
    let (folder, target) = share(&bench);
    let video = bench.file("clips/cs2/clip.mp4", 2500);
    let copy = bench.upload_to(&target, &video);
    let own = copy.video();
    let there = folder.join("cs2").join("clip.mp4");
    let held = target.prove(&own).unwrap();
    assert!(held.is_some());
    fs::write(&there, b"other").unwrap_err();
    fs::remove_file(&there).unwrap_err();
    drop(held);
    let mut changed = fs::read(&there).unwrap();
    changed[1500] ^= 0xff;
    let modified = fs::metadata(&there).unwrap().modified().unwrap();
    fs::write(&there, &changed).unwrap();
    fs::File::options().write(true).open(&there).unwrap().set_modified(modified).unwrap();
    assert!(target.prove(&own).unwrap().is_none(), "a byte was changed under its time");
    fs::remove_file(&there).unwrap();
    assert!(target.prove(&own).unwrap().is_none(), "it is gone");
}

/// Regression: a move into the share's own folder found the clip there, took it for the copy it had made
/// and deleted it.
#[test]
fn a_share_knows_its_own_folder_and_files_by_whatever_way_somebody_comes() {
    let bench = Bench::new("share-own");
    let (folder, target) = share(&bench);
    let copy = bench.upload_to(&target, &bench.file("clips/cs2/clip.mp4", 700));
    let there = folder.join("cs2/clip.mp4");
    // Another name for the same file and folder, as a mapped drive gives one.
    let (beside, elsewhere) = (bench.path("again.mp4"), bench.path("elsewhere"));
    fs::hard_link(&there, &beside).unwrap();
    fs::create_dir_all(&elsewhere).unwrap();
    assert!(target.is_at(&copy.object, &there).unwrap());
    assert!(target.is_at(&copy.object, &beside).unwrap());
    fs::copy(&there, elsewhere.join("clip.mp4")).unwrap();
    assert!(!target.is_at(&copy.object, &elsewhere.join("clip.mp4")).unwrap(), "a copy of it");
    assert!(!target.is_at(&copy.object, &elsewhere.join("none.mp4")).unwrap());
    for (path, meets) in [
        (folder.clone(), true),
        (folder.join("cs2"), true),
        (folder.parent().unwrap().to_path_buf(), true),
        (folder.join("CS2/../CS2"), true),
        (elsewhere, false),
    ] {
        assert_eq!(target.meets(&path).unwrap(), meets, "{}", path.display());
    }
}
