//! What is being written, so a crash leaves a record of what to finish: the running recording
//! (bsp-store's `recording_state_file`, PL-08) and the clip the disk thread is at (its
//! `clip_state_file`).
//!
//! - **Write.** The recording writer writes its record (atomically) once the file exists, with the
//!   sidecar drafted for it, and removes it after the sidecar is written ([`over`]). The disk thread
//!   does the same with a clip, before the file exists: it has another name until it is whole. Each has
//!   a record of its own, so one that stays is in nobody's way: up to 0.7.3 the next recording wrote
//!   over it.
//! - **Recovery.** At the start of the program's first engine the disk thread reads all of them; later
//!   what is on record may still be written. A video whose sidecar is missing was cut by a crash:
//!   a recording's fragmented MP4 is playable to the last whole fragment, so `bsp_media::probe`
//!   gives its duration, video and audio tracks, and the drafted sidecar with those values becomes
//!   its sidecar. Markers of a recovered recording are lost (they lived in the crashed process); a
//!   clip's are in its draft. Its input track `<stem>.bspinput` (`recording::input`) lies beside
//!   the video under the same stem and needs nothing: it stays where it is, and its readers
//!   take it up to its last whole chunk.
//! - **A record goes** when its video has a sidecar, is nowhere or is none that plays. It stays for the
//!   next start while nobody can tell or the sidecar cannot be written: the recorder starts with
//!   Windows, maybe before a drive or a share is there, a scanner has the video open, or the drive is
//!   full. One is a few kilobytes, and only a crash or a failed save leaves one.
//! - **A clip's video without its name** gets it here (`bsp_store::library::end_nameless`). A look at the
//!   clip folders does that too, but needs the library's catalogue, which another program may hold for
//!   longer than a look waits, and says of nothing that it is not there.

use std::io;
use std::path::{Path, PathBuf};

use bsp_media::MediaError;
use bsp_model::clip::Sidecar;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::{self, ClipEntry};
use bsp_store::{AppPaths, atomic, json_file};
use serde::{Deserialize, Serialize};

/// A record: the video, and the sidecar it is to have.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct UnderWay {
    pub(crate) video_path: PathBuf,
    pub(crate) sidecar: Sidecar,
}

/// `own` is being written: its record goes to `file` (module doc, Write).
pub(crate) fn begin(file: &Path, own: &UnderWay) {
    if let Err(error) = atomic::write_json(file, own) {
        tracing::warn!("no record of what is written; a crash would leave no sidecar: {error}");
    }
}

/// The video on record in `file` has its sidecar, or is to have none: the record goes (module doc).
pub(crate) fn over(file: &Path) {
    match std::fs::remove_file(file) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            tracing::warn!("{} not removed: {error}", file.display());
        }
        _ => {}
    }
}

/// Finishes the recordings and the clips that a crash left behind (module doc).
pub(crate) fn recover(library: &Catalogue) -> Vec<Result<ClipEntry, String>> {
    let files = on_record(library.paths().local_dir()).unwrap_or_else(|error| {
        tracing::warn!("what a crash may have left behind waits for the next start: {error}");
        Vec::new()
    });
    files.iter().filter_map(|file| recover_one(library, file)).collect()
}

/// The records in `folder`.
pub(crate) fn on_record(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let all = match std::fs::read_dir(folder) {
        // Nothing was ever kept.
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(files),
        all => all?,
    };
    for item in all {
        let item = item?;
        if item.file_name().to_str().is_some_and(AppPaths::is_state_file) {
            files.push(item.path());
        }
    }
    Ok(files)
}

/// Finishes the video on record in `file`; `None` when there is none, or none to be reached.
fn recover_one(library: &Catalogue, file: &Path) -> Option<Result<ClipEntry, String>> {
    let load = json_file::load_json::<Option<UnderWay>>(file);
    if let Some(note) = load.note {
        tracing::warn!("{}: {note:?}", file.display());
    }
    let UnderWay { video_path, sidecar } = load.value?;
    if !video_path.parent().is_some_and(Path::is_dir) {
        tracing::info!("{} cannot be reached; its record stays", video_path.display());
        return None;
    }
    let is_there = match library::end_nameless(&video_path) {
        Ok(is_there) => is_there,
        Err(error) => {
            tracing::warn!("a video on record waits for the next start: {error}");
            return None;
        }
    };
    let is_left = is_there && !video_path.with_extension("json").exists();
    let result = is_left.then(|| finish_from_probe(library, &video_path, sidecar));
    if !matches!(&result, Some(Err(error)) if is_for_now(error)) {
        over(file);
    }
    result.map(|own| own.map_err(|error| error.to_string()))
}

