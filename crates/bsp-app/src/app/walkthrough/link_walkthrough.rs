//! A clip's public link in the library, with the add-on in memory: "Share link" lists the
//! qualities with the focus on the one the add-on suggests, the clip's card shows how far the link is, the menu
//! stops it, and the address the job ends with is on the clipboard with the toast that says so. On
//! a selection the clicked clip alone is shared.

use std::sync::Arc;

use bsp_addon::message::action::{Action, Choice, Does, SHARE_LINK};
use bsp_addon::message::{FromAddon, Outcome, Progress, ToAddon};
use bsp_model::ids::ClipId;
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::shots;
use ui_theme::toasts::Severity;

use super::addons_walkthrough::{ready_with, with_copy};
use super::{Clip, Stage, World, shots_on};
use crate::app::addons::fake::{self, FakeDial};

const LINK: &str = "https://example.com/s/abc";
const QUESTION: &str = "Anyone with the link can watch this clip in a browser until you stop \
                        sharing. Original quality may not play on older devices. Balanced and \
                        Small play on every phone and PC.";

/// "Share link" with its question, the original suggested.
fn entry() -> Action {
    let choice = |id: &str, label: &str, detail: &str| Choice {
        id: id.to_owned(),
        label: label.to_owned(),
        destructive: false,
        suggested: id == "original",
        detail: Some(detail.to_owned()),
    };
    Action {
        id: SHARE_LINK.to_owned(),
        label: "Share link".to_owned(),
        icon: None,
        disabled: None,
        does: Does::Confirms {
            title: "Share this clip?".to_owned(),
            text: QUESTION.to_owned(),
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
        ToAddon::ClipActions { ask, clips, copies_text: true } => {
            fake::offers(*ask, clips, |_| Some(vec![entry()]))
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

/// Shares the clip as Small, by the keyboard; the job's number once it runs.
fn share(stage: &mut Stage, clip: &str) -> u64 {
    open_menu(stage);
    shoot(stage, "share-menu");
    stage.harness.get_by_role_and_label(Role::MenuItem, "Share link").click();
    stage.settle();
    shoot(stage, "share-question");
    // The original has the focus, so Up goes round to the last.
    stage.harness.key_press(egui::Key::ArrowUp);
    stage.settle();
    stage.harness.key_press(egui::Key::Enter);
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
    let job = share(&mut stage, &clip);
    let sent = dial.sent().into_iter().filter_map(|sent| match sent {
        ToAddon::Invoke { action, clip, choice, .. } => Some((action, clip, choice)),
        _ => None,
    });
    let wanted = (SHARE_LINK.to_owned(), Some(clip.clone()), Some("small".to_owned()));
    assert_eq!(sent.collect::<Vec<_>>(), [wanted], "the clicked clip alone");

    dial.push(FromAddon::Progress { job, progress: Progress { done: 42, total: 100 } });
    stage.settle();
    let card = stage.harness.get_by_label_contains("Round 2,");
    let said = card.accesskit_node().label().unwrap_or_default();
    assert!(said.contains(", making the link: 42 %"), "{said}");
    shoot(&mut stage, "share-making");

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
    shoot(&mut stage, "share-copied");
}

#[test]
fn a_link_that_is_being_made_stops_from_the_clips_menu() {
    let world = World::new("link-stopped");
    let _entry = with_copy(&world);
    let dial = sharing_dial();
    let mut stage = ready_with(world, &dial);
    let clip = ClipId::from_u128(2).to_string();
    let job = share(&mut stage, &clip);
    open_menu(&mut stage);
    stage.harness.get_by_role_and_label(Role::MenuItem, "Stop making the link").click();
    stage.until("the job to end", |app| app.addons.job_on(&clip).is_none());
    assert!(dial.sent().contains(&ToAddon::Cancel { job }));
    stage.settle();
    assert_eq!(toasts(&stage), [(Severity::Info, "No link was made.".to_owned())]);
}
