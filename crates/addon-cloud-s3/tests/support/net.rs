//! What the checks against the local S3 server share (`e2e.rs`, `shipped.rs`): the server from
//! the environment, the add-on's settings for a target on it and a block's request on a data
//! pipe. Included by `#[path]`, so a test file without a server does not
//! carry it. Like the rest of the support, nothing here waits a time: the add-on runs on a
//! clock the test steps (`support`, module doc).

use std::fs::{File, OpenOptions};
use std::path::Path;

use bsp_addon::block::{BlockAnswer, BlockRequest};
use bsp_addon::message::{FromAddon, ToAddon};
use bsp_cloud::secret::S3Keys;
use bsp_cloud::settings::{CloudSettings, HandSet, LineMeasurement};
use bsp_cloud::target::s3::S3Target;
use bsp_cloud::target::{RemoteRef, Target as _};
use bsp_cloud::{CloudCopy, files};
use bsp_ipc::data;
use bsp_model::ids::ClipId;
use bsp_model::time::Timestamp;
use bsp_model::units::Bitrate;

use crate::support::{FakeApp, Rig, WALL, checked, place};

/// The local server (`e2e.rs`, The server).
pub struct Server {
    pub endpoint: String,
    pub access_key: String,
    pub secret_key: String,
    pub bucket: String,
}

impl Server {
    pub fn from_env() -> Self {
        let var = |name: &str| std::env::var(name).unwrap_or_default();
        let endpoint = var("BSP_S3_TEST_ENDPOINT");
        let loopback = ["http://127.0.0.1:", "http://[::1]:"];
        assert!(
            loopback.iter().any(|start| endpoint.starts_with(start)),
            "BSP_S3_TEST_ENDPOINT must be a loopback address; this check never connects past \
             this machine"
        );
        let (access_key, secret_key) =
            (var("BSP_S3_TEST_ACCESS_KEY"), var("BSP_S3_TEST_SECRET_KEY"));
        assert!(!access_key.is_empty() && !secret_key.is_empty(), "the test keys are not set");
        let bucket = std::env::var("BSP_S3_TEST_BUCKET").unwrap_or_else(|_| "backspin-e2e".into());
        Self { endpoint, access_key, secret_key, bucket }
    }

    /// The bucket's folder `prefix` as a target of the test's own.
    pub fn target(&self, prefix: &str, stores_crc64nvme: bool) -> S3Target {
        let keys = S3Keys::new(self.access_key.clone(), self.secret_key.clone());
        let keys = keys.expect("the test keys make a pair");
        S3Target::new(&place(&self.endpoint, &self.bucket, prefix), &keys, stores_crc64nvme)
            .expect("a loopback endpoint is a place the module connects to")
    }

    /// The interface that routes to the server: loopback's.
    pub fn interface(&self) -> u64 {
        let address = self.target("", false).address().expect("a loopback address");
        let sample = bsp_cloud::LineCounters::to(address).sample(Timestamp::from_hns(1));
        sample.expect("Windows reads the loopback interface's counters").interface
    }
}

/// The module on with the rig's target on the local server, without a rate limit.
pub fn cloud_on(rig: &Rig, server: &Server, prefix: &str) -> CloudSettings {
    let probe = server.target(prefix, false).check().expect(
        "the local server answers and holds the bucket (run bsp-cloud's own check first; it \
         makes the bucket)",
    );
    let place = place(&server.endpoint, &server.bucket, prefix);
    let mut cloud = rig.cloud(place, Some(checked(probe.stores_crc64nvme)));
    // The clock's second is a few real milliseconds long, and other tests and the test's own proxy
    // use this PC's loopback too: a line none of them makes busy, typed in as a user would. The
    // quiet-line rule has tests of its own.
    cloud.network.line = Some(Bitrate::from_mbps(4000));
    cloud.network.quiet_line = Bitrate::from_mbps(800);
    // Both are this test's own choice, and the line counts as tested: a speed test times a real
    // upload, which a clock the test steps cannot (`line_measure.rs` runs one on the real clock).
    cloud.network.by_hand = HandSet { rate_limit: true };
    cloud.network.measured = Some(LineMeasurement {
        at: WALL,
        interface: server.interface(),
        upload: Bitrate::from_mbps(100),
        download: Some(Bitrate::from_mbps(100)),
    });
    cloud
}

/// The clip at `video` has a verified copy of `len` bytes on `target`, with its sidecar
/// beside it, and its video is still on the disk. Removes the copy from the server.
pub fn copy_is_up(rig: &Rig, target: &S3Target, video: &Path, len: u64) {
    let copy =
        CloudCopy::on(&Rig::sidecar(video), &rig.target).expect("the copy is in the sidecar");
    assert!(copy.verified, "{copy:?}");
    assert_eq!(copy.size.as_bytes(), len);
    let stat = target.stat(&RemoteRef::of_copy(&copy)).expect("the video is on the server");
    assert_eq!((stat.size.as_bytes(), &stat.etag), (len, &copy.etag));
    let beside = RemoteRef::named(copy.sibling("json").expect("a video's name has a sibling"));
    assert!(target.stat(&beside).is_ok(), "the sidecar went up last");
    assert!(video.is_file(), "the target keeps: the video stays");
    target.delete(&RemoteRef::of_copy(&copy)).expect("the test's own object can be removed");
    target.delete(&beside).expect("the test's own object can be removed");
}

/// Blocks until the add-on said that the sidecar of `clip` changed.
pub fn changed(app: &FakeApp, clip: ClipId) {
    let clip = clip.to_string();
    app.message(|message| {
        matches!(message, FromAddon::ClipChanged { clip: changed } if changed == clip).then_some(())
    });
}

/// Asks for one block on `pipe`; the answer.
pub fn ask_block(
    mut pipe: &File,
    stream: u32,
    block: u64,
    into: &mut [u8],
) -> std::io::Result<BlockAnswer> {
    data::write_request(&mut pipe, BlockRequest { stream, track: 0, block })?;
    data::read_answer_into(&mut pipe, into)
}

/// Opens stream `stream` of `clip` on `app` and connects to its wanted and its read-ahead
/// pipe, after the block cache of `rig` was emptied, so every block is cold.
pub fn open_cold(rig: &Rig, app: &FakeApp, stream: u32, clip: &str) -> (File, File) {
    let cache = files::cache_dir(&rig.paths);
    if cache.exists() {
        std::fs::remove_dir_all(&cache).expect("the test's own cache folder can be removed");
    }
    app.send(&ToAddon::OpenStream { stream, clip: clip.to_owned(), near: false });
    let opened = app.message(|message| match message {
        FromAddon::Opened { stream: opened, tracks } if opened == stream => Some(Ok(tracks)),
        FromAddon::StreamFailed { sentence, .. } => Some(Err(sentence)),
        _ => None,
    });
    let tracks = opened.expect("the clip opens");
    let pipes = &tracks.first().expect("one track").pipes;
    let open = |name: &String| {
        OpenOptions::new().read(true).write(true).open(name).expect("the pipe is served")
    };
    (open(&pipes[0]), open(&pipes[1]))
}
