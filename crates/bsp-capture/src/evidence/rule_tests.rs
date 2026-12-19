use super::{
    BUCKETS, Cadence, Gate, INPUT_WAIT, Inputs, Prior, Sample, Series, Verdict, Wait, WindowFacts,
    judge, start_check,
};

const DRAW: Sample = Sample { three_d: Some(160_000), decode: 0 };
const IDLE: Sample = Sample { three_d: Some(0), decode: 0 };
const NONE: Sample = Sample { three_d: None, decode: 0 };
const DECODE: Sample = Sample { three_d: Some(160_000), decode: 50_000 };
const SMOOTH: Cadence = Cadence::Arrivals([30; BUCKETS]);
const STILL: Cadence = Cadence::Arrivals([30, 30, 2, 30, 30, 30]);

fn inputs(scans: &[bool]) -> Inputs {
    let mut inputs = Inputs::new();
    for &input in scans {
        inputs.push(input);
    }
    inputs
}

fn series(samples: &[Sample], cadence: Option<Cadence>, input: Inputs) -> Series<'_> {
    Series {
        prior: Prior::Unknown,
        facts: WindowFacts { full_screen: true, ..WindowFacts::default() },
        counters: true,
        samples,
        cadence,
        inputs: input,
        waited: 0,
    }
}

/// The known cases: a game, a video, a still, a process without a device, an idle one, and the
/// reads still needed, each with its verdict.
#[test]
fn each_known_case_gets_its_verdict_and_the_wait_or_gate_it_stops_at() {
    let played = inputs(&[true, true, false, true, true]);
    let quiet = inputs(&[false; 5]);
    let game = [IDLE, DRAW, DRAW, DRAW, DRAW];
    let one_idle = [IDLE, DRAW, IDLE, DRAW, DRAW];
    let cases: [(&str, Series<'_>, Verdict); 10] = [
        ("game", series(&game, Some(SMOOTH), played), Verdict::Game),
        ("one idle scan", series(&one_idle, Some(SMOOTH), played), Verdict::Game),
        ("first read", series(&game[..1], None, quiet), Verdict::NeedsSample),
        ("three scans", series(&game[..4], None, quiet), Verdict::NeedsSample),
        ("counters done", series(&game, None, quiet), Verdict::NeedsProbe),
        ("no device", series(&[NONE, NONE], None, quiet), Verdict::NotYet(Wait::NoDevice)),
        ("idle", series(&[IDLE, IDLE, DRAW, IDLE], None, quiet), Verdict::NotYet(Wait::Idle)),
        ("video", series(&[IDLE, DECODE, DRAW, DECODE], None, quiet), Verdict::NotYet(Wait::Video)),
        ("still", series(&game, Some(STILL), played), Verdict::NotYet(Wait::Still)),
        ("nobody plays yet", series(&game, Some(SMOOTH), quiet), Verdict::NeedsInput),
    ];
    for (name, series, verdict) in cases {
        assert_eq!(judge(&series), verdict, "{name}");
    }
}

/// G3 passes in exclusive full screen and fails when the probe could not run; G4 fails only
/// after the wait for input.
#[test]
fn exclusive_full_screen_passes_g3_a_failed_probe_waits_and_input_fails_only_after_its_wait() {
    let game = [IDLE, DRAW, DRAW, DRAW, DRAW];
    let played = inputs(&[true; 4]);
    assert_eq!(judge(&series(&game, Some(Cadence::Exclusive), played)), Verdict::Game);
    let failed = judge(&series(&game, Some(Cadence::Failed), played));
    assert_eq!(failed, Verdict::NotYet(Wait::Still));
    let mut waited = series(&game, Some(SMOOTH), inputs(&[true, false, true, false, true]));
    waited.waited = INPUT_WAIT - 1;
    assert_eq!(judge(&waited), Verdict::NeedsInput, "three of eight");
    waited.waited = INPUT_WAIT;
    assert_eq!(judge(&waited), Verdict::NoGame(Gate::Input));
    let late = inputs(&[false, false, false, false, true, true, true, true]);
    assert_eq!(judge(&series(&game, Some(SMOOTH), late)), Verdict::Game, "any four of eight");
}

/// G0 before any read: the shell, our own program and an overlay fail for every prior; a
/// maximised window or one with a menu fails only an unknown program.
#[test]
fn window_facts_reject_before_any_read_and_a_store_or_hinted_one_only_by_its_process() {
    let none = Inputs::new();
    let cases = [
        (WindowFacts { shell: true, ..WindowFacts::default() }, Gate::Shell, true),
        (WindowFacts { own: true, ..WindowFacts::default() }, Gate::Own, true),
        (WindowFacts { overlay: true, ..WindowFacts::default() }, Gate::Overlay, true),
        (WindowFacts { maximized: true, ..WindowFacts::default() }, Gate::Maximized, false),
        (WindowFacts { menu: true, ..WindowFacts::default() }, Gate::Menu, false),
    ];
    for (facts, gate, every_prior) in cases {
        for prior in [Prior::Unknown, Prior::Hinted, Prior::Store] {
            let mut s = series(&[], None, none);
            (s.prior, s.facts) = (prior, facts);
            let expected = if every_prior || prior == Prior::Unknown {
                Verdict::NoGame(gate)
            } else {
                Verdict::NeedsSample
            };
            assert_eq!(judge(&s), expected, "{gate:?} for {prior:?}");
        }
    }
}

/// Without counters (fail open) a series skips G1 and G2 and goes to the probe.
#[test]
fn a_series_without_counters_skips_g1_and_g2() {
    let mut s = series(&[], None, Inputs::new());
    s.counters = false;
    assert_eq!(judge(&s), Verdict::NeedsProbe);
    s.cadence = Some(SMOOTH);
    s.inputs = inputs(&[true; 4]);
    assert_eq!(judge(&s), Verdict::Game);
}

/// The retry ladder's waits end in their gates; the others are not retried.
#[test]
fn the_ladder_waits_end_in_their_gates_and_the_window_waits_in_none() {
    let ladder = [
        (Wait::NoDevice, Some(Gate::NoInstance)),
        (Wait::Idle, Some(Gate::Draws)),
        (Wait::Video, Some(Gate::Decodes)),
        (Wait::Still, Some(Gate::Cadence)),
        (Wait::Minimised, None),
        (Wait::Behind, None),
        (Wait::Windowed, None),
        (Wait::BesideGame, None),
        (Wait::Unavailable, None),
    ];
    for (wait, gate) in ladder {
        assert_eq!(wait.ladder_gate(), gate, "{wait:?}");
    }
}

/// A remembered game's start check records after two drawing scans of four, a device that comes
/// up after the first read still passes, and one that cannot reach two any more fails.
#[test]
fn a_start_check_passes_after_two_drawing_scans_and_fails_once_it_cannot_reach_them() {
    let cases: [(&[Sample], Option<bool>); 6] = [
        (&[IDLE], None),
        (&[IDLE, DRAW], None),
        (&[IDLE, DRAW, DRAW], Some(true)),
        (&[NONE, NONE, DRAW, IDLE, DRAW], Some(true)),
        (&[IDLE, IDLE, IDLE], None),
        (&[IDLE, IDLE, IDLE, IDLE], Some(false)),
    ];
    for (samples, expected) in cases {
        assert_eq!(start_check(samples), expected, "{samples:?}");
    }
}
