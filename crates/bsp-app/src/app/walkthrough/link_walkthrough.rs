//! A clip's public link in the library, with the add-on in memory: "Share link" stands under Play and
//! shares in the quality the add-on suggests, the others stand beside it, the clip's card names each
//! step of the job, the menu stops it, and the address the job ends with is on the clipboard with
//! the toast that says so and opens it. The card then carries the link's mark. On a selection the clicked clip
//! alone is shared.

use std::sync::Arc;

use bsp_addon::message::action::{Action, COPY_LINK, Choice, Does, SHARE_LINK, STOP_SHARING};
use bsp_addon::message::{ClipLink, Doing, FromAddon, Links, Outcome, Progress, Step, ToAddon};
use bsp_model::ids::ClipId;
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_base::platform::opened_links;
use ui_theme::test_support::shots;
use ui_theme::toasts::Severity;

use super::addons_walkthrough::{ready_with, with_copy};
use super::{Clip, Stage, World, shots_on};
use crate::app::addons::fake::{self, FakeDial};

const SHARE: &str = "Share link";
const LINK: &str = "https://example.com/s/abc";
const NOTE: &str = "Original quality may not play on older devices.";

/// "Share link" with the qualities beside it, Balanced suggested.
fn entry() -> Action {
    let choice = |id: &str, label: &str, detail: &str| Choice {
        id: id.to_owned(),
        label: label.to_owned(),
        destructive: false,
        suggested: id == "balanced",
        detail: Some(detail.to_owned()),
    };
    Action {
        id: SHARE_LINK.to_owned(),
        label: SHARE.to_owned(),
        icon: None,
        disabled: None,
        does: Does::Picks {
            note: Some(NOTE.to_owned()),
            choices: vec![
                choice("original", "Original quality", "1440p120 · 212 MB"),
                choice("high", "High", "1440p120 · 101 MB"),
                choice("balanced", "Balanced", "1080p60 · 41 MB"),
                choice("small", "Small", "1080p60 · 21 MB"),
            ],
        },
    }
}

/// The add-on in memory: every clip can be shared, in an app that copies a job's text.
fn sharing_dial() -> Arc<FakeDial> {
    FakeDial::new(Arc::new(|message: &ToAddon| match message {
        ToAddon::Hello { .. } => vec![FromAddon::Welcome {
            contract: bsp_addon::CONTRACT,
            manifest: Box::new(fake::manifest("cloud-s3")),
        }],
        ToAddon::ClipActions { ask, clips, copies_text: true, .. } => {
            fake::offers(*ask, clips, |_| Some(vec![entry()]))
        }
        ToAddon::Watch { on: true } => {
            vec![FromAddon::Links(Links { can_share: true, clips: Vec::new() })]
        }
        ToAddon::Cancel { job } => {
            vec![FromAddon::Failed { job: *job, sentence: "No link was made.".to_owned() }]
        }
        _ => Vec::new(),
    }))
}

fn open_menu(stage: &mut Stage) {
    stage.harness.get_by_label_contains("Round 2,").click_secondary();
    stage.settle();
}

/// Shares the clip as Small, or with a click on the entry itself; the job's number once it runs.
fn share(stage: &mut Stage, clip: &str, as_small: bool) -> u64 {
    open_menu(stage);
    if as_small {
        stage.harness.get_by_role_and_label(Role::MenuItem, SHARE).hover();
        stage.settle();
        stage.harness.get_by_role_and_label(Role::MenuItemCheckBox, "Balanced").hover();
        stage.settle();
        shoot(stage, "share-menu");
        stage.harness.get_by_role_and_label(Role::MenuItemCheckBox, "Small").click();
    } else {
        stage.harness.get_by_role_and_label(Role::MenuItem, SHARE).click();
    }
    stage.until("the job to run", |app| app.addons.job_on(clip).is_some());
    stage.settle();
    stage.harness.state().addons.job_on(clip).unwrap().1
}

fn shoot(stage: &mut Stage, name: &str) {
    if !shots_on() {
        return;
    }
    for (theme, suffix) in [(Theme::Light, "-light"), (Theme::Dark, "")] {
        ui_theme::theme::activate(&stage.harness.ctx, theme);
        stage.settle();
        let path = shots::save(&mut stage.harness, &format!("{name}{suffix}")).unwrap();
        assert!(path.is_some_and(|path| path.is_file()));
    }
}

