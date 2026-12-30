//! Temp folders and synthetic clips for this crate's tests, removed when the test ends (rule
//! `testing`, RS-TEST-06).

use std::cell::RefCell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::sync::atomic::{AtomicU32, Ordering};

use tracing_subscriber::fmt::MakeWriter;

use bsp_model::addon::AddonId;
use bsp_model::clip::kinds::{label_of, mark_of};
use bsp_model::clip::overlay::Place;
use bsp_model::clip::overlay::films::{Entry, Film, FilmId, Source};
use bsp_model::clip::{
    ClipCopy, ClipKind, ClipMarker, Films, SIDECAR_VERSION, Sidecar, VideoCodec, VideoInfo,
};
use bsp_model::event::{Confidence, EventSource, Mark};
use bsp_model::game::GameId;
use bsp_model::ids::ClipId;
use bsp_model::time::{TimeSpan, WallTime};
use bsp_model::units::{Bitrate, ByteSize, FrameRate};

use crate::AppPaths;
use crate::library::ClipEntry;

/// A sidecar of `kind` for `game`, created `created_ms` after the epoch.
pub(crate) fn sidecar(id: u128, game: &str, kind: ClipKind, created_ms: i64) -> Sidecar {
    Sidecar {
        overlay: None,
        films: Films::default(),
        version: SIDECAR_VERSION,
        id: ClipId::from_u128(id),
        game: GameId::new(game),
        game_name: format!("Game {game}"),
        kind,
        created: WallTime::from_unix_millis(created_ms),
        began: None,
        duration: TimeSpan::from_secs(30),
        video: VideoInfo {
            codec: VideoCodec::Av1,
            width: 1920,
            height: 1080,
            frame_rate: FrameRate::fps(60),
            bitrate: Bitrate::from_mbps(50),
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
        input_removed: false,
        ext: std::collections::BTreeMap::new(),
        collections: Vec::new(),
        rounds: Vec::new(),
        matches: Vec::new(),
    }
}

/// The pictures `ids` over a clip, as its sidecar names them.
pub(crate) fn films(ids: &[FilmId]) -> Films {
    let film = |id: &FilmId| {
        Entry::Film(Box::new(Film {
            id: *id,
            of: "beside/picture".to_owned(),
            title: "Logo".to_owned(),
            on: true,
            round: 0,
            place: Place { x: 8_600, y: 1_700, height: 2_200 },
            size: [512, 256],
            shown: None,
            source: Source::Picture {},
        }))
    };
    Films { all: ids.iter().map(film).collect(), order: Vec::new() }
}

/// A marker of the kind `kind` at `secs`, from a game's API.
pub(crate) fn marker(kind: &str, secs: i64) -> ClipMarker {
    ClipMarker {
        kind: kind.to_owned(),
        value: 0,
        lead: TimeSpan::ZERO,
        at: TimeSpan::from_secs(secs),
        source: EventSource::GameApi,
        confidence: Confidence::CERTAIN,
        label: None,
    }
}

/// The text of the sidecar fixture `name` (`tests/fixtures/`).
pub(crate) fn fixture_text(name: &str) -> String {
    let dir = std::env::var_os("CARGO_MANIFEST_DIR").unwrap();
    fs::read_to_string(Path::new(&dir).join("tests").join("fixtures").join(name)).unwrap()
}

/// The sidecar fixture `name` as the clip `clip` in the Counter-Strike 2 folder, beside a video
/// of four bytes: its sidecar's path.
pub(crate) fn place_fixture(paths: &AppPaths, name: &str) -> PathBuf {
    let dir = paths.game_dir(&GameId::new("cs2")).unwrap();
    fs::write(dir.join("clip.mp4"), b"abcd").unwrap();
    let sidecar_path = dir.join("clip.json");
    fs::write(&sidecar_path, fixture_text(name)).unwrap();
    sidecar_path
}

/// What a clip shows of its events: the title they give it and, per marker, its words and its
/// mark.
pub(crate) fn shown(sidecar: &Sidecar) -> (Option<String>, Vec<(String, Mark)>) {
    let marks = sidecar.markers.iter();
    let marks = marks.map(|m| (label_of(&sidecar.kinds, m), mark_of(&sidecar.kinds, &m.kind)));
    (sidecar.event_title(), marks.collect())
}

/// A copy of the add-on `cloud-s3` on its target `r2` of the entry's video as it is now,
/// `standing` for it or not.
pub(crate) fn copy_of(entry: &ClipEntry, standing: bool) -> ClipCopy {
    ClipCopy {
        addon: AddonId::cloud_s3(),
        label: "R2".to_owned(),
        target: "r2".to_owned(),
        size: entry.size,
        file_modified: entry.modified,
        recorded: entry.modified,
        stands_for_video: standing,
        plays: standing,
        detail: serde_json::json!({
            "object": format!("backspin/{}/{}.mp4", entry.sidecar.game.as_str(), entry.id)
        }),
    }
}

/// An entry without files, for the pure functions.
pub(crate) fn entry(sidecar: Sidecar, size: ByteSize) -> ClipEntry {
    let stem = format!("{}", sidecar.id);
    ClipEntry {
        id: sidecar.id,
        video_path: PathBuf::from(format!(r"C:\clips\{stem}.mp4")),
        sidecar_path: PathBuf::from(format!(r"C:\clips\{stem}.json")),
        modified: sidecar.created,
        size,
        sidecar,
    }
}

/// Writes a clip pair (`video` bytes and the sidecar) into its game folder as `<stem>.mp4/.json`.
pub(crate) fn write_clip(paths: &AppPaths, stem: &str, sidecar: &Sidecar, video: &[u8]) -> PathBuf {
    let dir = paths.game_dir(&sidecar.game).unwrap();
    let video_path = dir.join(format!("{stem}.mp4"));
    fs::write(&video_path, video).unwrap();
    fs::write(dir.join(format!("{stem}.json")), serde_json::to_vec(sidecar).unwrap()).unwrap();
    video_path
}

thread_local! {
    /// What the test subscriber formatted on this thread since [`captured_log`] last took it.
    static LOG: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Writes each formatted line to the calling thread's [`LOG`], so parallel tests do not mix.
#[derive(Clone, Copy)]
struct ThreadLog;

impl io::Write for ThreadLog {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        LOG.with_borrow_mut(|log| log.extend_from_slice(buf));
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl MakeWriter<'_> for ThreadLog {
    type Writer = Self;

    fn make_writer(&self) -> Self {
        *self
    }
}

/// The log lines (`LEVEL message`) that `run` writes through `tracing`, on this thread. The
/// subscriber is global and installed once: a scoped one races the callsites' cached interest
/// when parallel tests hit the same callsite without any subscriber.
pub(crate) fn captured_log(run: impl FnOnce()) -> Vec<String> {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| {
        let subscriber = tracing_subscriber::fmt()
            .with_writer(ThreadLog)
            .with_ansi(false)
            .without_time()
            .with_target(false)
            .finish();
        tracing::subscriber::set_global_default(subscriber)
            .expect("no other test of this crate installs a subscriber");
    });
    LOG.with_borrow_mut(Vec::clear);
    run();
    let text = LOG.with_borrow_mut(std::mem::take);
    String::from_utf8_lossy(&text).lines().map(|line| line.trim().to_owned()).collect()
}

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A fresh folder under the system temp folder.
pub(crate) struct Scratch {
    root: PathBuf,
}

impl Scratch {
    pub(crate) fn new(test: &str) -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("bsp-store-{test}-{}-{n}", std::process::id()));
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.root
    }

    /// Data folders inside the scratch folder.
    pub(crate) fn paths(&self) -> AppPaths {
        paths_in(&self.root)
    }
}

/// The data folders inside the scratch folder `root` of a test, for the process it starts.
pub(crate) fn paths_in(root: &Path) -> AppPaths {
    AppPaths::new(root.join("config"), root.join("local"), root.join("clips"))
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A file a failed test left open keeps the folder; the next run picks a new name.
        let _left_for_inspection = fs::remove_dir_all(&self.root);
    }
}
