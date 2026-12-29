//! RL021 test-clock (RS-TEST-08, `.agents/rules/testing.md`): test code under `crates/` and
//! `tools/` never names a bounded wait, a pause or a clock ([`CLOCK_NAMES`]). A test blocks on the
//! event its flow produces, and nextest ends one that hangs (`.config/nextest.toml`).
//!
//! The one exception is a measurement file ([`is_measurement`]): a tool that prints a duration or
//! a rate. It may read the clock, and every test in it is ignored as `measure: ...`, so the check
//! never runs it.
//!
//! In the add-on SDK ([`ADD_ON_SDK`]) `sleep` is the add-ons' own (`backspin::time::sleep`): an
//! operation of the host, which goes on when a test says that time passes (`TestApp::passes`).

use crate::finding::{Finding, Rule};
use crate::items::attribute;
use crate::tree::Source;

const CLOCK_NAMES: &[&str] = &[
    "sleep",
    "recv_timeout",
    "recv_deadline",
    "wait_timeout",
    "wait_timeout_while",
    "wait_timeout_ms",
    "park_timeout",
    "set_read_timeout",
    "set_write_timeout",
    "yield_now",
    "spin_loop",
    "Instant",
    "SystemTime",
    "QpcClock",
    "Stopwatch",
    "Watchdog",
];
const ADD_ON_SDK: &str = "crates/backspin/";
/// A clock only as a call: `RecorderState::Recording` has a field of this name.
const CLOCK_CALL: &str = "elapsed";
const MEASURE_REASON: &str = "measure: ";

/// Checks one file; `file_is_test` says the whole file is test-only code (module tree).
pub fn check(path: &str, source: &Source, file_is_test: bool, findings: &mut Vec<Finding>) {
    if !(path.starts_with("crates/") || path.starts_with("tools/")) {
        return;
    }
    let file_is_test = file_is_test || source.items.file_is_test;
    if file_is_test && is_measurement(path) {
        unmarked_measurements(path, source, findings);
        return;
    }
    for (index, token) in source.tokens.iter().enumerate() {
        let name = token.text.as_str();
        let is_call = || source.tokens.get(index + 1).is_some_and(|next| next.text == "(");
        let is_of_a_thread = || {
            let before = index.checked_sub(3).and_then(|at| source.tokens.get(at));
            before.is_some_and(|before| before.text == "thread")
        };
        if name == "sleep" && path.starts_with(ADD_ON_SDK) && !is_of_a_thread() {
            continue;
        }
        let is_clock = CLOCK_NAMES.contains(&name) || (name == CLOCK_CALL && is_call());
        if is_clock && (file_is_test || source.is_test_line(token.line)) {
            findings.push(Finding::at(
                Rule::TestClock,
                path,
                token.line,
                format!(
                    "{name} makes a test depend on time: block without a bound on the event its \
                     flow produces, and add that event to the product code when it is missing; \
                     time as an input comes from a ManualClock (rule testing, RS-TEST-08)"
                ),
            ));
        }
    }
}

/// Whether the file's stem marks it as a measurement file.
fn is_measurement(path: &str) -> bool {
    let file = path.rsplit('/').next().unwrap_or(path);
    let stem = file.strip_suffix(".rs").unwrap_or(file);
    stem.starts_with("measure") || stem.ends_with("_measure") || stem.ends_with("measure_tests")
}

/// The tests of a measurement file whose attributes lack `#[ignore = "measure: ..."]`.
fn unmarked_measurements(path: &str, source: &Source, findings: &mut Vec<Finding>) {
    let lines: Vec<&str> = source.text.lines().collect();
    let mut test_line = None;
    let mut is_marked = false;
    let mut index = 0;
    while let Some(token) = source.tokens.get(index) {
        if let Some((attr, end)) = attribute(&source.tokens, index, &lines) {
            let body = source.tokens.get(attr.body).unwrap_or_default();
            // `test`, or a runtime's own (`tokio::test`), with or without arguments.
            let name = body.iter().take_while(|t| !matches!(t.text.as_str(), "(" | "=")).last();
            match name.map(|t| t.text.as_str()) {
                Some("test") => test_line = Some(token.line),
                Some("ignore") => is_marked = has_measure_reason(&lines, token.line),
                _ => {}
            }
            index = end;
            continue;
        }
        if let Some(line) = test_line.take().filter(|_| !is_marked) {
            findings.push(Finding::at(
                Rule::TestClock,
                path,
                line,
                "a test in a measurement file needs #[ignore = \"measure: <what it measures>\"]; \
                 a test of behaviour moves to a file that names no clock (rule testing, RS-TEST-08)"
                    .to_owned(),
            ));
        }
        is_marked = false;
        index += 1;
    }
}