fn toasts(stage: &Stage) -> Vec<(Severity, String)> {
    let standing = stage.harness.state().toasts.standing();
    standing.map(|toast| (toast.severity(), toast.text().to_owned())).collect()
}

#[test]
fn a_link_is_asked_for_shown_on_the_card_and_copied_when_it_is_there() {
    let world = World::new("link-made");
    let _entry = with_copy(&world);
    let _other = Clip::new(3).write(&world.scratch.paths());
    let dial = sharing_dial();
    let mut stage = ready_with(world, &dial);
    let clip = ClipId::from_u128(2).to_string();
    stage.harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    stage.settle();
    let job = share(&mut stage, &clip, true);
    let sent = dial.sent().into_iter().filter_map(|sent| match sent {
        ToAddon::Invoke { action, clip, choice, .. } => Some((action, clip, choice)),
        _ => None,
    });
    let wanted = (SHARE_LINK.to_owned(), Some(clip.clone()), Some("small".to_owned()));
    assert_eq!(sent.collect::<Vec<_>>(), [wanted], "the clicked clip alone");

    for (at, does, total, said) in [
        (1, Doing::Encoding, 100, "re-encoding the video: 42 %"),
        (2, Doing::Uploading, 100, "uploading: 42 %"),
        (3, Doing::Linking, 0, "creating the link"),
    ] {
        let (progress, step) =
            (Progress { done: total * 42 / 100, total }, Some(Step { does, at, of: 3 }));
        dial.push(FromAddon::Progress { job, progress, step });
        stage.settle();
        let wanted = format!(", sharing, step {at} of 3: {said}");
        assert!(card_says(&stage).contains(&wanted), "{}", card_says(&stage));
        shoot(&mut stage, &format!("share-step-{at}"));
    }

    let sentence = Some("Link copied.".to_owned());
    let copies = Some(LINK.to_owned());
    dial.push(FromAddon::Done { job, outcome: Outcome::Nothing, sentence, copies });
    let mut clipboard = Vec::new();
    while toasts(&stage).is_empty() {
        stage.wakes.drain();
        stage.harness.step();
        let commands = &stage.harness.output().platform_output.commands;
        clipboard.extend(commands.iter().filter_map(|command| match command {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        }));
    }
    assert_eq!(clipboard, [LINK], "the address is on the clipboard");
    assert_eq!(toasts(&stage), [(Severity::Success, "Link copied.".to_owned())]);
    stage.settle();
    shoot(&mut stage, "share-toast");
    stage.harness.get_by_role_and_label(Role::Button, "Open link").click();
    stage.settle();
    assert_eq!(opened_links(), [LINK], "the toast opens the link");
    let shared = "shared: anyone with the link can watch it";
    assert!(!card_says(&stage).contains(shared));
    let link = |blocked| ClipLink { clip: clip.clone(), blocked };
    dial.push(FromAddon::Links(Links { can_share: true, clips: vec![link(false)] }));
    stage.settle();
    assert!(card_says(&stage).contains(shared), "{}", card_says(&stage));
    shoot(&mut stage, "share-copied");
    dial.push(FromAddon::Links(Links { can_share: true, clips: vec![link(true)] }));
    stage.settle();
    assert!(card_says(&stage).contains("its link was blocked"), "{}", card_says(&stage));
}

