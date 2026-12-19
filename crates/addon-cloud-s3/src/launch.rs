//! How the program is launched ([`Setup::from_env`]): the user's launch, or a test's.
//!
//! **The user's launch**, the only one a release build knows: the user's data folders, the
//! session's pipe and marker of the add-on and the user's key store ([`Setup::for_owner`]).
//!
//! **A test's launch** ([`TEST_LAUNCH`] in the environment) names folders, pipes, a marker, a
//! key root and a clock speed of the test's own, so a test runs the real program, `main` and
//! all, without meeting the user's recorder, library or keys: the app's end-to-end check
//! against a local S3 server (`bsp-app`, `app::addons::tests::e2e`). Its value is
//! [`TestLaunch::value`]'s nine parts.
//!
//! It is compiled only into a debug build with the feature `test-launch`. Every other build
//! refuses to start while the variable is set ([`refused`]), rather than ignoring it: a
//! release build can never be told to use other folders, and a test that started the wrong
//! build never runs on the user's data by mistake.

use std::io;
use std::sync::Arc;

use bsp_addon_kit::pacing::Pacing;
use bsp_cloud::KeyStore;
use bsp_ipc::{addon_instance, addon_pipe_name, default_pipe_name};
use bsp_model::addon::CLOUD_S3;
use bsp_model::time::{Clock, QpcClock};
use bsp_store::AppPaths;

use crate::run::Setup;

/// The environment variable of a test's launch (module doc).
pub const TEST_LAUNCH: &str = "BSP_ADDON_S3_TEST_LAUNCH";
/// What joins the parts of [`TEST_LAUNCH`]'s value: no folder or pipe name holds it.
const SEPARATOR: char = '|';

/// A test's launch (module doc): what the program takes instead of the user's parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestLaunch {
    pub paths: AppPaths,
    pub recorder_pipe: String,
    pub addon_pipe: String,
    /// The add-on id its data pipes are named by.
    pub data_pipes: String,
    /// The single-instance marker's name.
    pub instance: String,
    /// The root of the test's own entries in the Credential Manager.
    pub key_root: String,
    /// Clock seconds per real second (`Setup::speed`).
    pub speed: u32,
}

impl TestLaunch {
    /// The variable's value for this launch: the nine parts joined by `|`.
    pub fn value(&self) -> String {
        let paths = &self.paths;
        [
            paths.config_dir().display().to_string(),
            paths.local_dir().display().to_string(),
            paths.clips_dir().display().to_string(),
            self.recorder_pipe.clone(),
            self.addon_pipe.clone(),
            self.data_pipes.clone(),
            self.instance.clone(),
            self.key_root.clone(),
            self.speed.to_string(),
        ]
        .join(&SEPARATOR.to_string())
    }

    /// The launch `value` names; `None` unless it has nine parts and a speed of at least 1.
    pub fn parse(value: &str) -> Option<Self> {
        let parts: Vec<&str> = value.split(SEPARATOR).collect();
        let [config, local, clips, recorder, addon, data, instance, key_root, speed] = parts[..]
        else {
            return None;
        };
        let speed = speed.parse().ok().filter(|speed| *speed >= 1)?;
        Some(Self {
            paths: AppPaths::new(config.into(), local.into(), clips.into()),
            recorder_pipe: recorder.to_owned(),
            addon_pipe: addon.to_owned(),
            data_pipes: data.to_owned(),
            instance: instance.to_owned(),
            key_root: key_root.to_owned(),
            speed,
        })
    }
}

/// Whether this build takes a test's launch (module doc).
pub const TAKES_TEST_LAUNCH: bool = cfg!(all(debug_assertions, feature = "test-launch"));

/// Why a build does not start: [`TEST_LAUNCH`] is set and it takes none, or the value is not
/// text.
fn refused() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("{TEST_LAUNCH} is set, and this build takes only the user's launch"),
    )
}

impl Setup {
    /// The user's add-on.
    pub fn for_owner(paths: AppPaths, clock: Arc<dyn Clock>) -> io::Result<Self> {
        Ok(Self {
            paths,
            clock,
            recorder_pipe: default_pipe_name()?,
            addon_pipe: addon_pipe_name(CLOUD_S3)?,
            data_pipes: CLOUD_S3.to_owned(),
            instance: addon_instance(CLOUD_S3)?,
            keys: KeyStore::owner(),
            pacing: Pacing::real(),
            own_process: true,
        })
    }

