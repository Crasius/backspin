//! The local S3 server the end-to-end check runs against, on loopback only.
//!
//! Two ways to get one, tried in this order:
//!
//! 1. `BSP_S3_TEST_ENDPOINT`: a server that already runs, `http://127.0.0.1:<port>` or
//!    `http://[::1]:<port>` and nothing else, with its test keys in `BSP_S3_TEST_ACCESS_KEY` and
//!    `BSP_S3_TEST_SECRET_KEY` and optionally a bucket name in `BSP_S3_TEST_BUCKET`.
//! 2. A pinned `MinIO` binary: `BSP_S3_TEST_SERVER`, or
//!    `%USERPROFILE%\Tools\minio\<VERSION>\minio.exe`. Its SHA-256 must be [`SHA256`]; it is
//!    started without a window on a free loopback port over an empty temp folder with keys of
//!    this file, and killed when the last test lets go of it. Untested: `MinIO`'s release
//!    archive answers 410 Gone for this binary since the project was archived, so no run used
//!    this path yet.
//!
//! The keys are those of a test server. No test here takes a key of the user's or connects
//! past loopback.

use std::fmt::Write as _;
use std::fs;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use bsp_cloud::secret::S3Keys;
use bsp_cloud::settings::S3Target as S3Settings;
use bsp_cloud::target::s3::S3Target;
use bsp_cloud::wait::{StopSignal, Wait as _};
use bsp_model::time::TimeSpan;
use rusty_s3::actions::CreateBucket;
use rusty_s3::{Bucket, Credentials, S3Action as _, UrlStyle};

/// The `MinIO` release the binary must be.
const VERSION: &str = "RELEASE.2025-07-18T21-56-31Z";
/// SHA-256 of that release's `windows-amd64/minio.exe` \[docs: `MinIO`'s own `.sha256sum` in the
/// Wayback Machine and the winget manifest `MinIO.Server 2025.07.18` agree\].
const SHA256: &str = "a01888c3d8109558220c8391bebe771df1a89f60d2a4e5c4ff40d621ddb98930";
/// The keys a server started here gets: test keys, of no account.
const OWN_ACCESS_KEY: &str = "bsp-e2e-access";
const OWN_SECRET_KEY: &str = "bsp-e2e-secret-0001";
/// No console window for a child (`CREATE_NO_WINDOW`).
pub const NO_WINDOW: u32 = 0x0800_0000;

pub const ENDPOINT: &str = "BSP_S3_TEST_ENDPOINT";
pub const ACCESS_KEY: &str = "BSP_S3_TEST_ACCESS_KEY";
pub const SECRET_KEY: &str = "BSP_S3_TEST_SECRET_KEY";
pub const BUCKET: &str = "BSP_S3_TEST_BUCKET";

/// A running test server and its bucket.
pub struct Server {
    pub endpoint: String,
    pub access_key: String,
    pub secret_key: String,
    pub bucket: String,
    /// The server process and its data folder, when this file started it.
    own: Option<(Child, PathBuf)>,
}

impl Server {
    /// The bucket's folder `prefix` as a target.
    pub fn target(&self, prefix: &str, stores_crc64nvme: bool) -> S3Target {
        let place = S3Settings {
            endpoint: self.endpoint.clone(),
            bucket: self.bucket.clone(),
            prefix: prefix.to_owned(),
            ..S3Settings::default()
        };
        let keys = S3Keys::new(self.access_key.clone(), self.secret_key.clone())
            .expect("the local test server can be set up");
        S3Target::new(&place, &keys, stores_crc64nvme).expect("the local test server can be set up")
    }

    /// `CreateBucket`; a bucket that is there already is fine.
    fn make_bucket(&self) {
        let url = self.endpoint.parse().expect("the local test server can be set up");
        let bucket = Bucket::new(url, UrlStyle::Path, self.bucket.clone(), "us-east-1")
            .expect("the local test server can be set up");
        let credentials = Credentials::new(self.access_key.as_str(), self.secret_key.as_str());
        let signed = CreateBucket::new(&bucket, &credentials).sign(Duration::from_secs(60));
        let config = ureq::Agent::config_builder().proxy(None).http_status_as_error(false).build();
        let answer = ureq::Agent::new_with_config(config).put(signed.as_str()).send_empty();
        let status = answer.expect("the test server answers").status().as_u16();
        assert!(matches!(status, 200 | 409), "CreateBucket answered HTTP {status}");
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some((mut child, data)) = self.own.take() {
            // A server that is gone already and a folder that stays are both in the temp
            // folder's hands; nothing to report.
            let _gone = child.kill();
            let _reaped = child.wait();
            let _left_behind = fs::remove_dir_all(data);
        }
    }
}

