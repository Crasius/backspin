//! What is being written, so a crash leaves a record of what to finish: the running recording
//! (`recording-state.json`, bsp-store's `recording_state_file`, PL-08) and the clip the disk thread is
//! at (`clip-state.json`, its `clip_state_file`).
//!
//! - **Write.** The recording writer writes its record (atomically) once the file exists, with the
//!   sidecar drafted for it, and removes it after the sidecar is written, unless it is by then
//!   the record of a recording that began since ([`over`]). The disk thread does the same with a
//!   clip, before the file exists: it has another name until it is whole. A clip whose program lives
//!   and could not save it keeps its record until the next one is written.
//! - **Recovery.** At the start of the program's first engine the disk thread reads both; later
//!   what is on record may still be written. A video whose sidecar is missing was cut by a crash:
//!   a recording's fragmented MP4 is playable to the last whole fragment, so `bsp_media::probe`
//!   gives its duration, video and audio tracks, and the drafted sidecar with those values becomes
//!   its sidecar. Markers of a recovered recording are lost (they lived in the crashed process); a
//!   clip's are in its draft. Its input track `<stem>.bspinput` (`recording::input`) lies beside
//!   the video under the same stem and needs nothing: it stays where it is, and its readers
//!   take it up to its last whole chunk. Then the record goes. It stays while the video's folder
//!   cannot be reached: the recorder starts with Windows, maybe before a drive or a share is there.
//! - **A clip's video without its name.** Whoever looks at the clip folders deletes a half one and gives
//!   a whole one its name (`bsp_store::library`), so a look comes first when the video is not there.

use std::io;
use std::path::{Path, PathBuf};

use bsp_model::clip::Sidecar;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::{self, ClipEntry};
use bsp_store::{atomic, json_file};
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

/// The video `video` has its sidecar, or is to have none: its record goes from `file` (module doc, Write).
pub(crate) fn over(file: &Path, video: &Path) {
    let held = json_file::load_json::<Option<UnderWay>>(file);
    if held.value.is_none_or(|own| own.video_path == video) {
        clear(file);
    }
}

fn clear(file: &Path) {
    match std::fs::remove_file(file) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            tracing::warn!("{} not removed: {error}", file.display());
        }
        _ => {}
    }
}

/// Finishes the recording and the clip that a crash left behind (module doc).
pub(crate) fn recover(library: &Catalogue) -> Vec<Result<ClipEntry, String>> {
    let paths = library.paths();
    let files = [paths.recording_state_file(), paths.clip_state_file()];
    files.iter().filter_map(|file| recover_one(library, file)).collect()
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
    if !video_path.exists() {
        library.look();
    }
    let is_left = video_path.exists() && !video_path.with_extension("json").exists();
    let result = is_left.then(|| finish_from_probe(library, &video_path, sidecar));
    clear(file);
    result
}

/// The sidecar of `video` from its own content and the `draft` written at its start.
pub(crate) fn finish_from_probe(
    library: &Catalogue,
    video: &Path,
    mut draft: Sidecar,
) -> Result<ClipEntry, String> {
    let probe = bsp_media::probe(video).map_err(|e| e.to_string())?;
    draft.duration = probe.duration;
    if let Some(info) = probe.video {
        draft.video = info;
    }
    draft.audio = probe.audio;
    library::write_new(library, &draft, video).map_err(|e| e.to_string())
}

#[cfg(test)]
pub(crate) mod tests {
    use bsp_model::clip::{ClipKind, SIDECAR_VERSION, VideoCodec, VideoInfo};
    use bsp_model::game::GameId;
    use bsp_model::ids::ClipId;
    use bsp_model::time::{TimeSpan, WallTime};
    use bsp_model::units::{Bitrate, FrameRate};
    use bsp_store::AppPaths;

    use super::*;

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

    #[test]
    fn a_finished_recording_or_a_missing_video_leaves_nothing_to_recover() {
        let (paths, root) = temp_paths("state");
        std::fs::create_dir_all(paths.clips_dir()).unwrap();
        let video = paths.clips_dir().join("gone.mp4");
        for file in [paths.recording_state_file(), paths.clip_state_file()] {
            begin(&file, &UnderWay { video_path: video.clone(), sidecar: sidecar() });
        }
        assert!(recover(&Catalogue::of(&paths)).is_empty(), "the video is not there");
        assert!(!paths.recording_state_file().exists(), "the record goes either way");
        assert!(!paths.clip_state_file().exists());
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
        for (file, id) in [paths.recording_state_file(), paths.clip_state_file()].iter().zip(1..) {
            let video = clips.join(format!("{id}.mp4"));
            bsp_media::test_support::write_clip(&video, &[], None);
            let sidecar = Sidecar { id: ClipId::from_u128(id), ..sidecar() };
            begin(file, &UnderWay { video_path: video.clone(), sidecar });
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

    /// A recording's sidecar may wait while the next one runs: the record is the next one's then.
    #[test]
    fn a_finished_recording_takes_only_its_own_record_away() {
        let (paths, root) = temp_paths("state-own");
        let (one, next) = (paths.clips_dir().join("one.mp4"), paths.clips_dir().join("next.mp4"));
        let file = paths.recording_state_file();
        begin(&file, &UnderWay { video_path: next.clone(), sidecar: sidecar() });
        over(&file, &one);
        assert!(file.exists(), "the one that runs");
        over(&file, &next);
        assert!(!file.exists());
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
        begin(&paths.recording_state_file(), &UnderWay { video_path: video.clone(), sidecar });
        let entry = recover(&Catalogue::of(&paths)).remove(0).unwrap();
        assert_eq!((entry.video_path, entry.sidecar.began), (video.clone(), began));
        assert_eq!(entry.sidecar.kind, ClipKind::Recording);
        assert_eq!(entry.sidecar.game, GameId::new("cs2"));
        assert_eq!(entry.sidecar.duration, TimeSpan::from_secs(2), "the two whole fragments");
        assert_eq!(entry.sidecar.audio.len(), 1);
        assert!(video.with_extension("json").exists());
        assert!(!paths.recording_state_file().exists());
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
        begin(&paths.recording_state_file(), &record);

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
        begin(&paths.recording_state_file(), &record);
        assert!(recover(&Catalogue::of(&paths)).remove(0).is_err());
        assert!(!paths.recording_state_file().exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}
