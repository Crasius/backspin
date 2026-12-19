use super::*;

use HotkeyAction::{Bookmark, SaveClip, SaveShortClip, ToggleRecording, ToggleReplayBuffer};

const F7: u16 = 0x76;
const F8: u16 = 0x77;
const F9: u16 = 0x78;

fn key(modifiers: Modifiers, vk: u16) -> Hotkey {
    Hotkey::key(modifiers, vk)
}

fn mouse(modifiers: Modifiers, button: MouseButton) -> Hotkey {
    Hotkey { modifiers, input: HotkeyInput::Mouse(button) }
}

/// Settings with exactly these bindings; every other action has none.
fn settings(bindings: &[(HotkeyAction, Hotkey)]) -> HotkeySettings {
    HotkeySettings {
        bindings: bindings.iter().map(|&(action, hotkey)| (action, Some(hotkey))).collect(),
    }
}

/// The keys of a game in front, which every key binding holds, as before the keys followed the
/// game.
fn in_front(registered: &Registered, wanted: &HotkeySettings) -> BindingPlan {
    plan_bindings(registered, &Registered::new(), wanted, Focus::InFront)
}

fn registered_after(plan: &BindingPlan, before: &Registered) -> Registered {
    let mut now = before.clone();
    for action in &plan.unregister {
        now.remove(action);
    }
    now.extend(plan.register.iter().copied());
    now
}

/// The bindings tried after `plan`: those it registered and those it probed.
fn tried_after(plan: &BindingPlan, before: &Registered) -> Registered {
    let mut tried = before.clone();
    tried.extend(plan.register.iter().chain(&plan.probe).copied());
    tried
}

fn actions(keys: &[(HotkeyAction, Hotkey)]) -> Vec<HotkeyAction> {
    keys.iter().map(|(action, _)| *action).collect()
}

#[test]
fn the_first_plan_with_the_game_in_front_registers_every_default_key_binding() {
    let plan = in_front(&Registered::new(), &HotkeySettings::default());
    assert!(plan.unregister.is_empty() && plan.duplicates.is_empty() && plan.probe.is_empty());
    assert_eq!(plan.register.len(), HotkeyAction::ALL.len());
    assert!(plan.mouse.is_empty(), "the defaults need no Raw Input");
}

#[test]
fn game_keys_hold_their_registration_only_while_the_game_is_in_front() {
    let wanted = HotkeySettings::default();
    // In the order of the action type, as the maps hold them.
    let game = [SaveClip, SaveShortClip, ToggleRecording, Bookmark];
    // No game: only the replay buffer's key is taken; the game keys are tried once and freed.
    let none = plan_bindings(&Registered::new(), &Registered::new(), &wanted, Focus::NoGame);
    assert_eq!(actions(&none.register), [ToggleReplayBuffer]);
    assert_eq!(actions(&none.probe), game);
    let (registered, tried) =
        (registered_after(&none, &Registered::new()), tried_after(&none, &Registered::new()));
    // The game comes to the front: its keys are registered, the replay buffer's stays as it is.
    let front = plan_bindings(&registered, &tried, &wanted, Focus::InFront);
    assert!(front.unregister.is_empty() && front.probe.is_empty(), "{front:?}");
    assert_eq!(actions(&front.register), game);
    let (registered, tried) = (registered_after(&front, &registered), tried_after(&front, &tried));
    assert_eq!(registered.len(), HotkeyAction::ALL.len());
    // Another program comes to the front: the game keys are freed and not probed again.
    let behind = plan_bindings(&registered, &tried, &wanted, Focus::Behind);
    assert_eq!(behind.unregister, game);
    assert!(behind.register.is_empty() && behind.probe.is_empty(), "{behind:?}");
    let registered = registered_after(&behind, &registered);
    assert_eq!(registered.keys().copied().collect::<Vec<_>>(), [ToggleReplayBuffer]);
    // Nothing changed: nothing to do, so a poll that sees the same focus touches no key.
    let again = plan_bindings(&registered, &tried, &wanted, Focus::Behind);
    assert_eq!(again, BindingPlan::default());
    assert_eq!(plan_bindings(&registered, &tried, &wanted, Focus::NoGame), BindingPlan::default());
}

#[test]
fn a_game_key_changed_while_the_game_is_behind_is_probed_once() {
    let before = settings(&[(SaveClip, key(Modifiers::NONE, F8))]);
    let first = plan_bindings(&Registered::new(), &Registered::new(), &before, Focus::Behind);
    let tried = tried_after(&first, &Registered::new());
    let after = settings(&[(SaveClip, key(Modifiers::CTRL, F8))]);
    let plan = plan_bindings(&Registered::new(), &tried, &after, Focus::Behind);
    assert_eq!(plan.probe, [(SaveClip, key(Modifiers::CTRL, F8))]);
    let tried = tried_after(&plan, &tried);
    let plan = plan_bindings(&Registered::new(), &tried, &after, Focus::Behind);
    assert_eq!(plan, BindingPlan::default());
}