static SHARED: Mutex<Weak<Server>> = Mutex::new(Weak::new());

/// The test server, started or found at the first call and shared by the tests that run at
/// the same time (module doc).
pub fn server() -> Arc<Server> {
    let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(server) = shared.upgrade() {
        return server;
    }
    let found = from_env().or_else(start_pinned);
    assert!(
        found.is_some(),
        "no local S3 server: set {ENDPOINT} (loopback) with {ACCESS_KEY} and {SECRET_KEY}, \
         or place MinIO {VERSION} at %USERPROFILE%\\Tools\\minio\\{VERSION}\\minio.exe"
    );
    let server = Arc::new(found.expect("asserted above"));
    server.make_bucket();
    *shared = Arc::downgrade(&server);
    server
}

fn from_env() -> Option<Server> {
    let endpoint = std::env::var(ENDPOINT).ok()?;
    let loopback = ["http://127.0.0.1:", "http://[::1]:"];
    assert!(
        loopback.iter().any(|start| endpoint.starts_with(start)),
        "{ENDPOINT} must be a loopback address; this check never connects past this machine"
    );
    let key = |name: &str| {
        let value = std::env::var(name).unwrap_or_default();
        assert!(!value.is_empty(), "{name} is not set");
        value
    };
    Some(Server {
        endpoint,
        access_key: key(ACCESS_KEY),
        secret_key: key(SECRET_KEY),
        bucket: std::env::var(BUCKET).unwrap_or_else(|_| "backspin-e2e".to_owned()),
        own: None,
    })
}

fn pinned_binary() -> Option<PathBuf> {
    let placed = std::env::var_os("BSP_S3_TEST_SERVER").map(PathBuf::from).or_else(|| {
        let home = PathBuf::from(std::env::var_os("USERPROFILE")?);
        Some(home.join("Tools").join("minio").join(VERSION).join("minio.exe"))
    })?;
    placed.is_file().then_some(placed)
}

fn sha256_hex(path: &Path) -> String {
    let bytes = fs::read(path).expect("the local test server can be set up");
    let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
    let mut hex = String::new();
    for byte in digest.as_ref() {
        write!(hex, "{byte:02x}").expect("a String takes every write");
    }
    hex
}

fn start_pinned() -> Option<Server> {
    let binary = pinned_binary()?;
    let found = sha256_hex(&binary);
    assert_eq!(found, SHA256, "{} is not MinIO {VERSION}", binary.display());
    let port = {
        let free = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .expect("the local test server can be set up");
        free.local_addr().expect("the local test server can be set up").port()
    };
    let data = std::env::temp_dir().join(format!("bsp-cloud-e2e-server-{}", std::process::id()));
    fs::create_dir_all(&data).expect("the local test server can be set up");
    let address = format!("127.0.0.1:{port}");
    let child = Command::new(&binary)
        .arg("server")
        .arg(&data)
        .args(["--address", &address, "--quiet"])
        .env("MINIO_ROOT_USER", OWN_ACCESS_KEY)
        .env("MINIO_ROOT_PASSWORD", OWN_SECRET_KEY)
        .env("MINIO_BROWSER", "off")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(NO_WINDOW)
        .spawn()
        .expect("the local test server can be set up");
    let server = Server {
        endpoint: format!("http://{address}"),
        access_key: OWN_ACCESS_KEY.to_owned(),
        secret_key: OWN_SECRET_KEY.to_owned(),
        bucket: "backspin-e2e".to_owned(),
        own: Some((child, data)),
    };
    // Up to 20 s for the port to open; the pause is a wait nobody stops.
    let pause = StopSignal::new();
    let open = (0..200).any(|_| {
        TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok()
            || pause.wait(TimeSpan::from_millis(100))
    });
    assert!(open, "MinIO did not open {address}");
    Some(server)
}