/// Whether the `ignore` attribute on the 1-based `line` gives a measurement as its reason. Read
/// from the raw text, because the lexer blanks string contents.
fn has_measure_reason(lines: &[&str], line: usize) -> bool {
    lines
        .get(line - 1)
        .and_then(|text| text.split_once("ignore"))
        .and_then(|(_, rest)| rest.split_once('"'))
        .and_then(|(_, reason)| reason.strip_prefix(MEASURE_REASON))
        .is_some_and(|what| !what.trim_start().starts_with('"'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines_of(path: &str, text: &str, file_is_test: bool) -> Vec<usize> {
        let mut findings = Vec::new();
        check(path, &Source::parse(text.to_owned()), file_is_test, &mut findings);
        findings.into_iter().filter_map(|finding| finding.line).collect()
    }

    #[test]
    fn a_clock_counts_in_test_code_only_and_never_in_text() {
        let text = "fn shipped() { rx.recv_timeout(PATIENCE); }\n\
            #[cfg(test)]\n\
            mod tests {\n\
            /// Never `sleep` here.\n\
            fn t() { rx.recv(); } // no Instant\n\
            fn u() { log(\"elapsed\", r#\"Watchdog\"#); /* yield_now */ }\n\
            fn v() { std::thread::sleep(PAUSE); }\n\
            fn w() { let sleeper = asleep(); }\n\
            fn x() { let state = Recording { elapsed: SPAN }; }\n\
            fn y() { print(start.elapsed()); }\n\
            }\n";
        let cases: [(&str, bool, &[usize]); 5] = [
            ("crates/bsp-store/src/lib.rs", false, &[7, 10]),
            ("crates/bsp-store/tests/flow.rs", true, &[1, 7, 10]),
            ("tools/render-icon/src/main.rs", false, &[7, 10]),
            // A shipped module may be called `measure`; its tests are tests.
            ("crates/bsp-cloud/src/measure.rs", false, &[7, 10]),
            ("ci/probe.rs", true, &[]),
        ];
        for (path, file_is_test, expected) in cases {
            assert_eq!(lines_of(path, text, file_is_test), expected, "{path}");
        }
    }

    #[test]
    fn the_sleep_of_an_add_on_is_no_clock_and_that_of_a_thread_is() {
        let text = "sleep(secs(3)).await;\nstd::thread::sleep(PAUSE);\n";
        assert_eq!(lines_of("crates/backspin/tests/runtime.rs", text, true), [2]);
        assert_eq!(lines_of("crates/bsp-host/tests/turns.rs", text, true), [1, 2]);
    }

    #[test]
    fn only_a_measurement_file_reads_the_clock() {
        let files = [
            ("measure.rs", true),
            ("measure_uploads.rs", true),
            ("save_measure.rs", true),
            ("spill_measure_tests.rs", true),
            ("remeasure.rs", false),
            ("clip_tests.rs", false),
        ];
        for (file, allowed) in files {
            let path = format!("crates/a/src/{file}");
            let found = lines_of(&path, "let start = Instant::now();\n", true);
            assert_eq!(found.is_empty(), allowed, "{file}");
        }
    }

    #[test]
    fn every_test_of_a_measurement_file_is_ignored_as_one() {
        let cases = [
            ("#[test]\n#[ignore = \"measure: the save rate; a disk\"]", true),
            ("#[ignore = \"measure: the save rate\"]\n#[tokio::test(start_paused = true)]", true),
            ("#[cfg(test)]", true),
            ("#[test]", false),
            ("#[tokio::test]\n#[ignore = \"gpu: an encoder\"]", false),
            ("#[test]\n#[ignore = \"measure: \"]", false),
            ("#[ignore = \"measure: the one before\"]\nfn other() {}\n#[test]", false),
        ];
        for (attributes, allowed) in cases {
            let text = format!("{attributes}\nfn t() {{}}\n");
            let found = lines_of("crates/a/src/measure_tests.rs", &text, true);
            assert_eq!(found.is_empty(), allowed, "{attributes}");
        }
    }
}
