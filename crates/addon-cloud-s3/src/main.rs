//! `Backspin S3 Storage.exe`: the S3 add-on's program ([`addon_cloud_s3::run`]). It has no
//! window and no tray icon; what it does shows in the app, and its log lies under the local
//! folder. It starts on the user's launch; a debug build with the feature `test-launch` also
//! takes a test's, and every other build refuses to start while a test's is asked for
//! ([`addon_cloud_s3::TEST_LAUNCH`]).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

use addon_cloud_s3::Setup;

fn main() -> ExitCode {
    // Without the data folders, or with a launch this build refuses, there is no log to report
    // to, so the exit code is all there is.
    let Ok(setup) = Setup::from_env() else { return ExitCode::FAILURE };
    addon_cloud_s3::run(setup)
}
