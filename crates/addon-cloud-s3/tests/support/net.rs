//! What the checks against the local S3 server share (`e2e.rs`, `shipped.rs`): the server from
//! the environment, the add-on's settings for a target on it, a block's request on a data pipe
//! and a process's CPU time. Included by `#[path]`, so a test file without a server does not
//! carry it. Like the rest of the support, nothing here waits a time: the add-on runs on a
//! clock the test steps (`support`, module doc).

use std::fs::{File, OpenOptions};
use std::os::windows::process::CommandExt as _;
use std::path::Path;
use std::process::Command;

use bsp_addon::block::{BlockRequest, BlockStatus};
use bsp_addon::message::{FromAddon, ToAddon};
use bsp_cloud::secret::S3Keys;
use bsp_cloud::settings::{CloudSettings, HandSet, LineMeasurement};
use bsp_cloud::target::s3::S3Target;
use bsp_cloud::target::{RemoteRef, Target as _};
use bsp_cloud::{CloudCopy, files};
use bsp_ipc::data;
use bsp_model::time::{Clock as _, QpcClock, TimeSpan};
use bsp_model::units::Bitrate;

use crate::support::{FakeApp, Rig, Stopwatch, checked, place};

/// No console window for a child (`CREATE_NO_WINDOW`).
pub const NO_WINDOW: u32 = 0x0800_0000;

/// The CPU time and the working set in bytes of the process `pid`, read by a PowerShell child.
/// Windows charges CPU time in clock ticks of about 15.6 ms. For the test process itself this
/// counts every test that runs beside it, so a number of it is the add-on's only when the test
/// runs alone (`--exact`); the add-on's program as a child process is measured on its own.
pub fn usage(pid: u32) -> (TimeSpan, u64) {
    let script = format!(
        "$p = Get-Process -Id {pid}; '{{0}} {{1}}' -f $p.TotalProcessorTime.Ticks, $p.WorkingSet64"
    );
    #[expect(clippy::disallowed_methods, reason = "the test driver owns this thread")]
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(NO_WINDOW)
        .output()
        .expect("Windows PowerShell is on every Windows");
    let text = String::from_utf8_lossy(&output.stdout);
    let mut numbers = text.split_whitespace().map(str::parse::<i64>);
    let mut next = || numbers.next().and_then(Result::ok).expect("PowerShell prints two numbers");
    let (cpu, working_set) = (next(), next());
    (TimeSpan::from_hns(cpu), u64::try_from(working_set).unwrap_or(0))
}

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
        let sample = bsp_cloud::LineCounters::to(address).sample(QpcClock.now());
        sample.expect("Windows reads the loopback interface's counters").interface
    }
}

/// The module on with the rig's target on the local server, at `rate`.
pub fn cloud_on(rig: &Rig, server: &Server, prefix: &str, rate: Option<Bitrate>) -> CloudSettings {
    let probe = server.target(prefix, false).check().expect(
        "the local server answers and holds the bucket (run bsp-cloud's own check first; it \
         makes the bucket)",
    );
    let place = place(&server.endpoint, &server.bucket, prefix);
    let mut cloud = rig.cloud(place, Some(checked(probe.stores_crc64nvme)));
    cloud.network.rate_limit = rate;
    // Other tests use this PC's loopback at the same time; the quiet-line rule has its own:
    // 20 % of an example line of 1.25 Gbit/s, typed in as a user would.
    cloud.network.line = Some(Bitrate::from_mbps(1250));
    cloud.network.quiet_line = Bitrate::from_mbps(250);
    // Both are this test's own choice, and the line counts as tested: a speed test times a real
    // upload, which a clock the test steps cannot (`net_the_line_measures_itself...` runs one
    // on the real clock).
    cloud.network.by_hand = HandSet { rate_limit: true };
    cloud.network.measured = Some(LineMeasurement {
        at: QpcClock.wall_now(),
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

/// The time of one block's request and answer on `pipe`, and the answer's status.
pub fn ask_block(
    mut pipe: &File,
    stream: u32,
    block: u64,
    into: &mut [u8],
) -> (TimeSpan, BlockStatus) {
    let watch = Stopwatch::start();
    data::write_request(&mut pipe, BlockRequest { stream, track: 0, block })
        .expect("the add-on serves the pipe");
    let answer = data::read_answer_into(&mut pipe, into).expect("the add-on answers");
    (watch.elapsed(), answer.status)
}

/// Opens stream `stream` of `clip` on `app` and connects to its wanted and its read-ahead
/// pipe, after the block cache of `rig` was emptied, so every block is cold.
pub fn open_cold(rig: &Rig, app: &FakeApp, stream: u32, clip: &str) -> (File, File) {
    let cache = files::cache_dir(&rig.paths);
    if cache.exists() {
        std::fs::remove_dir_all(&cache).expect("the test's own cache folder can be removed");
    }
    app.send(&ToAddon::OpenStream { stream, clip: clip.to_owned(), near: false });
    let opened = app.message(TimeSpan::from_secs(30), |message| match message {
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
