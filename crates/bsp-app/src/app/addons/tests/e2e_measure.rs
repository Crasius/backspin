//! The CPU of the wired app and of the S3 add-on's program on the add-on's page left alone
//! (`e2e` holds the tests and says what they need). It prints what it sees and holds nothing.

use std::os::windows::process::CommandExt as _;
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bsp_model::time::{Clock as _, QpcClock};

use super::e2e::{NO_WINDOW, Names, Program, page_at_rest};

/// How long the add-on's page is left alone for the CPU numbers (our own).
const IDLE: Duration = Duration::from_secs(10);

/// The CPU time process `pid` has used so far.
#[expect(clippy::disallowed_methods, reason = "the test driver owns this thread")]
fn cpu(pid: u32) -> Duration {
    let script = format!("(Get-Process -Id {pid}).TotalProcessorTime.Ticks");
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(NO_WINDOW)
        .output()
        .unwrap();
    let ticks: u64 = String::from_utf8_lossy(&output.stdout).trim().parse().unwrap();
    Duration::from_nanos(ticks * 100)
}

/// When egui next wants a frame, kept from its repaint requests as eframe keeps it.
#[derive(Clone)]
struct Due(Arc<Mutex<Option<Duration>>>);

impl Due {
    /// Watches `ctx`'s repaint requests, measured from `start`.
    fn watch(&self, ctx: &egui::Context, start: bsp_model::time::Timestamp) {
        let due = self.clone();
        ctx.set_request_repaint_callback(move |info| {
            let at = elapsed(start).saturating_add(info.delay);
            let mut kept = due.0.lock().unwrap();
            *kept = Some(kept.map_or(at, |kept| kept.min(at)));
        });
    }

    /// Whether a frame is due now; it is taken then.
    fn take(&self, now: Duration) -> bool {
        self.0.lock().unwrap().take_if(|at| *at <= now).is_some()
    }
}

fn elapsed(start: bsp_model::time::Timestamp) -> Duration {
    let hns = QpcClock.now().since(start).as_hns();
    Duration::from_nanos(u64::try_from(hns).unwrap_or(0) * 100)
}

/// The app runs frames only when egui asks for one, as eframe does, for [`IDLE`]: the CPU per
/// second of this test process (the app's logic and egui passes, no GPU paint) and of the add-on's
/// program. Run it alone: libtest runs other tests beside it in the same process otherwise.
#[test]
#[ignore = "measure: the CPU of an add-on's page left alone; needs the add-on's program (e2e)"]
fn measure_the_cpu_of_the_app_on_the_add_ons_page_left_alone() {
    let (names, program) = (Names::new(), Arc::new(Program::default()));
    let mut stage = page_at_rest(&names, &program);
    let child = program.0.lock().unwrap().as_ref().map(Child::id).unwrap();
    let (app, addon) = (cpu(std::process::id()), cpu(child));
    // The first frame runs at once; from then on only what egui asks for.
    let (due, start) = (Due(Arc::new(Mutex::new(Some(Duration::ZERO)))), QpcClock.now());
    due.watch(&stage.harness.ctx, start);
    let mut frames = 0_u32;
    while elapsed(start) < IDLE {
        if due.take(elapsed(start)) {
            stage.harness.step();
            frames += 1;
        } else {
            #[expect(clippy::disallowed_methods, reason = "the test's event loop waits")]
            std::thread::sleep(Duration::from_millis(4));
        }
    }
    let per_second = |used: Duration| used.as_secs_f64() * 1000.0 / IDLE.as_secs_f64();
    let app = per_second(cpu(std::process::id()).saturating_sub(app));
    let addon = per_second(cpu(child).saturating_sub(addon));
    println!(
        "page left alone {} s: app {app:.2} ms/s in {frames} frames, add-on {addon:.2} ms/s",
        IDLE.as_secs()
    );
}
