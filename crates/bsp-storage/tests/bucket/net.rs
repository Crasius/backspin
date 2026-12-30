//! What the checks against the local S3 server share (`e2e`, `line_measure`): the server from the
//! environment, what the add-on says of a target on it and a clip played from it. Nothing here waits a
//! time.

use std::path::Path;

use backspin_contract::storage::{Line, S3, Storage as Said};
use bsp_cloud::CloudCopy;
use bsp_cloud::secret::S3Keys;
use bsp_cloud::settings::{LineMeasurement, S3Target as Place};
use bsp_cloud::target::s3::S3Target;
use bsp_cloud::target::{RemoteRef, Target as _};
use bsp_ipc::storage::message::{FromStorage, ToStorage};
use bsp_model::ids::ClipId;
use bsp_model::units::Bitrate;
use bsp_storage::testing::read_start;

use crate::rig::{FakeApp, Rig, WALL, checked, loopback, place};

/// The local server (`e2e`, The server).
pub(crate) struct Server {
    pub(crate) endpoint: String,
    pub(crate) access_key: String,
    pub(crate) secret_key: String,
    pub(crate) bucket: String,
}

impl Server {
    pub(crate) fn from_env() -> Self {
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
    pub(crate) fn target(&self, prefix: &str, stores_crc64nvme: bool) -> S3Target {
        let keys = S3Keys::new(self.access_key.clone(), self.secret_key.clone());
        let keys = keys.expect("the test keys make a pair");
        let place = Place {
            endpoint: self.endpoint.clone(),
            bucket: self.bucket.clone(),
            prefix: prefix.to_owned(),
            ..Place::default()
        };
        S3Target::new(&place, &keys, stores_crc64nvme)
            .expect("a loopback endpoint is a place the module connects to")
    }

    /// The same as the add-on says it.
    pub(crate) fn place(&self, prefix: &str) -> S3 {
        place(&self.endpoint, &self.bucket, prefix)
    }
}

/// The rig's target on the local server, without a rate limit.
pub(crate) fn cloud_on(rig: &Rig, server: &Server, prefix: &str) -> Said {
    let probe = server.target(prefix, false).check().expect(
        "the local server answers and holds the bucket (run bsp-cloud's own check first; it \
         makes the bucket)",
    );
    // The line counts as tested: a speed test times a real upload, which a clock the test steps
    // cannot (`line_measure` runs one on the real clock).
    let measured =
        LineMeasurement { at: WALL, interface: loopback(), upload: Bitrate::from_mbps(100) };
    let check = checked(probe.stores_crc64nvme);
    let mut cloud = rig.cloud_measured(server.place(prefix), Some(check), Some(measured));
    // The clock's second is a few real milliseconds long, and other tests and the test's own proxy
    // use this PC's loopback too: a line none of them makes busy, typed in as a user would. The
    // quiet-line rule has tests of its own.
    cloud.line = Some(Line { speed: Some(Line::SPEED.1), ..Line::default() });
    cloud
}

/// The clip at `video` has a verified copy of `len` bytes on `target`, with its sidecar
/// beside it, and its video is still on the disk. Removes the copy from the server.
pub(crate) fn copy_is_up(rig: &Rig, target: &S3Target, video: &Path, len: u64) {
    let copy =
        CloudCopy::on(&Rig::sidecar(video), &rig.target).expect("the copy is in the sidecar");
    assert!(copy.verified, "{copy:?}");
    assert_eq!(copy.size.as_bytes(), len);
    let stat = target.stat(&RemoteRef::of_copy(&copy)).expect("the video is on the server");
    assert_eq!((stat.size.as_bytes(), &stat.etag), (len, &copy.etag));
    let beside = copy.stored("json").expect("the copy records its sidecar");
    let there = target.stat(&RemoteRef::named(beside.object.clone()));
    assert!(there.is_ok_and(|there| beside.stat.matches(&there)), "the sidecar went up last");
    assert!(video.is_file(), "the target keeps: the video stays");
    target.delete(&copy.video()).expect("the test's own object can be removed");
    target.delete(&beside).expect("the test's own object can be removed");
}

/// Blocks until the storage said that the sidecar of `clip` changed.
pub(crate) fn changed(app: &FakeApp, clip: ClipId) {
    let clip = clip.to_string();
    app.message(|message| {
        matches!(message, FromStorage::ClipChanged { clip: changed } if changed == clip)
            .then_some(())
    });
}

/// Opens stream `stream` of `clip` on `app` and reads its first `len` bytes.
pub(crate) fn play(app: &FakeApp, stream: u32, clip: &str, len: u64) -> Vec<u8> {
    app.send(&ToStorage::OpenStream { stream, clip: clip.to_owned(), near: false });
    let opened = app.message(|message| match message {
        FromStorage::Opened { stream: opened, tracks } if opened == stream => Some(Ok(tracks)),
        FromStorage::StreamFailed { sentence, .. } => Some(Err(sentence)),
        _ => None,
    });
    let tracks = opened.expect("the clip opens");
    let next = || {
        app.message(|message| match message {
            FromStorage::Held { stream: held, map, .. } if held == stream => Some(map),
            _ => None,
        })
    };
    read_start((stream, &tracks[0]), len, |message| app.send(message), next)
}
