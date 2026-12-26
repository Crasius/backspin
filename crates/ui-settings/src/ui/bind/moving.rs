//! Storage's "Move clips": the clips of one storage place go to another (`crate::Moving`, plain
//! data of the shell's, which also carries out what the user asks). The card is there while two
//! places are on, or while a move is.
//!
//! - **Before a move** ([`plan`]): from where, to where, whether the copies stay, and how much
//!   that is. Start is there only when the move can start; what is in the way stands under it. A
//!   move that deletes asks first, with the focus on Cancel.
//! - **While it runs and once it ended** ([`run`]): how far it is with its button, what it does
//!   now or why it waits, with the way out where the user has one, and the clips that failed.

use bsp_i18n::{Text, t, text};
use egui::{Id, Ui};
use ui_theme::theme::tokens;
use ui_widgets::controls::chips::Tone;
use ui_widgets::layout::dialog::{self, Answer, Focus, Question};

use super::super::card::{Card, Words};
use super::super::controls;
use crate::logic::lists::Choices;
use crate::page::{Action, MoveAsked, MovePlan, MoveRun, Moving, PlaceTone, SettingsPage};

const KEEP: [Text; 2] = [text!("move.keep"), text!("move.delete")];

/// Whether the card is there.
pub(crate) fn is_shown(page: &SettingsPage) -> bool {
    page.places.moving.shown.is_some()
}

/// The card's rows (module doc).
pub(crate) fn row(ui: &mut Ui, page: &mut SettingsPage, card: &mut Card) {
    let asked = match &page.places.moving.shown {
        None => None,
        Some(Moving::Plan(shown)) => {
            let asked = plan(ui, card, shown);
            if asked == Some(MoveAsked::Start) && shown.is_delete {
                page.places.moving.asking = Some(true);
                None
            } else {
                asked.or_else(|| confirm(ui, shown, &mut page.places.moving.asking))
            }
        }
        Some(Moving::Run(shown)) => run(ui, card, shown),
    };
    if let Some(asked) = asked {
        page.request(Action::Move(asked));
    }
}

fn plan(ui: &mut Ui, card: &mut Card, plan: &MovePlan) -> Option<MoveAsked> {
    let mut pick = |ui: &mut Ui, label: &str, at: usize| {
        let entries: Vec<(String, &'static str)> =
            plan.places.iter().map(|(_, name)| (name.clone(), "")).collect();
        let current = entries.get(at).map(|(name, _)| name.clone()).unwrap_or_default();
        let choices = Choices { current, entries, selected: Some(at) };
        let picked = card.row(ui, Words::new(label, None), tokens::SETTINGS_ROW, |ui, id| {
            controls::dropdown(ui, &choices, (label, id), tokens::PANEL_DROPDOWN_WIDTH)
        })?;
        plan.places.get(picked).map(|(id, _)| id.clone())
    };
    let mut asked = pick(ui, t!("move.from"), plan.from).map(MoveAsked::From);
    asked = pick(ui, t!("move.to"), plan.to).map(MoveAsked::To).or(asked);
    let name = |at: usize| plan.places.get(at).map_or("", |(_, name)| name.as_str());
    let copies = t!("move.copies", place = name(plan.from));
    let hint = plan.is_delete.then(|| t!("move.checked", place = name(plan.to)));
    let words = Words::new(&copies, hint.as_deref());
    let picked = card.row(ui, words, tokens::SETTINGS_ROW, |ui, _| {
        controls::segments(ui, &KEEP.map(Text::get), usize::from(plan.is_delete))
    });
    asked = picked.map(|at| MoveAsked::Delete(at == 1)).or(asked);
    let hint = plan.can_start.then_some(t!("move.when"));
    let words = Words::new(&plan.amount, hint);
    let starts = card.row(ui, words, tokens::SETTINGS_ROW, |ui, _| {
        plan.can_start && controls::button(ui, t!("button.start"), t!("move.start"))
    });
    if let Some(warning) = &plan.warning {
        card.line(ui, warning, Tone::Warning, None);
    }
    if starts { Some(MoveAsked::Start) } else { asked }
}

/// The question before a move that deletes, while it stands (`asking`: whether it is new).
fn confirm(ui: &Ui, plan: &MovePlan, asking: &mut Option<bool>) -> Option<MoveAsked> {
    let is_new = (*asking)?;
    let lines: Vec<&str> = plan.question.iter().map(String::as_str).collect();
    let (title, lines) = lines.split_first()?;
    let question = Question {
        id: Id::unique("move clips question"),
        title,
        lines,
        yes: t!("move.yes"),
        is_destructive: true,
        focus: Focus::No,
        is_new,
    };
    let answer = dialog::ask(ui.ctx(), &question);
    *asking = (answer == Answer::Open).then_some(false);
    (answer == Answer::Yes).then_some(MoveAsked::Start)
}

fn run(ui: &mut Ui, card: &mut Card, run: &MoveRun) -> Option<MoveAsked> {
    let mut asked = None;
    let words = Words::new(&run.title, Some(&run.places));
    card.row(ui, words, tokens::SETTINGS_ROW, |ui, _| {
        controls::bar(ui, run.fraction, &run.amount, t!("move.moved"));
    });
    for line in &run.lines {
        let tone = match line.tone {
            PlaceTone::Good => Tone::Success,
            PlaceTone::Quiet => Tone::Neutral,
            PlaceTone::Warning => Tone::Warning,
        };
        let fix = line.fix.as_ref().map(|(label, name, _)| (*label, Some(name.as_str())));
        if card.line(ui, &line.words, tone, fix) {
            asked = line.fix.as_ref().map(|(.., asked)| asked.clone());
        }
    }
    asked
}
