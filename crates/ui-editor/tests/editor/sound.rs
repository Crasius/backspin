//! What the user hears and each track's mix: the control row's volume and mute set the listening
//! level and never a track's mix, the speeds set the pace of the clock, the side panel's switch and
//! volume per track set the mix and carry over, and Space plays with a switch focused while Enter
//! still presses it.

use bsp_model::clip::AudioTrackKind;
use bsp_model::time::TimeSpan;
use bsp_testkit::Watchdog;
use egui::Key;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_editor::{EditorAction, Labels, TrackLevel};
use ui_player::{Listening, Player, PlayerState, Speed, gain};

use crate::DEADLINE;
use crate::fixture;
use crate::rig::Rig;

/// Every track at full volume and unmuted: the clip's mix as it opened.
fn mix_untouched(player: &Player) -> bool {
    player.tracks().iter().all(|track| track.volume.to_bits() == 1.0_f32.to_bits() && !track.muted)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

fn sliders(rig: &Rig) -> Vec<String> {
    let all = rig.harness.query_all_by_role(Role::Slider);
    all.filter_map(|node| node.accesskit_node().label()).collect()
}

#[test]
fn the_volume_and_its_mute_set_the_listening_gain_and_leave_the_tracks_mix() {
    let _watchdog = Watchdog::new("listening volume", DEADLINE);
    let mut rig = Rig::open("listening", Labels::Off);
    let listening = |rig: &Rig| rig.shell().editor().player().listening();
    let heard = |rig: &Rig| rig.shell().editor().player().listening_gain();
    assert_eq!(listening(&rig), Listening::default());
    let volume = rig.harness.get_by_role_and_label(Role::Slider, "Volume");
    assert_eq!(volume.rect().width(), ui_widgets::controls::slider::VOLUME_WIDTH, "120 wide");
    assert_eq!(volume.accesskit_node().numeric_value(), Some(100.0), "spoken in percent");

    rig.harness.get_by_role_and_label(Role::Button, "Mute (M)").click();
    rig.harness.run_steps(2);
    assert!(listening(&rig).muted && heard(&rig) == 0.0, "muted: nothing heard");
    assert!(mix_untouched(rig.shell().editor().player()), "the tracks' mix stays");
    assert!(rig.harness.query_by_role_and_label(Role::Button, "Unmute (M)").is_some());
    // M unmutes at the volume it had.
    rig.press(Key::M);
    assert_eq!(listening(&rig), Listening::default());

    // Down twice, Up once: 5 % a step, on the cubic curve of the tracks' volumes.
    for key in [Key::ArrowDown, Key::ArrowDown, Key::ArrowUp] {
        rig.press(key);
    }
    assert!(near(listening(&rig).volume, 0.95), "{:?}", listening(&rig));
    assert!(near(heard(&rig), gain(0.95, false)));
    assert!(mix_untouched(rig.shell().editor().player()));
    // A step while muted unmutes, as the web's video players do.
    rig.press(Key::M);
    rig.press(Key::ArrowDown);
    assert!(!listening(&rig).muted && near(listening(&rig).volume, 0.9));

    // The focused slider keeps the arrows: one step, not two.
    rig.harness.get_by_role_and_label(Role::Slider, "Volume").focus();
    rig.harness.run_steps(2);
    rig.harness.key_press(Key::ArrowUp);
    rig.harness.run_steps(2);
    assert!(near(listening(&rig).volume, 0.95), "{:?}", listening(&rig));
    let node = rig.harness.get_by_role_and_label(Role::Slider, "Volume");
    assert_eq!(node.accesskit_node().numeric_value(), Some(95.0));
    assert!(mix_untouched(rig.shell().editor().player()));
}

#[test]
fn the_speeds_and_the_angle_keys_set_the_speed_the_clock_runs_at() {
    let _watchdog = Watchdog::new("playback speed", DEADLINE);
    let mut rig = Rig::open("speed", Labels::Off);
    rig.harness.get_by_role_and_label(Role::RadioButton, "1.5\u{d7}").click();
    rig.harness.run_steps(2);
    assert_eq!(rig.shell().editor().player().speed(), Speed::from_percent(150).unwrap());

    // Space plays at the chosen speed: 400 ms of the injected clock are 600 ms of the clip.
    rig.press(Key::Space);
    rig.started();
    let from = rig.shell().editor().player().position();
    rig.clock.advance(TimeSpan::from_millis(400));
    rig.harness.step();
    let player = rig.shell().editor().player();
    assert_eq!(player.state(), PlayerState::Playing);
    assert_eq!(player.position() - from, TimeSpan::from_millis(600));

    // ">" twice: 2 times, the fastest, and it stays there; the clock follows with the next
    // picture.
    for _ in 0..2 {
        rig.harness.event(egui::Event::Text(">".to_owned()));
        rig.harness.step();
    }
    rig.started();
    let player = rig.shell().editor().player();
    assert_eq!(player.speed(), Speed::ALL[6]);
    assert_eq!(player.state(), PlayerState::Playing, "the play goes on");
    let from = player.position();
    rig.clock.advance(TimeSpan::from_millis(200));
    rig.harness.step();
    assert_eq!(rig.shell().editor().player().position() - from, TimeSpan::from_millis(400));

    // "<" down to a quarter: no sound.
    for _ in 0..6 {
        rig.harness.event(egui::Event::Text("<".to_owned()));
        rig.harness.step();
    }
    let player = rig.shell().editor().player();
    assert_eq!(player.speed(), Speed::ALL[0]);
    assert!(!player.sounds());
    assert_eq!(rig.shell().editor().playback().speed, Speed::ALL[0], "kept for the next clips");
}

/// The speeds keep the arrows while one has the focus: they choose the speed beside it, and
/// Left and Right do not open another clip.
#[test]
fn a_focused_speed_keeps_the_arrow_keys() {
    let _watchdog = Watchdog::new("speed arrows", DEADLINE);
    let mut rig = Rig::open("speed-arrows", Labels::Off);
    rig.harness.get_by_role_and_label(Role::RadioButton, "1\u{d7}").focus();
    rig.harness.run_steps(2);
    rig.harness.key_press(Key::ArrowRight);
    rig.harness.run_steps(2);
    assert_eq!(rig.shell().editor().player().speed(), Speed::from_percent(150).unwrap());
    assert!(!rig.took(|action| matches!(action, EditorAction::Open(_))));
}

#[test]
fn each_tracks_switch_and_volume_set_its_mix_and_carry_over() {
    let _watchdog = Watchdog::new("track mix", DEADLINE);
    let mut rig = Rig::open("tracks", Labels::Off);
    rig.harness.get_by_role_and_label(Role::Switch, "Game").click();
    rig.harness.run_steps(2);
    assert!(rig.shell().editor().player().tracks()[0].muted, "the game track is off");

    rig.harness.get_by_role_and_label(Role::Slider, "Microphone volume").focus();
    rig.harness.step();
    rig.harness.key_press(Key::ArrowLeft);
    rig.harness.run_steps(2);
    let volume = rig.shell().editor().player().tracks()[1].volume;
    assert!((volume - 0.95).abs() < 1e-4, "{volume}");
    assert_eq!(rig.shell().editor().player().position(), TimeSpan::ZERO, "the arrow stayed");
    assert!(!rig.took(|action| matches!(action, EditorAction::Open(_))));
    let kept = rig.shell().editor().levels();
    let game = TrackLevel { kind: AudioTrackKind::Game, volume: 1.0, muted: true };
    assert!(kept.contains(&game), "{kept:?}");

    let entry = fixture::clip_entry_of(rig.dir.path(), "Game only", 9, &[AudioTrackKind::Game]);
    rig.open_entry(entry);
    rig.harness.run_steps(2);
    assert!(rig.shell().editor().player().tracks()[0].muted, "the level carried over");
    let shown = ["Position in the clip", "Volume", "Game volume"];
    assert_eq!(sliders(&rig), shown, "a clip without a microphone");
}

/// Space plays and pauses wherever the focus is (amending UI-02 for the stage): with a track's
/// switch focused, the switch does not take it; Enter still presses it.
#[test]
fn space_plays_with_a_switch_focused_and_enter_still_presses_it() {
    let _watchdog = Watchdog::new("space on a switch", DEADLINE);
    let mut rig = Rig::open("space-switch", Labels::Off);
    rig.harness.get_by_role_and_label(Role::Switch, "Game").click();
    rig.harness.run_steps(2);
    rig.harness.get_by_role_and_label(Role::Switch, "Game").focus();
    rig.harness.run_steps(2);
    assert!(rig.shell().editor().player().tracks()[0].muted);
    rig.press(Key::Space);
    let player = rig.shell().editor().player();
    assert_eq!(player.state(), PlayerState::Playing, "Space plays, not the focused switch");
    assert!(player.tracks()[0].muted, "the switch was not pressed");
    rig.press(Key::Space);
    assert_eq!(rig.shell().editor().player().state(), PlayerState::Ready, "and pauses");
    rig.harness.key_press(Key::Enter);
    rig.harness.run_steps(2);
    assert!(!rig.shell().editor().player().tracks()[0].muted, "Enter presses the switch");
}