/// The entries about the link stand under Play from the menu's first frame and can be picked:
/// nothing below them moves when the add-on answers.
#[test]
fn the_menus_share_entries_stand_under_play_before_the_add_on_answers() {
    let world = World::new("link-places");
    let _entry = with_copy(&world);
    let dial = FakeDial::new(Arc::new(|message: &ToAddon| match message {
        ToAddon::Hello { .. } => vec![FromAddon::Welcome {
            contract: bsp_addon::CONTRACT,
            manifest: Box::new(fake::manifest("cloud-s3")),
        }],
        ToAddon::Watch { on: true } => {
            let clip = ClipId::from_u128(2).to_string();
            let clips = vec![ClipLink { clip, blocked: false }];
            vec![FromAddon::Links(Links { can_share: true, clips })]
        }
        _ => Vec::new(),
    }));
    let mut stage = ready_with(world, &dial);
    stage.harness.get_by_label_contains("Round 2,").click_secondary();
    stage.harness.run_steps(4);
    let (ask, clips) = dial
        .sent()
        .into_iter()
        .find_map(|sent| match sent {
            ToAddon::ClipActions { ask, clips, .. } => Some((ask, clips)),
            _ => None,
        })
        .unwrap();
    let tops = |stage: &Stage| {
        ["Play", "Copy link", "Stop sharing", "Select"].map(|label| {
            let item = stage.harness.get_by_role_and_label(Role::MenuItem, label);
            (item.rect().top(), item.accesskit_node().is_disabled())
        })
    };
    let before = tops(&stage);
    assert!(before.is_sorted_by(|a, b| a.0 < b.0), "{before:?}");
    assert_eq!(before.map(|(_, rests)| rests), [false; 4]);
    let entry = |id: &str, label: &str| Action {
        id: id.to_owned(),
        label: label.to_owned(),
        does: Does::Runs,
        ..entry()
    };
    for message in fake::offers(ask, &clips, |_| {
        Some(vec![entry(COPY_LINK, "Copy link"), entry(STOP_SHARING, "Stop sharing")])
    }) {
        dial.push(message);
    }
    stage.settle();
    let after = tops(&stage);
    assert_eq!(after.map(|(top, _)| top), before.map(|(top, _)| top), "nothing moved");
    assert!(after.iter().all(|(_, rests)| !rests), "{after:?}");
    shoot(&mut stage, "share-menu-linked");
}

/// Regression ("One moment." on a resting entry): a click on "Share link" before the add-on
/// answered for the clip shares it, in the quality of the add-on's settings.
#[test]
fn a_clip_is_shared_before_the_add_on_answers() {
    let world = World::new("link-at-once");
    let _entry = with_copy(&world);
    let dial = FakeDial::new(Arc::new(|message: &ToAddon| match message {
        ToAddon::Hello { .. } => vec![FromAddon::Welcome {
            contract: bsp_addon::CONTRACT,
            manifest: Box::new(fake::manifest("cloud-s3")),
        }],
        ToAddon::Watch { on: true } => {
            vec![FromAddon::Links(Links { can_share: true, clips: Vec::new() })]
        }
        _ => Vec::new(),
    }));
    let mut stage = ready_with(world, &dial);
    let clip = ClipId::from_u128(2).to_string();
    stage.harness.get_by_label_contains("Round 2,").click_secondary();
    stage.harness.run_steps(4);
    shoot(&mut stage, "share-at-once");
    stage.harness.get_by_role_and_label(Role::MenuItem, SHARE).click();
    stage.until("the job to run", |app| app.addons.job_on(&clip).is_some());
    let sent = dial.sent();
    let told = sent.iter().find_map(|sent| match sent {
        ToAddon::ClipActions { video, .. } => Some(video.is_some()),
        _ => None,
    });
    assert_eq!(told, Some(true), "the add-on is told where the clip lies");
    let picked = sent.into_iter().find_map(|sent| match sent {
        ToAddon::Invoke { action, clip, choice, .. } => Some((action, clip, choice)),
        _ => None,
    });
    assert_eq!(picked, Some((SHARE_LINK.to_owned(), Some(clip), None)));
}

/// What a screen reader hears of the card of clip 2.
fn card_says(stage: &Stage) -> String {
    let card = stage.harness.get_by_label_contains("Round 2,");
    card.accesskit_node().label().unwrap_or_default()
}

#[test]
fn a_link_that_is_being_made_stops_from_the_clips_menu() {
    let world = World::new("link-stopped");
    let _entry = with_copy(&world);
    let dial = sharing_dial();
    let mut stage = ready_with(world, &dial);
    let clip = ClipId::from_u128(2).to_string();
    let job = share(&mut stage, &clip, false);
    open_menu(&mut stage);
    stage.harness.get_by_role_and_label(Role::MenuItem, "Stop making the link").click();
    stage.until("the job to end", |app| app.addons.job_on(&clip).is_none());
    assert!(dial.sent().contains(&ToAddon::Cancel { job }));
    stage.settle();
    assert_eq!(toasts(&stage), [(Severity::Info, "No link was made.".to_owned())]);
}