/// Whether what failed may go well another time: the video did not read or its sidecar was not written,
/// and not that the video is none.
fn is_for_now(error: &MediaError) -> bool {
    matches!(error, MediaError::Io { source, .. } if source.kind() != io::ErrorKind::UnexpectedEof)
}

/// The sidecar of `video` from its own content and the `draft` written at its start.
pub(crate) fn finish_from_probe(
    library: &Catalogue,
    video: &Path,
    mut draft: Sidecar,
) -> Result<ClipEntry, MediaError> {
    let probe = bsp_media::probe(video)?;
    draft.duration = probe.duration;
    if let Some(info) = probe.video {
        draft.video = info;
    }
    draft.audio = probe.audio;
    library::write_new(library, &draft, video).map_err(|source| {
        let path = video.to_owned();
        MediaError::Io { action: "add to the library", path, source }
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::os::windows::fs::OpenOptionsExt as _;

    use bsp_model::clip::{ClipKind, SIDECAR_VERSION, VideoCodec, VideoInfo};
    use bsp_model::game::GameId;
    use bsp_model::ids::ClipId;
    use bsp_model::time::{TimeSpan, WallTime};
    use bsp_model::units::{Bitrate, FrameRate};

    use super::*;

    /// Another program may only read the file, not rename it.
    const FILE_SHARE_READ: u32 = 1;

    fn temp_paths(name: &str) -> (AppPaths, PathBuf) {
        let root = std::env::temp_dir().join(format!("bsp-engine-{name}-{}", std::process::id()));
        let _fresh = std::fs::remove_dir_all(&root);
        let paths = AppPaths::new(root.join("config"), root.join("local"), root.join("clips"));
        std::fs::create_dir_all(paths.local_dir()).unwrap();
        (paths, root)
    }

    pub(crate) fn sidecar() -> Sidecar {
        Sidecar {
            overlay: None,
            version: SIDECAR_VERSION,
            id: ClipId::from_u128(7),
            game: GameId::new("cs2"),
            game_name: "Counter-Strike 2".to_owned(),
            kind: ClipKind::Recording,
            created: WallTime::from_unix_millis(1_750_000_000_000),
            began: None,
            duration: TimeSpan::ZERO,
            video: VideoInfo {
                codec: VideoCodec::Av1,
                width: 2560,
                height: 1440,
                frame_rate: FrameRate::fps(144),
                bitrate: Bitrate::from_mbps(100),
                hdr: false,
            },
            audio: Vec::new(),
            markers: Vec::new(),
            kinds: Vec::new(),
            title: None,
            favourite: false,
            trim: None,
            labels: Vec::new(),
            tags: Vec::new(),
            source_clip: None,
            facets: Vec::new(),
            copies: Vec::new(),
            brought_back: false,
            moved_from: Vec::new(),
            interrupted: None,
            input_removed: false,
            ext: std::collections::BTreeMap::new(),
            collections: Vec::new(),
            rounds: Vec::new(),
            matches: Vec::new(),
        }
    }

    /// The record of a recording and of a clip called `id`.
    fn kinds(paths: &AppPaths, id: ClipId) -> [PathBuf; 2] {
        [paths.recording_state_file(id), paths.clip_state_file(id)]
    }

    /// A whole video `<id>.mp4` in `folder` without a sidecar, on record in `file`.
    fn on_record_in(file: &Path, (folder, id): (&Path, u128)) -> PathBuf {
        let video = folder.join(format!("{id}.mp4"));
        bsp_media::test_support::write_clip(&video, &[], None);
        let sidecar = Sidecar { id: ClipId::from_u128(id), ..sidecar() };
        begin(file, &UnderWay { video_path: video.clone(), sidecar });
        video
    }

    #[test]
    fn a_finished_recording_or_a_missing_video_leaves_nothing_to_recover() {
        let (paths, root) = temp_paths("state");
        std::fs::create_dir_all(paths.clips_dir()).unwrap();
        let video = paths.clips_dir().join("gone.mp4");
        for file in kinds(&paths, sidecar().id) {
            begin(&file, &UnderWay { video_path: video.clone(), sidecar: sidecar() });
        }
        assert!(recover(&Catalogue::of(&paths)).is_empty(), "the video is not there");
        assert!(on_record(paths.local_dir()).unwrap().is_empty(), "the record goes either way");
        assert!(recover(&Catalogue::of(&paths)).is_empty(), "no record");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Regression (30 December): the recorder started before the drive of the clips was there. The
    /// record went although the video still lay on it, and nobody made a clip of it any more.
    #[test]
    fn a_record_stays_while_the_folder_of_its_video_cannot_be_reached() {
        let (paths, root) = temp_paths("state-away");
        let (clips, away) = (paths.clips_dir().to_owned(), root.join("away"));
        std::fs::create_dir_all(&clips).unwrap();
        for (file, id) in kinds(&paths, ClipId::from_u128(1)).iter().zip(1..) {
            let video = on_record_in(file, (&clips, id));
            std::fs::rename(&clips, &away).unwrap();
            assert!(recover(&Catalogue::of(&paths)).is_empty(), "{}", file.display());
            assert!(file.exists(), "{}", file.display());
            std::fs::rename(&away, &clips).unwrap();
            let entry = recover(&Catalogue::of(&paths)).remove(0).unwrap();
            assert_eq!((entry.id.as_u128(), entry.video_path), (id, video));
            assert!(!file.exists(), "{}", file.display());
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Regression (31 December): the next recording or clip wrote its record over one that waited for its
    /// drive, or for the next start after a save that failed.
    #[test]
    fn a_record_that_waits_outlives_the_ones_that_come_after_it() {
        let (paths, root) = temp_paths("state-next");
        std::fs::create_dir_all(paths.clips_dir()).unwrap();
        let ids = [1, 2].map(ClipId::from_u128);
        let [waits, next] = ids.map(|id| kinds(&paths, id));
        for (waits, next) in waits.iter().zip(&next) {
            let video = on_record_in(waits, (paths.clips_dir(), 1));
            on_record_in(next, (paths.clips_dir(), 2));
            over(next);
            let entry = recover(&Catalogue::of(&paths)).remove(0).unwrap();
            assert_eq!(entry.video_path, video);
            std::fs::remove_file(entry.sidecar_path).unwrap();
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Regression (31 December): at a start on a busy PC the library's catalogue was held for longer than a
    /// look waits. The video kept its hidden name, its record went, and the clip was lost. The same came
    /// of a video that a scanner had open just then.
    #[test]
    fn a_record_goes_only_when_somebody_knows_of_its_video() {
        let (paths, root) = temp_paths("state-held");
        let clips = paths.clips_dir();
        std::fs::create_dir_all(clips).unwrap();
        // It does not open: another way to a look that does not come to its end.
        std::fs::create_dir(paths.catalogue_file()).unwrap();
        for (file, id) in kinds(&paths, ClipId::from_u128(1)).iter().zip(1..) {
            for (hidden, others_may) in [(true, FILE_SHARE_READ), (false, 0)] {
                let video = on_record_in(file, (clips, id));
                let lies_at = if hidden {
                    clips.join(format!(".{id}.mp4.4711-0.part"))
                } else {
                    video.clone()
                };
                std::fs::rename(&video, &lies_at).unwrap();
                let mut scanner = std::fs::OpenOptions::new();
                let scanner = scanner.read(true).share_mode(others_may).open(&lies_at).unwrap();
                let told = recover(&Catalogue::of(&paths));
                assert!(told.iter().all(Result::is_err), "{hidden}: {told:?}");
                assert!(file.exists() && lies_at.exists(), "{hidden}");
                drop(scanner);
                let entry = recover(&Catalogue::of(&paths)).remove(0).unwrap();
                assert_eq!((entry.id.as_u128(), &entry.video_path), (id, &video));
                assert!(!file.exists() && video.exists(), "{hidden}");
                std::fs::remove_file(entry.sidecar_path).unwrap();
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_recording_cut_by_a_crash_gets_its_sidecar_from_its_own_content() {
        use bsp_media::{Durability, FragmentWriter, Sample};
        use bsp_model::clip::AudioTrackKind;

        use crate::clips::timeline::tests::{audio_spec, video_spec};

        let (paths, root) = temp_paths("crash");
        std::fs::create_dir_all(paths.clips_dir()).unwrap();
        let video = paths.clips_dir().join("cut.mp4");
        let specs = [video_spec(60), audio_spec(AudioTrackKind::Game)];
        let mut writer =
            FragmentWriter::create(&video, &specs, Durability::ProcessCrash, None).unwrap();
        // Three 1 s GOPs at 60 fps; the third fragment is still open when the "crash" comes.
        for frame in 0..180_i64 {
            let sample = Sample {
                data: &[0x32, 0x02, 0x10, 0x00],
                pts: frame * 1_500,
                duration: 1_500,
                keyframe: frame % 60 == 0,
            };
            writer.push(0, sample).unwrap();
            if frame % 4 == 0 {
                let audio = Sample {
                    data: &[0x21; 50],
                    pts: frame / 4 * 3_200,
                    duration: 1_024,
                    keyframe: true,
                };
                writer.push(1, audio).unwrap();
            }
        }
        drop(writer);
        let began = Some(WallTime::from_unix_millis(1_750_000_000_250));
        let sidecar = Sidecar { began, ..sidecar() };
        // As up to 0.7.3: the crash may have been one of that version.
        let file = paths.local_dir().join("recording-state.json");
        begin(&file, &UnderWay { video_path: video.clone(), sidecar });
        let entry = recover(&Catalogue::of(&paths)).remove(0).unwrap();
        assert_eq!((entry.video_path, entry.sidecar.began), (video.clone(), began));
        assert_eq!(entry.sidecar.kind, ClipKind::Recording);
        assert_eq!(entry.sidecar.game, GameId::new("cs2"));
        assert_eq!(entry.sidecar.duration, TimeSpan::from_secs(2), "the two whole fragments");
        assert_eq!(entry.sidecar.audio.len(), 1);
        assert!(video.with_extension("json").exists());
        assert!(!file.exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    /// The input track of a recording a crash cut stays beside the recovered video and
    /// reads up to the last chunk the writer got out.
    #[test]
    fn a_recovered_recording_keeps_its_input_track_up_to_the_last_whole_chunk() {
        use std::io::Write;

        use bsp_input::synthetic;
        use bsp_media::{Durability, FragmentWriter, Sample};

        use crate::clips::input::tests::{log, logged, read_beside};
        use crate::clips::timeline::tests::video_spec;
        use crate::recording::input::InputFile;

        let (paths, root) = temp_paths("crash-input");
        std::fs::create_dir_all(paths.clips_dir()).unwrap();
        let video = paths.clips_dir().join("cut.mp4");
        let (mut log_writer, reader) = log();
        synthetic::feed(&mut log_writer, 0, 20_000, 9);
        let mut writer =
            FragmentWriter::create(&video, &[video_spec(60)], Durability::ProcessCrash, None)
                .unwrap();
        // Six 1 s GOPs from 8 s after the log began; the "crash" comes inside the sixth.
        let first = synthetic::at(8_000);
        let mut input = InputFile::create(reader.clone(), &video, first).unwrap().unwrap();
        for frame in 0..330_i64 {
            let keyframe = frame % 60 == 0;
            let sample = Sample {
                data: &[0x32, 0x02, 0x10, 0x00],
                pts: frame * 1_500,
                duration: 1_500,
                keyframe,
            };
            writer.push(0, sample).unwrap();
            if keyframe {
                input.follow(first + TimeSpan::from_secs(frame / 60)).unwrap();
            }
        }
        drop((writer, input));
        // The crash came while a chunk was on its way out: half of one follows the whole ones.
        let track_path = bsp_store::library::input::input_path(&video);
        let whole_chunks = std::fs::metadata(&track_path).unwrap().len();
        let mut file = std::fs::OpenOptions::new().append(true).open(&track_path).unwrap();
        file.write_all(&[0x10, 0x27, 0, 0, 200, 0, 0, 0, 0, 0, 0, 0, 0, 0]).unwrap();
        drop(file);
        let record = UnderWay { video_path: video.clone(), sidecar: sidecar() };
        begin(&paths.recording_state_file(record.sidecar.id), &record);

        let entry = recover(&Catalogue::of(&paths)).remove(0).unwrap();
        assert_eq!(entry.video_path, video);
        assert_eq!(std::fs::metadata(&track_path).unwrap().len(), whole_chunks + 14);
        let (_, track) = read_beside(&entry.video_path);
        // The last keyframe came at 13 s of the log; the input up to 2 s before it is settled.
        let zero = synthetic::at(3_000);
        let settled = logged(&reader, zero, zero, synthetic::at(11_000));
        assert!(settled.mouse.len() > 6_000, "the feed moved");
        assert_eq!((&track.mouse, &track.keys), (&settled.mouse, &settled.keys));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_unreadable_video_is_reported_and_the_state_cleared() {
        let (paths, root) = temp_paths("probe");
        std::fs::create_dir_all(paths.clips_dir()).unwrap();
        let video = paths.clips_dir().join("cut.mp4");
        std::fs::write(&video, b"not an mp4").unwrap();
        let record = UnderWay { video_path: video, sidecar: sidecar() };
        begin(&paths.recording_state_file(record.sidecar.id), &record);
        assert!(recover(&Catalogue::of(&paths)).remove(0).is_err());
        assert_eq!(on_record(paths.local_dir()).unwrap(), [] as [PathBuf; 0]);
        std::fs::remove_dir_all(root).unwrap();
    }
}
