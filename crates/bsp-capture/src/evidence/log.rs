//! The decision log (`crate::evidence` module doc, Decision log): one JSON line per ended
//! attempt, appended to `<folder>\<UTC date>.jsonl`. The folder comes with the watcher
//! (`GameWatcher::with_evidence_log`, `bsp_store::AppPaths::discovery_logs_dir`); a watcher
//! without one writes nothing. A line is written when an attempt ends, a few times per program
//! start at most, so the file is opened, appended and closed each time. It is how the user sees
//! why a program was or was not recorded.

use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::Path;

use bsp_model::time::{CivilTime, Clock, QpcClock};

use super::rule::{Cadence, Inputs, Sample, WindowFacts};

/// One ended attempt.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Entry<'a> {
    /// The executable's file name, never a path.
    pub exe: &'a str,
    /// What it was judged as: `start`, `store`, `hint` or `unknown`.
    pub kind: &'static str,
    /// The arming event that started the attempt.
    pub event: &'static str,
    pub attempt: u8,
    /// `game`, `no_game` or `not_yet`.
    pub state: &'static str,
    /// The gate that failed or what it waits for.
    pub reason: Option<&'static str>,
    pub facts: Option<WindowFacts>,
    pub samples: &'a [Sample],
    pub inputs: Inputs,
    pub cadence: Option<Cadence>,
}

/// Appends `entry` to today's file in `folder`; does nothing without one. A failed write is
/// dropped: the log explains decisions, and the recorder goes on without it.
pub(crate) fn write(folder: Option<&Path>, entry: &Entry<'_>) {
    let Some(folder) = folder else { return };
    let at = QpcClock.wall_now().to_civil();
    let mut line = String::new();
    format_line(entry, at, &mut line);
    let file = folder.join(format!("{:04}-{:02}-{:02}.jsonl", at.year, at.month, at.day));
    let appended = fs::create_dir_all(folder).and_then(|()| {
        let mut out = OpenOptions::new().create(true).append(true).open(file)?;
        out.write_all(line.as_bytes())
    });
    // A full disk or a locked file costs one line of the log, never the recorder.
    drop(appended);
}

/// The JSON line of `entry` at `at`, its newline included, into `out`.
pub(crate) fn format_line(entry: &Entry<'_>, at: CivilTime, out: &mut String) {
    let CivilTime { year, month, day, hour, minute, second, .. } = at;
    // Writing into a String cannot fail.
    let _infallible = write!(
        out,
        "{{\"at\":\"{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z\",\"exe\":"
    );
    push_string(out, entry.exe);
    let _infallible = write!(
        out,
        ",\"kind\":\"{}\",\"event\":\"{}\",\"attempt\":{},\"state\":\"{}\",\"reason\":",
        entry.kind, entry.event, entry.attempt, entry.state
    );
    match entry.reason {
        Some(reason) => push_string(out, reason),
        None => out.push_str("null"),
    }
    if let Some(f) = entry.facts {
        let _infallible = write!(
            out,
            ",\"facts\":{{\"full_screen\":{},\"maximized\":{},\"menu\":{},\"shell\":{},\"own\":{},\
             \"overlay\":{}}}",
            f.full_screen, f.maximized, f.menu, f.shell, f.own, f.overlay
        );
    }
    out.push_str(",\"d3d_hns\":[");
    push_list(out, entry.samples.iter(), |s| {
        s.three_d.map_or_else(|| "null".to_owned(), |d| d.to_string())
    });
    out.push_str("],\"decode_hns\":[");
    push_list(out, entry.samples.iter(), |s| s.decode.to_string());
    out.push_str("],\"input\":[");
    push_list(out, entry.inputs.last(), |input| u8::from(input).to_string());
    out.push(']');
    if let Some(cadence) = entry.cadence {
        out.push_str(",\"cadence\":");
        match cadence {
            Cadence::Arrivals(buckets) => {
                out.push('[');
                push_list(out, buckets.iter(), u32::to_string);
                out.push(']');
            }
            Cadence::Exclusive => out.push_str("\"exclusive\""),
            Cadence::Failed => out.push_str("\"failed\""),
        }
    }
    out.push_str("}\n");
}

/// `items` as comma-separated JSON values.
fn push_list<T>(out: &mut String, items: impl Iterator<Item = T>, value: impl Fn(T) -> String) {
    for (i, item) in items.enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&value(item));
    }
}

/// `text` as a JSON string: quotes, backslashes and control characters escaped.
fn push_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => {
                let _infallible = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use bsp_model::time::CivilTime;

    use super::{Entry, format_line};
    use crate::evidence::rule::{Cadence, Inputs, Sample, WindowFacts};

    /// The line a reader sees: valid JSON keys, the file name escaped, no path, the input of
    /// the last scans oldest first.
    #[test]
    fn a_line_holds_the_state_the_event_the_samples_and_the_escaped_file_name() {
        let at =
            CivilTime { year: 2026, month: 11, day: 22, hour: 9, minute: 5, second: 7, millis: 0 };
        let samples = [Sample { three_d: Some(0), decode: 0 }, Sample { three_d: None, decode: 0 }];
        let mut inputs = Inputs::default();
        for input in [true, false, true] {
            inputs.push(input);
        }
        let facts = WindowFacts { full_screen: true, ..WindowFacts::default() };
        let entry = Entry {
            exe: "My \"Game\".exe",
            kind: "unknown",
            event: "full_screen",
            attempt: 1,
            state: "not_yet",
            reason: Some("G3 still"),
            facts: Some(facts),
            samples: &samples,
            inputs,
            cadence: Some(Cadence::Arrivals([1, 2, 3, 4, 5, 6])),
        };
        let mut line = String::new();
        format_line(&entry, at, &mut line);
        assert_eq!(
            line,
            "{\"at\":\"2026-11-22T09:05:07Z\",\"exe\":\"My \\\"Game\\\".exe\",\"kind\":\"unknown\",\
             \"event\":\"full_screen\",\"attempt\":1,\"state\":\"not_yet\",\"reason\":\"G3 still\",\
             \"facts\":{\"full_screen\":true,\"maximized\":false,\"menu\":false,\"shell\":false,\
             \"own\":false,\"overlay\":false},\"d3d_hns\":[0,null],\"decode_hns\":[0,0],\
             \"input\":[1,0,1],\"cadence\":[1,2,3,4,5,6]}\n"
        );
    }
}
