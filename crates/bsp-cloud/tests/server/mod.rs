//! The local S3 server the end-to-end check runs against, on loopback only.
//!
//! `BSP_S3_TEST_ENDPOINT` names a server that already runs, `http://127.0.0.1:<port>` or
//! `http://[::1]:<port>` and nothing else, with its test keys in `BSP_S3_TEST_ACCESS_KEY` and
//! `BSP_S3_TEST_SECRET_KEY` and optionally a bucket name in `BSP_S3_TEST_BUCKET`. No test starts
//! one: a server says that it listens only on its own output, and nothing here waits a time.
//!
//! The keys are those of a test server. No test here takes a key of the user's or connects
//! past loopback.

use std::sync::Arc;
use std::time::Duration;

use bsp_cloud::secret::S3Keys;
use bsp_cloud::settings::S3Target as S3Settings;
use bsp_cloud::target::s3::S3Target;
use rusty_s3::actions::CreateBucket;
use rusty_s3::{Bucket, Credentials, S3Action as _, UrlStyle};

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

/// The test server with its bucket (module doc).
pub fn server() -> Arc<Server> {
    let server = from_env();
    server.make_bucket();
    Arc::new(server)
}

fn from_env() -> Server {
    let endpoint = std::env::var(ENDPOINT).unwrap_or_default();
    assert!(
        !endpoint.is_empty(),
        "no local S3 server: set {ENDPOINT} (loopback) with {ACCESS_KEY} and {SECRET_KEY}"
    );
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
    Server {
        endpoint,
        access_key: key(ACCESS_KEY),
        secret_key: key(SECRET_KEY),
        bucket: std::env::var(BUCKET).unwrap_or_else(|_| "backspin-e2e".to_owned()),
    }
}
