//! Synthetic clips for the walkthroughs have a real sidecar in the game's folder, grey thumbnails
//! and a few bytes of "video" or a sparse file of a given size. A clip the editor opens is a real
//! 3 s MP4 (320x180, 30 fps, no sound, `bsp_media::test_support`). The library's shots give a clip
//! a set title, length, moments, tags and size (`shots_walkthrough`).

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bsp_media::RgbaImage;
use bsp_media::test_support;
use bsp_model::clip::{
    ClipKind, ClipMarker, Films, SIDECAR_VERSION, Sidecar, VideoCodec, VideoInfo,
};
use bsp_model::event::{Confidence, EventSource};
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, WallTime};
use bsp_model::units::{Bitrate, FrameRate};
use bsp_store::AppPaths;
use bsp_store::library::catalogue::Catalogue;
use bsp_store::library::picture::Moment;
use bsp_store::library::{self, ClipEntry};
use ui_library::PictureSource;

/// 2026-11-06 21:30 UTC, the newest clip; "now" is ten minutes later, and the app runs at UTC.
pub const NEWEST_MS: i64 = 1_794_000_600_000;
pub const NOW_MS: i64 = NEWEST_MS + 600_000;
/// The bytes of every synthetic video.
pub const VIDEO: &[u8] = b"not a real video";

/// One synthetic clip: "Round {id}", a manual Counter-Strike 2 clip `id` times ten minutes
/// before the newest moment.
#[derive(Clone, Debug)]
pub struct Clip {
    pub id: u128,
    pub game: &'static str,
    pub game_name: String,
    pub kind: ClipKind,
    pub minutes_ago: i64,
    pub favourite: bool,
    /// The fixture's real video instead of a few bytes.
    pub is_real: bool,
    /// The title, "Round {id}" when none is given.
    pub title: Option<String>,
    /// The length in seconds, 45 when none is given.
    pub seconds: Option<i64>,
    /// The markers: each kind's id, the value its marker carries (a streak's count, else 0) and
    /// its second into the clip.
    pub moments: Vec<(&'static str, u32, i64)>,
    pub tags: Vec<String>,
    /// The video's size on disk: a sparse file of this many bytes instead of a few.
    pub bytes: Option<u64>,
}

impl Clip {
    pub fn new(id: u128) -> Self {
        Self {
            id,
            game: "cs2",
            game_name: "Counter-Strike 2".to_owned(),
            kind: ClipKind::Manual,
            minutes_ago: i64::try_from(id).unwrap() * 10,
            favourite: false,
            is_real: false,
            title: None,
            seconds: None,
            moments: Vec::new(),
            tags: Vec::new(),
            bytes: None,
        }
    }

    pub fn titled(mut self, title: &str) -> Self {
        self.title = Some(title.to_owned());
        self
    }

    pub fn lasting(mut self, seconds: i64) -> Self {
        self.seconds = Some(seconds);
        self
    }

    /// With a marker of the kind `kind` at each of `seconds` into the clip.
    pub fn moments(mut self, kind: &'static str, seconds: &[i64]) -> Self {
        self.moments.extend(seconds.iter().map(|&at| (kind, 0, at)));
        self
    }

    /// With a marker of the streak `kind` that counts `value`, `second` into the clip.
    pub fn counted(mut self, kind: &'static str, value: u32, second: i64) -> Self {
        self.moments.push((kind, value, second));
        self
    }

    pub fn tagged(mut self, tags: &[&str]) -> Self {
        self.tags = tags.iter().map(|&tag| tag.to_owned()).collect();
        self
    }

    /// A video of `bytes` on disk (sparse, nothing is written).
    pub fn sized(mut self, bytes: u64) -> Self {
        self.bytes = Some(bytes);
        self
    }

    pub fn kind(mut self, kind: ClipKind) -> Self {
        self.kind = kind;
        self
    }

    /// Of a game with this id and name.
    pub fn of(mut self, game: &'static str, name: &str) -> Self {
        self.game = game;
        name.clone_into(&mut self.game_name);
        self
    }

    pub fn days_ago(mut self, days: i64) -> Self {
        self.minutes_ago = days * 24 * 60;
        self
    }

    /// `minutes_ago` before the newest moment; negative is after it.
    pub fn at(mut self, minutes_ago: i64) -> Self {
        self.minutes_ago = minutes_ago;
        self
    }

    pub fn favourite(mut self) -> Self {
        self.favourite = true;
        self
    }

    /// A real video the editor can play and trim.
    pub fn real(mut self) -> Self {
        self.is_real = true;
        self
    }

