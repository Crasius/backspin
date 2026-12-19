//! The anti-cheat proof against the pattern window's process: this test binary runs the pattern
//! window in a child process of its own and `ac-proof` against that process and its window, and
//! fails when the proof does (`src/main.rs` module doc). Ignored: it needs a GPU and a display.
//! Never against a game (AC-08).

use std::io::{BufRead, BufReader, Read};
use std::process::{Command, Stdio};
use std::time::Duration;

use bsp_model::units::FrameRate;
use bsp_testkit::Watchdog;
use bsp_testkit::pattern::PatternWindow;

/// Set for the child process that shows the pattern window.
const CHILD: &str = "AC_PROOF_PATTERN_WINDOW";

/// The child half: the pattern window at 60 fps, its handle on stdout, shown until stdin closes.
#[test]
#[ignore = "platform: GPU, display (the pattern window process of the proof)"]
fn pattern_window_process() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let _watchdog = Watchdog::new("pattern window process", Duration::from_secs(300));
    let window = PatternWindow::open((640, 360), FrameRate::fps(60)).unwrap();
    println!("hwnd {}", window.hwnd());
    let mut rest = Vec::new();
    std::io::stdin().read_to_end(&mut rest).unwrap();
    window.close().unwrap();
}

#[test]
#[ignore = "platform: GPU, display (runs ac-proof against the pattern window process)"]
#[expect(clippy::disallowed_methods, reason = "the test waits for the proof it runs")]
fn the_reads_open_no_other_process_and_message_no_foreign_window() {
    let _watchdog = Watchdog::new("ac-proof", Duration::from_secs(240));
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["pattern_window_process", "--exact", "--ignored", "--nocapture"])
        .env(CHILD, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    let hwnd = loop {
        line.clear();
        assert!(out.read_line(&mut line).unwrap() > 0, "the child ended before its window");
        if let Some(hwnd) = line.trim().strip_prefix("hwnd ") {
            break hwnd.to_owned();
        }
    };
    let proof = Command::new(env!("CARGO_BIN_EXE_ac-proof"))
        .args(["--pid", &child.id().to_string(), "--hwnd", &hwnd])
        .output()
        .unwrap();
    println!("{}", String::from_utf8_lossy(&proof.stdout));
    drop(child.stdin.take());
    let mut rest = String::new();
    out.read_to_string(&mut rest).unwrap();
    child.wait().unwrap();
    assert!(proof.status.success(), "ac-proof failed: {:?}", proof.status);
}
