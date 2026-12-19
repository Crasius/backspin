//! The check of a clip after its write: the disk thread reads the new file back with
//! `bsp_media::probe` and wants a video track with frames, no torn tail, and a presented duration
//! within [`DURATION_TOLERANCE`] of the duration the writer reports for the cut.
//!
//! - **A failed check keeps the file.** The disk thread writes no sidecar for it, so the library
//!   does not list it, and the save fails with the flaw and the file's path (`CommandFailed`,
//!   which the app and the tray show, `crate::control`'s clips module). Nothing deletes the
//!   user's file: what survived of the moment may still play.
//! - **Cost.** The probe reads the index (`moov` and its sample tables), never a sample, so a
//!   check costs one open and a few KB however long the clip is.
//! - **The tolerance is our own.** The writer and the reader convert the edit lists between the
//!   movie's and the tracks' timescales, which moves a duration by far less than a millisecond;
//!   a write cut short loses at least its last sample, which the reader reports as a torn tail,
//!   and in practice whole seconds. 100 ms sits far above the first and far below the second.

use std::fmt;
use std::path::Path;

use bsp_model::time::TimeSpan;

/// How far the duration read back may lie from the written one (module doc, our own).
pub(crate) const DURATION_TOLERANCE: TimeSpan = TimeSpan::from_millis(100);

/// Why a written clip failed its check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Flaw {
    /// The file cannot be opened or its index cannot be read.
    Unreadable(String),
    /// No video track, or one without a presented frame.
    NoVideo,
    /// The file ends inside its samples: the write was cut short.
    TornTail,
    /// The presented duration differs from the written one by more than the tolerance.
    Duration { found: TimeSpan, written: TimeSpan },
}

impl fmt::Display for Flaw {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(error) => write!(f, "it cannot be read back ({error})"),
            Self::NoVideo => f.write_str("it holds no video"),
            Self::TornTail => f.write_str("it ends early, its last frames are missing"),
            Self::Duration { found, written } => {
                write!(f, "it plays {found} instead of {written}")
            }
        }
    }
}

/// Reads the clip at `path` back and checks it against the duration the writer reported
/// (module doc).
pub(crate) fn check(path: &Path, written: TimeSpan) -> Result<(), Flaw> {
    let probe = bsp_media::probe(path).map_err(|error| Flaw::Unreadable(error.to_string()))?;
    if probe.video.is_none() || probe.frames == 0 {
        return Err(Flaw::NoVideo);
    }
    if probe.truncated {
        return Err(Flaw::TornTail);
    }
    if (probe.duration - written).abs() > DURATION_TOLERANCE {
        return Err(Flaw::Duration { found: probe.duration, written });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs::{self, OpenOptions};
    use std::path::PathBuf;

    use bsp_media::{ClipTrack, ClipWriter, Sample};

    use super::*;
    use crate::clips::timeline::tests::video_spec;

    /// A temp folder of the test's own, removed at its end.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("bsp-engine-check-{}-{name}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            // A file a failed test left open keeps the folder; the next run uses its own name.
            let _left_behind = fs::remove_dir_all(&self.0);
        }
    }

    /// 4 s of 60 fps video, a keyframe every second, as the disk thread writes a clip; returns
    /// the duration the writer reports.
    fn write_clip(path: &Path) -> TimeSpan {
        let spec = video_spec(60);
        let frame = spec.as_video().unwrap().frame_duration();
        let data = [7_u8; 4_096];
        let samples: Vec<Sample<'_>> = (0..240_u32)
            .map(|n| Sample {
                data: &data,
                pts: i64::from(n * frame),
                duration: frame,
                keyframe: n % 60 == 0,
            })
            .collect();
        let tracks = [ClipTrack { spec: &spec, samples: &samples }];
        ClipWriter { tracks: &tracks, window: None, created: None }.write(path).unwrap().duration
    }

    #[test]
    fn a_clip_cut_short_after_its_write_fails_its_check_and_stays_on_disk() {
        let folder = Folder::new("cut");
        let path = folder.0.join("clip.mp4");
        let written = write_clip(&path);
        assert_eq!(written, TimeSpan::from_secs(4));
        assert_eq!(check(&path, written), Ok(()), "a whole clip passes");
        let len = fs::metadata(&path).unwrap().len();
        OpenOptions::new().write(true).open(&path).unwrap().set_len(len * 6 / 10).unwrap();
        assert_eq!(check(&path, written), Err(Flaw::TornTail));
        assert!(path.is_file(), "the check never deletes the user's file");
        fs::write(&path, b"not an mp4").unwrap();
        assert!(matches!(check(&path, written), Err(Flaw::Unreadable(_))));
    }

    #[test]
    fn the_duration_read_back_may_differ_by_the_tolerance_and_no_more() {
        let folder = Folder::new("duration");
        let path = folder.0.join("clip.mp4");
        let written = write_clip(&path);
        let at_edge = written + DURATION_TOLERANCE;
        assert_eq!(check(&path, at_edge), Ok(()));
        let beyond = at_edge + TimeSpan::from_hns(1);
        assert_eq!(check(&path, beyond), Err(Flaw::Duration { found: written, written: beyond }));
        assert_eq!(
            Flaw::Duration { found: written, written: TimeSpan::from_secs(30) }.to_string(),
            "it plays 0:04 instead of 0:30"
        );
    }
}
