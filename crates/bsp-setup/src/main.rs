//! `Backspin Setup.exe` (the design is the crate doc of `bsp_setup`). Without
//! `--quiet` it opens its window; with it, it runs headless and reports on stderr and through
//! its exit code (`bsp_setup::cli`). A start of the copy in the install folder hands over to a copy
//! in the temp folder and exits at once, with code 0 (`bsp_setup::handover`).
#![windows_subsystem = "windows"]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use bsp_setup::cli::{self, Args};
use bsp_setup::host::Host;
use bsp_setup::install::{Progress, Request};
use bsp_setup::layout::Places;
use bsp_setup::platform::System;
use bsp_setup::ui::{Loaded, Runner, Unread, only_there};
use bsp_setup::{handover, install, language, session, uninstall};
use bsp_store::AppPaths;

fn main() -> ExitCode {
    let args = match cli::parse(std::env::args_os().skip(1)) {
        Ok(args) => args,
        Err(error) => return report(Err(error)),
    };
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => return report(Err(error.to_string())),
    };
    let host = System::default();
    // The copy in the install folder never runs the work itself (bsp_setup::handover).
    if let Some(from) = &args.handed_over_from {
        if let Err(error) = handover::wait_for_release(from, &host) {
            return report(Err(error.to_string()));
        }
    } else if handover::runs_from_install(&exe) {
        let handed: Vec<OsString> = std::env::args_os().skip(1).collect();
        return report(
            handover::hand_over(&exe, &handed).map(|()| String::new()).map_err(|e| e.to_string()),
        );
    }
    handover::sweep();
    let places = Places::from_env();
    if args.is_quiet {
        return report(session::run_quiet(&args, &exe, &host, &places).map_err(|e| e.to_string()));
    }
    // Only the window: what a script reads stays English.
    let system = bsp_i18n::system_language();
    let language = AppPaths::for_user()
        .map_or(system, |paths| language::of_the_user(&paths.settings_file(), system));
    bsp_i18n::set_language(language);
    let runner = Arc::new(Live { exe, places, host: System::default(), args: args.clone() });
    let shown = bsp_setup::ui::run(runner, args.is_uninstall, !args.is_background);
    report(shown.map(|()| String::new()))
}

/// Writes the outcome's line to stderr (seen only when a caller captures it) and gives its code.
fn report(outcome: Result<String, String>) -> ExitCode {
    let mut stderr = std::io::stderr();
    match outcome {
        Ok(line) => {
            if !line.is_empty() {
                let _no_reader = writeln!(stderr, "{line}");
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            let _no_reader = writeln!(stderr, "setup failed: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The window's work on the real system.
struct Live {
    exe: PathBuf,
    places: Places,
    host: System,
    args: Args,
}

impl Runner for Live {
    fn load(&self) -> Result<Loaded, Unread> {
        let (_, contents) = session::read_payload(&self.exe).map_err(Unread::Setup)?;
        let existing = session::existing(&contents, &self.host, &self.places);
        let existing = existing.map_err(Unread::Installed)?;
        let fallback =
            bsp_store::default_install_dir().unwrap_or_else(|| PathBuf::from(r"C:\Backspin"));
        Ok(Loaded { contents, existing, default_dir: self.args.dir.clone().unwrap_or(fallback) })
    }

    fn only_there(&self) -> BTreeMap<String, u32> {
        AppPaths::for_user().map_or_default(only_there)
    }

    fn install(
        &self,
        request: &Request,
        progress: &mut dyn FnMut(Progress),
    ) -> std::io::Result<()> {
        let (payload, contents) = session::read_payload(&self.exe)?;
        install::run(&payload, &contents, request, (&self.host, &self.places), progress)
    }

    fn uninstall(&self, dir: &Path) -> std::io::Result<()> {
        let (_, contents) = session::read_payload(&self.exe)?;
        uninstall::run(dir, &contents.base, (&self.host, &self.places))
    }

    fn start_app(&self, dir: &Path) -> std::io::Result<()> {
        self.host.start(&dir.join(bsp_model::exe::APP), &[])
    }
}
