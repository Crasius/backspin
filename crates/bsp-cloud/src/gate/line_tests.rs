//! The quiet-line rule on counter series recorded on a real machine
//! (`tests/fixtures/line_series/README.md` says how) and on the edges no recording holds.

use std::path::PathBuf;

use bsp_testkit::{CountingAllocator, count_allocations};

use super::*;

/// The crate's unit tests count allocations (here and in `platform::net`).
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// The threshold the recorded series are held against. The recording PC's background traffic
/// bursts to 1.5 Mbit/s every few seconds, above the old fixed level of 1 Mbit/s (a test below).
const THRESHOLD: Bitrate = Bitrate::from_mbps(2);
/// A level whose bytes a second are a round number, for the edges: 125,000 bytes.
const ONE: Bitrate = Bitrate::from_mbps(1);
/// The interface of the recorded series.
const CABLE: u64 = 7;

/// One sample with the bytes of files the uploader sent since the one before.
#[derive(Clone, Copy, Debug)]
struct Step {
    sample: Sample,
    own: u64,
}

/// A recorded series: `ms received sent own` per line.
fn series(name: &str) -> Vec<Step> {
    let root = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets the manifest dir");
    let path = PathBuf::from(root).join("tests/fixtures/line_series").join(name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let steps: Vec<Step> = text
        .lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .map(|line| {
            let fields: Vec<u64> = line.split_whitespace().map(|f| f.parse().unwrap()).collect();
            let at = Timestamp::from_hns(i64::try_from(fields[0]).unwrap() * 10_000);
            let sample = Sample { at, interface: CABLE, received: fields[1], sent: fields[2] };
            Step { sample, own: fields[3] }
        })
        .collect();
    assert!(steps.len() > 20, "{name} holds a series");
    steps
}

/// `first` with `next` after it: `next`'s first sample is `first`'s last one, and its
/// counters and times go on from there.
fn then(first: &[Step], next: &[Step]) -> Vec<Step> {
    let (end, start) = (first.last().unwrap().sample, next[0].sample);
    let mut joined = first.to_vec();
    joined.extend(next.iter().skip(1).map(|step| {
        let sample = Sample {
            at: end.at + step.sample.at.since(start.at),
            interface: step.sample.interface,
            received: end.received + (step.sample.received - start.received),
            sent: end.sent + (step.sample.sent - start.sent),
        };
        Step { sample, own: step.own }
    }));
    joined
}

fn run(rule: &mut QuietLine, steps: &[Step], uploading: bool) -> Vec<Line> {
    steps.iter().map(|step| rule.observe(Some(step.sample), step.own, uploading)).collect()
}

/// Seconds from the first step to step `index`.
fn seconds(steps: &[Step], index: usize) -> f64 {
    steps[index].sample.at.since(steps[0].sample.at).as_secs_f64()
}

/// A rule the quiet series has opened, and that series.
fn opened() -> (QuietLine, Vec<Step>) {
    let quiet = series("quiet.txt");
    let mut rule = QuietLine::new(THRESHOLD);
    assert_eq!(run(&mut rule, &quiet, false).last(), Some(&Line::Quiet));
    (rule, quiet)
}

/// Asserts that `lines` are `before` until `after_secs` have passed since step `from`, and
/// `after` from then on.
fn assert_turns(lines: &[Line], steps: &[Step], from: usize, turn: (Line, f64, Line)) {
    let (before, after_secs, after) = turn;
    let start = steps[from].sample.at;
    let mut turned = false;
    for (index, line) in lines.iter().enumerate().skip(from + 1) {
        let passed = steps[index].sample.at.since(start).as_secs_f64();
        let expected = if passed >= after_secs { after } else { before };
        assert_eq!(*line, expected, "step {index}, {passed:.1} s after step {from}");
        turned |= passed >= after_secs;
    }
    assert!(turned, "the series is longer than {after_secs} s");
}

#[test]
fn a_quiet_line_opens_after_thirty_seconds() {
    let quiet = series("quiet.txt");
    let mut rule = QuietLine::new(THRESHOLD);
    let lines = run(&mut rule, &quiet, false);
    assert_eq!(lines[0], Line::Measuring, "one sample measures nothing");
    assert_turns(&lines, &quiet, 0, (Line::Measuring, 30.0, Line::Quiet));
    assert!(seconds(&quiet, quiet.len() - 1) >= 40.0, "the series runs on after it opened");
}

#[test]
fn background_bursts_keep_a_fixed_low_level_closed_and_not_the_share_of_the_line() {
    let chatter = series("quiet.txt");
    let lines = run(&mut QuietLine::new(ONE), &chatter, false);
    assert!(lines.contains(&Line::Busy), "a burst above 1 Mbit/s");
    assert!(!lines.contains(&Line::Quiet), "no 30 s without one in this recording: {lines:?}");
    // Busy is a share of the line, so the same bursts leave the default level open.
    let level = crate::settings::NetworkLimits::default().quiet_line;
    let lines = run(&mut QuietLine::new(level), &chatter, false);
    assert!(!lines.contains(&Line::Busy), "bursts of a few Mbit/s are not busy at {level:?}");
    assert_turns(&lines, &chatter, 0, (Line::Measuring, 30.0, Line::Quiet));
}

/// The quiet series with a steady upload of `share` percent of a 100 Mbit/s line on top of it.
fn steady(share: u64) -> Vec<Step> {
    let quiet = series("quiet.txt");
    let first = quiet[0].sample.at;
    quiet
        .into_iter()
        .map(|step| {
            let secs = u64::try_from(step.sample.at.since(first).as_hns()).unwrap() / 10_000_000;
            let sent = step.sample.sent + secs * share * 1_000_000 / 8;
            Step { sample: Sample { sent, ..step.sample }, ..step }
        })
        .collect()
}

/// The rule: uploads only with 80 % of the line free. On a line of 100 Mbit/s the busy level is 20
/// Mbit/s: the quiet series' bursts of a few Mbit/s and a steady 10 % leave the gate open after its
/// 30 s; a steady 30 % keeps it shut.
#[test]
fn the_gate_opens_with_80_percent_free_and_shuts_under_a_third() {
    let limits = crate::settings::NetworkLimits {
        line: Some(Bitrate::from_mbps(100)),
        ..crate::settings::NetworkLimits::default()
    };
    let level = limits.busy_level();
    assert_eq!(level, Bitrate::from_mbps(20));
    for (name, steps) in [("bursts", series("quiet.txt")), ("10 %", steady(10))] {
        let lines = run(&mut QuietLine::new(level), &steps, false);
        assert!(!lines.contains(&Line::Busy), "{name}: {lines:?}");
        assert_eq!(lines.last(), Some(&Line::Quiet), "{name}: open after 30 s");
    }
    let third = run(&mut QuietLine::new(level), &steady(30), false);
    assert!(!third.contains(&Line::Quiet), "30 %: {third:?}");
    assert!(third.contains(&Line::Busy), "30 %");
}

/// The rule tells the other traffic it saw last, so a busy line's wait can name it, and forgets
/// it when it starts over.
#[test]
fn the_other_traffic_of_the_last_interval_is_told_and_forgotten_on_a_start_over() {
    let at = |secs: i64| Timestamp::from_hns(secs * 10_000_000);
    let sample = |secs, received, sent| Sample { at: at(secs), interface: CABLE, received, sent };
    let mut rule = QuietLine::new(ONE);
    assert_eq!(rule.other(), None, "nothing measured yet");
    rule.observe(Some(sample(1, 0, 0)), 0, false);
    assert_eq!(rule.other(), None, "one sample is no interval");
    assert_eq!(rule.observe(Some(sample(2, 100_000, 287_500)), 0, false), Line::Busy);
    assert_eq!(rule.other(), Some(Bitrate::from_bps(2_300_000)), "the busier direction");
    rule.observe(Some(sample(3, 100_000, 287_500 + 1_000_000)), 1_000_000, true);
    assert!(rule.other() < Some(Bitrate::from_kbps(600)), "our own bytes are not other traffic");
    rule.observe(None, 0, false);
    assert_eq!(rule.other(), None, "unreadable: started over");
}

#[test]
fn a_busy_line_stays_closed_and_closes_an_open_one_at_once_before_an_upload() {
    let busy = series("busy.txt");
    let lines = run(&mut QuietLine::new(THRESHOLD), &busy, false);
    assert_eq!(lines[0], Line::Measuring);
    assert!(lines[1..].iter().all(|line| *line == Line::Busy), "a download: {lines:?}");

    let (mut rule, quiet) = opened();
    let steps = then(&quiet, &busy);
    let lines = run(&mut rule, &steps[quiet.len()..], false);
    assert!(lines.iter().all(|line| *line == Line::Busy), "the first busy second closes");
}

#[test]
fn under_an_upload_ten_busy_seconds_close_and_thirty_quiet_ones_open_again() {
    let (mut rule, quiet) = opened();
    let busy = series("busy.txt");
    let steps = then(&then(&quiet, &busy), &quiet);
    let (busy_from, quiet_from) = (quiet.len() - 1, quiet.len() + busy.len() - 2);

    let lines =
        [vec![Line::Quiet; quiet.len()], run(&mut rule, &steps[quiet.len()..], true)].concat();
    assert_turns(&lines[..=quiet_from], &steps, busy_from, (Line::Quiet, 10.0, Line::Busy));
    assert_turns(&lines, &steps, quiet_from, (Line::Measuring, 30.0, Line::Quiet));
}

#[test]
fn a_short_burst_under_an_upload_does_not_close_the_gate() {
    let (mut rule, quiet) = opened();
    let busy = series("busy.txt");
    let burst: Vec<Step> = busy
        .iter()
        .copied()
        .take_while(|step| step.sample.at.since(busy[0].sample.at) < CLOSE_AFTER)
        .collect();
    assert!(burst.len() > 5, "some seconds of the download");
    let steps = then(&then(&quiet, &burst), &then(&quiet, &burst));
    let lines = run(&mut rule, &steps[quiet.len()..], true);
    assert!(lines.iter().all(|line| *line == Line::Quiet), "two bursts with quiet between");
}

#[test]
fn our_own_upload_is_not_other_traffic() {
    let upload = series("upload.txt");
    let own: u64 = upload.iter().map(|step| step.own).sum();
    assert!(own > 20_000_000, "the series holds an upload of ours: {own} B");

    let (mut rule, quiet) = opened();
    let steps = then(&quiet, &upload);
    let lines = run(&mut rule.clone(), &steps[quiet.len()..], true);
    assert!(lines.iter().all(|line| *line == Line::Quiet), "our bytes taken off: {lines:?}");

    // The same counters without the uploader's word are a busy line.
    let unnamed: Vec<Step> = steps.iter().map(|step| Step { own: 0, ..*step }).collect();
    let lines = run(&mut rule, &unnamed[quiet.len()..], true);
    let closed = lines.iter().position(|line| *line == Line::Busy);
    let closed = closed.expect("the upload alone is above the threshold") + quiet.len();
    let after = seconds(&unnamed, closed) - seconds(&unnamed, quiet.len() - 1);
    assert!((10.0..25.0).contains(&after), "closed after ten busy seconds: {after:.1} s");
}

/// The series with both counters as 32-bit ones that wrap inside it.
fn wrapping(steps: &[Step], at_received: usize, at_sent: usize) -> Vec<Step> {
    const WRAP: u64 = 1 << 32;
    let base = steps[0].sample;
    let received = WRAP - (steps[at_received].sample.received - base.received) + 1;
    let sent = WRAP - (steps[at_sent].sample.sent - base.sent) + 1;
    let wrapped: Vec<Step> = steps
        .iter()
        .map(|step| {
            let sample = Sample {
                received: (step.sample.received - base.received + received) % WRAP,
                sent: (step.sample.sent - base.sent + sent) % WRAP,
                ..step.sample
            };
            Step { sample, own: step.own }
        })
        .collect();
    let back = |pick: fn(&Sample) -> u64| {
        wrapped.windows(2).filter(|pair| pick(&pair[1].sample) < pick(&pair[0].sample)).count()
    };
    assert_eq!((back(|s| s.received), back(|s| s.sent)), (1, 1), "each counter wraps once");
    wrapped
}

#[test]
fn a_counter_that_wraps_changes_no_verdict() {
    let quiet = series("quiet.txt");
    let plain = run(&mut QuietLine::new(THRESHOLD), &quiet, false);
    let wrapped = run(&mut QuietLine::new(THRESHOLD), &wrapping(&quiet, 10, 20), false);
    assert_eq!(wrapped, plain, "quiet through both wraps, open at the same second");

    // Open, then a download under an upload, with the wraps inside the download.
    let steps = then(&quiet, &series("busy.txt"));
    let plain = run(&mut QuietLine::new(THRESHOLD), &steps, true);
    let wraps = wrapping(&steps, quiet.len() + 2, quiet.len() + 5);
    let wrapped = run(&mut QuietLine::new(THRESHOLD), &wraps, true);
    assert_eq!(wrapped, plain, "busy through both wraps, closed at the same second");
    assert_eq!((plain[quiet.len() - 1], plain.last()), (Line::Quiet, Some(&Line::Busy)));
}

#[test]
fn another_interface_starts_the_rule_over() {
    let (mut rule, quiet) = opened();
    let wifi: Vec<Step> = quiet
        .iter()
        .map(|step| Step { sample: Sample { interface: CABLE + 1, ..step.sample }, ..*step })
        .collect();
    let steps = then(&quiet, &wifi);
    let moved = quiet.len() - 1;
    let lines =
        [vec![Line::Quiet; quiet.len()], run(&mut rule, &steps[quiet.len()..], true)].concat();
    assert_eq!(lines[moved + 1], Line::Measuring, "the first sample of the other interface");
    // Its first sample is the new base, a second after the last one of the cable.
    assert_turns(&lines, &steps, moved + 1, (Line::Measuring, 30.0, Line::Quiet));
}

#[test]
fn a_gap_a_backward_clock_and_unreadable_counters_start_the_rule_over() {
    let sample = |secs: i64, received: u64| Sample {
        at: Timestamp::from_hns(secs * 10_000_000),
        interface: CABLE,
        received,
        sent: 0,
    };
    let quiet_until = |rule: &mut QuietLine, from: i64, to: i64| {
        (from..=to).map(|secs| rule.observe(Some(sample(secs, 0)), 0, false)).last().unwrap()
    };
    let mut rule = QuietLine::new(THRESHOLD);
    assert_eq!(quiet_until(&mut rule, 0, 29), Line::Measuring);
    assert_eq!(quiet_until(&mut rule, 30, 30), Line::Quiet);

    assert_eq!(rule.observe(Some(sample(36, 0)), 0, false), Line::Measuring, "the PC slept");
    assert_eq!(quiet_until(&mut rule, 37, 65), Line::Measuring);
    assert_eq!(quiet_until(&mut rule, 66, 66), Line::Quiet, "30 s after the gap's end");

    assert_eq!(rule.observe(Some(sample(60, 0)), 0, false), Line::Measuring, "time ran back");
    assert_eq!(quiet_until(&mut rule, 61, 90), Line::Quiet);

    assert_eq!(rule.observe(None, 0, true), Line::Unreadable);
    assert_eq!(rule.line(), Line::Unreadable);
    assert_eq!(rule.observe(Some(sample(92, 0)), 0, true), Line::Measuring);
    assert_eq!(quiet_until(&mut rule, 93, 122), Line::Quiet);
}

/// Regression: a second round at the same instant (a test's stepped clock) started the rule
/// over, so a stepped quiet line never opened. It tells nothing and passes; the uploader's
/// bytes it brought count with the next interval.
#[test]
fn a_sample_at_the_same_instant_is_passed_over_and_its_own_bytes_count_later() {
    let sample = |secs: i64, sent: u64| Sample {
        at: Timestamp::from_hns(secs * 10_000_000),
        interface: CABLE,
        received: 0,
        sent,
    };
    let mut rule = QuietLine::new(ONE);
    for secs in 0..30 {
        assert_eq!(rule.observe(Some(sample(secs, 0)), 0, false), Line::Measuring);
        assert_eq!(rule.observe(Some(sample(secs, 0)), 0, false), Line::Measuring, "{secs} s");
    }
    assert_eq!(rule.observe(Some(sample(30, 0)), 0, false), Line::Quiet);
    // 200,000 bytes of the uploader's own, handed over in a round at the same instant, then
    // sent: 1.6 Mbit/s of the uploader's, none of it other traffic.
    assert_eq!(rule.observe(Some(sample(30, 0)), 200_000, true), Line::Quiet);
    assert_eq!(rule.observe(Some(sample(31, 200_000)), 0, true), Line::Quiet);
    assert_eq!(rule.other(), Some(Bitrate::from_bps(0)));
}

#[test]
fn the_threshold_itself_is_busy_in_either_direction_and_follows_the_setting() {
    let at = |secs: i64| Timestamp::from_hns(secs * 10_000_000);
    let line = |threshold: Bitrate, received: u64, sent: u64, own: u64| {
        let mut rule = QuietLine::new(Bitrate::from_mbps(500));
        rule.set_threshold(threshold);
        rule.observe(Some(Sample { at: at(0), interface: CABLE, received: 0, sent: 0 }), 0, false);
        rule.observe(Some(Sample { at: at(1), interface: CABLE, received, sent }), own, true)
    };
    // 1 Mbit/s is 125,000 bytes in a second.
    assert_eq!(line(ONE, 124_999, 124_999, 0), Line::Measuring);
    assert_eq!(line(ONE, 125_000, 0, 0), Line::Busy, "received");
    assert_eq!(line(ONE, 0, 125_000, 0), Line::Busy, "sent");
    assert_eq!(line(Bitrate::from_mbps(2), 125_000, 125_000, 0), Line::Measuring);
    // Our 1.6 MB and a sixteenth of them on top go off the sent side, a sixteenth off the
    // received side.
    assert_eq!(line(ONE, 224_999, 1_824_999, 1_600_000), Line::Measuring);
    assert_eq!(line(ONE, 225_000, 0, 1_600_000), Line::Busy);
    assert_eq!(line(ONE, 0, 1_825_000, 1_600_000), Line::Busy);
}

#[test]
fn an_observation_allocates_nothing() {
    let (mut rule, quiet) = opened();
    let steps = then(&then(&quiet, &series("busy.txt")), &series("upload.txt"));
    let ((), allocations) = count_allocations(|| {
        for round in 0..10_000 {
            let step = steps[round % steps.len()];
            rule.observe((round % 97 != 0).then_some(step.sample), step.own, round % 2 == 0);
        }
    });
    assert_eq!(allocations, 0);
}