    /// The launch the environment asks for (module doc).
    pub fn from_env() -> io::Result<Self> {
        match std::env::var(TEST_LAUNCH) {
            Err(std::env::VarError::NotPresent) => {
                Self::for_owner(AppPaths::for_user()?, Arc::new(QpcClock))
            }
            Ok(value) => Self::for_test(&value),
            Err(std::env::VarError::NotUnicode(_)) => Err(refused()),
        }
    }

    /// A test's launch from [`TEST_LAUNCH`]'s value.
    #[cfg(all(debug_assertions, feature = "test-launch"))]
    pub fn for_test(value: &str) -> io::Result<Self> {
        let launch = TestLaunch::parse(value).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, format!("{TEST_LAUNCH}: nine parts"))
        })?;
        let clock: Arc<dyn Clock> = if launch.speed == 1 {
            Arc::new(QpcClock)
        } else {
            Arc::new(fast::Fast::new(launch.speed))
        };
        Ok(Self {
            paths: launch.paths,
            clock,
            recorder_pipe: launch.recorder_pipe,
            addon_pipe: launch.addon_pipe,
            data_pipes: launch.data_pipes,
            instance: launch.instance,
            keys: KeyStore::for_tests(&launch.key_root),
            pacing: Pacing::Speed(launch.speed),
            own_process: true,
        })
    }

    /// A test's launch from [`TEST_LAUNCH`]'s value; refused unless this build takes one. This
    /// build holds no way to a test's key store at all.
    #[cfg(not(all(debug_assertions, feature = "test-launch")))]
    pub fn for_test(_value: &str) -> io::Result<Self> {
        Err(refused())
    }
}

/// The clock of a test's launch that runs faster than real time.
#[cfg(all(debug_assertions, feature = "test-launch"))]
mod fast {
    use bsp_model::time::{Clock, QpcClock, Timestamp, WallTime};

    /// A clock that runs `speed` times as fast as the QPC clock, on both timelines.
    pub struct Fast {
        speed: i64,
        start: Timestamp,
        wall: WallTime,
    }

    impl Fast {
        pub fn new(speed: u32) -> Self {
            Self { speed: i64::from(speed), start: QpcClock.now(), wall: QpcClock.wall_now() }
        }
    }

    impl Clock for Fast {
        fn now(&self) -> Timestamp {
            self.start + QpcClock.now().since(self.start).mul(self.speed)
        }

        fn wall_now(&self) -> WallTime {
            let elapsed = self.now().since(self.start);
            WallTime::from_unix_millis(self.wall.as_unix_millis() + elapsed.as_millis())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn launch() -> TestLaunch {
        TestLaunch {
            paths: AppPaths::new(
                PathBuf::from(r"C:\t\config"),
                PathBuf::from(r"C:\t\local"),
                PathBuf::from(r"C:\t\clips"),
            ),
            recorder_pipe: r"\\.\pipe\t.recorder".to_owned(),
            addon_pipe: r"\\.\pipe\t.addon".to_owned(),
            data_pipes: "s3-t".to_owned(),
            instance: "t.instance".to_owned(),
            key_root: "BackspinTest/t".to_owned(),
            speed: 10,
        }
    }

    #[test]
    fn a_test_launch_reads_back_what_it_wrote() {
        let written = launch();
        assert_eq!(TestLaunch::parse(&written.value()), Some(written));
        assert_eq!(TestLaunch::parse("a|b|c"), None, "too few parts");
        let stopped = launch().value().replace("|10", "|0");
        assert_eq!(TestLaunch::parse(&stopped), None, "a clock that stands");
    }

    /// The release build's guarantee (module doc): without the feature, as in every release
    /// build, the variable stops the program before it reads anything.
    #[test]
    fn a_build_without_the_test_launch_refuses_it() {
        let started = Setup::for_test(&launch().value());
        if TAKES_TEST_LAUNCH {
            let setup = started.expect("this build takes it");
            assert_eq!(setup.paths, launch().paths);
            assert!(matches!(setup.pacing, Pacing::Speed(10)), "the launch's clock speed");
            assert_eq!(
                (setup.addon_pipe, setup.instance),
                (launch().addon_pipe, launch().instance)
            );
        } else {
            let refused = started.err().expect("refused");
            assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied, "{refused}");
        }
    }
}