#[test]
fn mouse_bindings_of_game_actions_wait_for_a_game_and_the_replay_buffers_acts_everywhere() {
    let wanted = settings(&[
        (SaveClip, mouse(Modifiers::NONE, MouseButton::X1)),
        (ToggleReplayBuffer, mouse(Modifiers::CTRL, MouseButton::Middle)),
    ]);
    let mouse_with = |focus| {
        let plan = plan_bindings(&Registered::new(), &Registered::new(), &wanted, focus);
        plan.mouse.actions().collect::<Vec<_>>()
    };
    assert_eq!(mouse_with(Focus::NoGame), [ToggleReplayBuffer], "no Raw Input for Save clip");
    // Raw Input takes no button from another program: a running game keeps its mouse bindings,
    // and each press checks the foreground (`acts_now`).
    assert_eq!(mouse_with(Focus::Behind), [SaveClip, ToggleReplayBuffer]);
    assert_eq!(mouse_with(Focus::InFront), [SaveClip, ToggleReplayBuffer]);
}

#[test]
fn a_press_of_a_game_action_acts_only_while_the_game_is_in_front() {
    assert_eq!(Focus::of(None, Some(40)), Focus::NoGame);
    assert_eq!(Focus::of(Some(40), Some(40)), Focus::InFront);
    assert_eq!(Focus::of(Some(40), Some(41)), Focus::Behind, "another program's window");
    assert_eq!(Focus::of(Some(40), None), Focus::Behind, "no foreground window");
    for action in HotkeyAction::ALL {
        let everywhere = action == ToggleReplayBuffer;
        assert!(acts_now(action, Focus::InFront), "{action:?}");
        assert_eq!(acts_now(action, Focus::Behind), everywhere, "{action:?}");
        assert_eq!(acts_now(action, Focus::NoGame), everywhere, "{action:?}");
    }
    assert!(has_game_keys(&HotkeySettings::default()));
    let mouse_only = settings(&[(SaveClip, mouse(Modifiers::NONE, MouseButton::X1))]);
    assert!(!has_game_keys(&mouse_only), "a mouse binding needs no poll");
    assert!(!has_game_keys(&settings(&[(ToggleReplayBuffer, key(Modifiers::NONE, F9))])));
}

#[test]
fn a_settings_change_touches_only_the_changed_bindings() {
    let before = settings(&[
        (SaveClip, key(Modifiers::NONE, F8)),
        (SaveShortClip, key(Modifiers::SHIFT, F8)),
        (Bookmark, key(Modifiers::NONE, F7)),
        (ToggleRecording, key(Modifiers::NONE, F9)),
    ]);
    let registered = registered_after(&in_front(&Registered::new(), &before), &Registered::new());
    // SaveClip moves to Ctrl+F8, Bookmark is cleared, the others stay.
    let after = settings(&[
        (SaveClip, key(Modifiers::CTRL, F8)),
        (SaveShortClip, key(Modifiers::SHIFT, F8)),
        (ToggleRecording, key(Modifiers::NONE, F9)),
    ]);
    let plan = in_front(&registered, &after);
    assert_eq!(plan.unregister, [SaveClip, Bookmark]);
    assert_eq!(plan.register, [(SaveClip, Hotkey::key(Modifiers::CTRL, F8))]);
    assert_eq!(in_front(&registered_after(&plan, &registered), &after), BindingPlan::default());
}

#[test]
fn swapped_keys_are_undone_before_they_are_registered_again() {
    let before =
        settings(&[(SaveClip, key(Modifiers::NONE, F8)), (Bookmark, key(Modifiers::NONE, F7))]);
    let registered = registered_after(&in_front(&Registered::new(), &before), &Registered::new());
    let swapped =
        settings(&[(SaveClip, key(Modifiers::NONE, F7)), (Bookmark, key(Modifiers::NONE, F8))]);
    let plan = in_front(&registered, &swapped);
    assert_eq!(plan.unregister, [SaveClip, Bookmark]);
    assert_eq!(plan.register.len(), 2);
}

#[test]
fn a_binding_two_actions_share_goes_to_the_first_and_the_second_is_reported_taken() {
    let wanted = settings(&[
        (SaveClip, key(Modifiers::NONE, F8)),
        (Bookmark, key(Modifiers::NONE, F8)),
        (SaveShortClip, mouse(Modifiers::NONE, MouseButton::X1)),
        (ToggleRecording, mouse(Modifiers::NONE, MouseButton::X1)),
    ]);
    let plan = in_front(&Registered::new(), &wanted);
    assert_eq!(plan.register, [(SaveClip, Hotkey::key(Modifiers::NONE, F8))]);
    assert_eq!(plan.duplicates, [Bookmark, ToggleRecording]);
    assert_eq!(
        taken_issues(&plan.duplicates),
        [
            HealthIssue::HotkeyTaken { action: "Bookmark".to_owned() },
            HealthIssue::HotkeyTaken { action: "Start/stop recording".to_owned() },
        ]
    );
    // Whatever the focus: the report does not change with every switch of the window.
    for focus in [Focus::NoGame, Focus::Behind] {
        let plan = plan_bindings(&Registered::new(), &Registered::new(), &wanted, focus);
        assert_eq!(plan.duplicates, [Bookmark, ToggleRecording], "{focus:?}");
    }
}