    /// Its video and sidecar in the game's folder.
    pub fn write(&self, paths: &AppPaths) -> ClipEntry {
        library::write_new(&Catalogue::of(paths), &self.sidecar(), &self.video(paths, None))
            .unwrap()
    }

    /// Prepare a fixture before the app starts. No reader can see a partial file here.
    /// Clips that arrive while the app runs still go through the store's atomic writer.
    pub fn seed(
        &self,
        paths: &AppPaths,
        fixture: Option<&Path>,
        setup: impl FnOnce(&mut Sidecar),
    ) -> (PathBuf, Sidecar) {
        let video = self.video(paths, fixture);
        let mut sidecar = self.sidecar();
        setup(&mut sidecar);
        let path = video.with_extension("json");
        let mut file = fs::File::create_new(path).unwrap();
        file.write_all(&serde_json::to_vec_pretty(&sidecar).unwrap()).unwrap();
        (video, sidecar)
    }

    fn video(&self, paths: &AppPaths, fixture: Option<&Path>) -> PathBuf {
        let folder = paths.clips_dir().join(self.game);
        fs::create_dir_all(&folder).unwrap();
        let video = folder.join(format!("{} clip {}.mp4", self.game, self.id));
        if self.is_real {
            if let Some(first) = fixture {
                fs::copy(first, &video).unwrap();
            } else {
                test_support::write_clip(&video, &[], None);
            }
        } else {
            let mut file = fs::File::create(&video).unwrap();
            file.write_all(VIDEO).unwrap();
            if let Some(bytes) = self.bytes {
                file.set_len(bytes).unwrap();
            }
        }
        video
    }

    fn sidecar(&self) -> Sidecar {
        let (duration, video) = if self.is_real {
            let video = VideoInfo {
                codec: VideoCodec::Av1,
                width: 320,
                height: 180,
                frame_rate: FrameRate::fps(test_support::FPS),
                bitrate: Bitrate::from_mbps(1),
                hdr: false,
            };
            (TimeSpan::from_secs(3), video)
        } else {
            let video = VideoInfo {
                codec: VideoCodec::Av1,
                width: 1920,
                height: 1080,
                frame_rate: FrameRate::fps(60),
                bitrate: Bitrate::from_mbps(50),
                hdr: false,
            };
            (TimeSpan::from_secs(self.seconds.unwrap_or(45)), video)
        };
        let markers = self
            .moments
            .iter()
            .map(|&(kind, value, at)| ClipMarker {
                kind: kind.to_owned(),
                value,
                lead: TimeSpan::ZERO,
                at: TimeSpan::from_secs(at),
                source: EventSource::GameApi,
                confidence: Confidence::CERTAIN,
                label: None,
            })
            .collect();
        let mut sidecar = Sidecar {
            overlay: None,
            films: Films::default(),
            version: SIDECAR_VERSION,
            id: ClipId::from_u128(self.id),
            game: GameId::new(self.game),
            game_name: self.game_name.clone(),
            kind: self.kind,
            created: WallTime::from_unix_millis(NEWEST_MS - self.minutes_ago * 60_000),
            began: None,
            duration,
            video,
            audio: Vec::new(),
            markers: Vec::new(),
            kinds: Vec::new(),
            title: Some(self.title.clone().unwrap_or_else(|| format!("Round {}", self.id))),
            favourite: self.favourite,
            trim: None,
            labels: Vec::new(),
            source_clip: None,
            facets: Vec::new(),
            copies: Vec::new(),
            brought_back: false,
            moved_from: Vec::new(),
            input_removed: false,
            ext: std::collections::BTreeMap::new(),
            collections: Vec::new(),
            rounds: Vec::new(),
            matches: Vec::new(),
            tags: self.tags.clone(),
        };
        // Described as a clip from before its own kinds reads them (`bsp_model::clip::kinds`).
        sidecar.keep_markers(markers);
        sidecar
    }
}

/// Clips `ids` of Counter-Strike 2, ten minutes apart.
pub fn rounds(ids: impl IntoIterator<Item = u128>) -> Vec<Clip> {
    ids.into_iter().map(Clip::new).collect()
}

/// A grey picture of the asked width, as the decoder gives one.
pub fn plain_pictures() -> PictureSource {
    Arc::new(|_video: &Path, _moment: Moment, width: u32| {
        let height = (width * 9 / 16).max(1);
        let bytes = usize::try_from(width * height * 4).unwrap();
        Ok(RgbaImage { width, height, pixels: vec![96; bytes] })
    })
}