#[test]
fn mouse_bindings_match_their_button_with_the_most_specific_modifiers() {
    let wanted = settings(&[
        (SaveClip, mouse(Modifiers::NONE, MouseButton::X1)),
        (SaveShortClip, mouse(Modifiers::CTRL, MouseButton::X1)),
        (Bookmark, mouse(Modifiers::NONE, MouseButton::Middle)),
    ]);
    let mouse = in_front(&Registered::new(), &wanted).mouse;
    assert!(mouse.needs_keyboard());
    assert_eq!(mouse.action_for(MouseButton::X1, Modifiers::NONE), Some(SaveClip));
    assert_eq!(mouse.action_for(MouseButton::X1, Modifiers::SHIFT), Some(SaveClip));
    assert_eq!(mouse.action_for(MouseButton::X1, Modifiers::CTRL), Some(SaveShortClip));
    let ctrl_shift = Modifiers::CTRL.union(Modifiers::SHIFT);
    assert_eq!(mouse.action_for(MouseButton::X1, ctrl_shift), Some(SaveShortClip));
    assert_eq!(mouse.action_for(MouseButton::X2, Modifiers::NONE), None);
    let pressed: Vec<_> = pressed_buttons(MIDDLE_DOWN | BUTTON_5_DOWN | 0x0001).collect();
    assert_eq!(pressed, [MouseButton::Middle, MouseButton::X2]);
}

/// A recorder log: `Save clip` from the Mouse 4 binding at 15:17:26.070 and again
/// at 15:17:26.171 saved two nearly identical 120 s clips.
#[test]
fn a_second_save_of_one_clip_action_within_a_second_saves_no_second_clip() {
    let at = |ms: i64| Timestamp::from_hns(10_000_000_000 + ms * 10_000);
    let mut repeats = ClipRepeats::default();
    assert_eq!(repeats.admit(SaveClip, at(70)), Ok(()));
    assert_eq!(repeats.admit(SaveClip, at(171)), Err(TimeSpan::from_millis(101)), "the double");
    assert_eq!(repeats.admit(SaveShortClip, at(200)), Ok(()), "another clip action");
    // Measured from the save that acted, not from the press that was skipped.
    assert_eq!(repeats.admit(SaveClip, at(1_069)), Err(TimeSpan::from_millis(999)));
    assert_eq!(repeats.admit(SaveClip, at(1_070)), Ok(()), "a second after the first save");
    // Toggles and bookmarks are not clips: each press acts.
    for action in [ToggleRecording, ToggleReplayBuffer, Bookmark] {
        assert_eq!(repeats.admit(action, at(1_100)), Ok(()), "{action:?}");
        assert_eq!(repeats.admit(action, at(1_150)), Ok(()), "{action:?}");
    }
}

#[test]
fn modifier_tracking_keeps_left_and_right_apart_and_skips_fake_shift() {
    let mut keys = ModifierKeys::default();
    keys.on_key(VK_SHIFT, 0x2A, 0);
    keys.on_key(VK_SHIFT, SCAN_RIGHT_SHIFT, 0);
    keys.on_key(VK_SHIFT, 0x2A, KEY_BREAK);
    assert_eq!(keys.held(), Modifiers::SHIFT, "the right Shift is still down");
    keys.on_key(VK_SHIFT, SCAN_RIGHT_SHIFT, KEY_BREAK);
    keys.on_key(VK_SHIFT, 0x2A, KEY_E0);
    assert_eq!(keys.held(), Modifiers::NONE, "Num Lock's fake Shift is not a press");
    keys.on_key(VK_CONTROL, 0x1D, KEY_E0);
    keys.on_key(VK_MENU, 0x38, 0);
    assert_eq!(keys.held(), Modifiers::CTRL.union(Modifiers::ALT));
    keys.on_key(VK_CONTROL, 0x1D, KEY_BREAK);
    assert_eq!(keys.held(), Modifiers::CTRL.union(Modifiers::ALT), "left Ctrl was never down");
    keys.on_key(VK_CONTROL, 0x1D, KEY_E0 | KEY_BREAK);
    keys.on_key(0x41, 0x1E, 0);
    assert_eq!(keys.held(), Modifiers::ALT);
}

#[test]
fn hotkey_ids_round_trip_and_unknown_ids_map_to_nothing() {
    for action in HotkeyAction::ALL {
        assert_eq!(action_for_id(hotkey_id(action)), Some(action));
    }
    assert_eq!(action_for_id(0), None);
    assert_eq!(action_for_id(99), None);
}
