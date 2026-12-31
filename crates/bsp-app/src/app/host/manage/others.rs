//! Where one add-on needs another (`bsp_store::packages::needs`): the question before a switch that
//! concerns others too, and what the Add-ons page says of them.
//!
//! - **On.** Who needs others that are off asks first: whom it needs and what for, and under that,
//!   folded up, what each of those may do. A yes switches all of them on, whom it needs first.
//! - **One that is not here**, or too old, is loaded first ([`super::updates`]): the question says
//!   how much that is, and comes again once it is here, with what that one may do. When nobody can
//!   have it, there is nothing to ask: it says so, and the switch stays off.
//! - **Off.** While others that work need it, the question says who rests then.
//! - **Else** a switch is a switch, and so is "Switch it on" at a row that rests for one other alone:
//!   its line says already what the question would.
//! - **Goes well with.** That line stands in the details, and they open by themselves when the user
//!   switches the add-on on and the other one is not there: once for each while the app runs.

use std::collections::{BTreeMap, BTreeSet};

use backspin_contract::link::{AddonState, Condition, Looks, Step, Updates};
use backspin_contract::package::{Lack, Other, Rests};
use bsp_i18n::t;
use bsp_model::units::ByteSize;
use bsp_store::packages::needs::{self, Stands};
use egui::{Context, Id, Ui};
use ui_widgets::controls::buttons::Button;
use ui_widgets::layout::dialog;
use ui_widgets::layout::panel::{self, card};

use super::list::Asked;
use super::rules::{Told, sentence};
use super::updates::ToHave;
use super::{details, list, updates};
use crate::app::App;

/// The question, and whose details opened by themselves.
#[derive(Default)]
pub struct Switches {
    asking: Option<Asking>,
    /// The question that comes again once what it waits for is here.
    later: Option<Later>,
    opened: BTreeSet<String>,
}

struct Later {
    /// The add-on to switch on then.
    id: String,
    waits: Waits,
    /// Whether that began: a failure from before is no answer.
    is_going: bool,
}

enum Waits {
    /// For what there is.
    Look,
    /// For this add-on.
    Install(String),
}

/// The question that stands.
struct Asking {
    title: String,
    lines: Vec<String>,
    /// What a yes switches, in this order.
    ids: Vec<String>,
    /// What a yes does instead, before the question comes again.
    before: Option<Later>,
    is_on: bool,
    /// What the yes is called; none where nothing can be done, and all there is to do is to close it.
    yes: Option<String>,
    /// Those that come on along with it.
    along: Vec<AddonState>,
    /// Whose rights are open.
    open: Option<String>,
    is_new: bool,
}

impl Switches {
    /// Whether the question stands over the page.
    pub fn is_asking(&self) -> bool {
        self.asking.is_some()
    }

    /// What the question waited for does not come: the host is gone, or the user does not want it.
    pub fn forget(&mut self) {
        self.later = None;
    }
}

/// How the add-ons stand to each other.
pub fn stands<'a>(addons: impl IntoIterator<Item = &'a AddonState>) -> Vec<Stands<'a>> {
    let stands = addons.into_iter().map(|own| Stands {
        package: &own.package,
        is_usable: own.rests.is_some() || !matches!(own.condition, Condition::Cannot(_)),
        is_on: own.is_on,
        is_ours: own.is_ours,
    });
    stands.collect()
}

/// Switches the add-on `id`, after the question where it concerns others too (module doc).
pub fn switch(app: &mut App, ctx: &Context, id: &str, is_on: bool) {
    let (addons, updates) = (app.host.places.addons(), app.host.places.updates());
    let asking = if is_on { asks_on(&addons, id, &updates) } else { asks_off(&addons, id) };
    match asking {
        // One that is on and rests for one other alone.
        Some(asking) if is_on && asking.ids.len() == 2 && is_there(&addons, id) => {
            carry_out(app, ctx, (&asking.ids[..1], true));
        }
        Some(asking) => app.host.switches.asking = Some(asking),
        None => carry_out(app, ctx, (&[id.to_owned()], is_on)),
    }
}

fn carry_out(app: &mut App, ctx: &Context, (ids, is_on): (&[String], bool)) {
    for id in ids {
        app.host.places.switch(id, is_on);
    }
    let addons = app.host.places.addons();
    let Some(own) = ids.last().and_then(|id| addons.iter().find(|own| own.package.id == *id))
    else {
        return;
    };
    let lacks = |other: &Other| !is_there(&addons, &other.addon);
    let is_told = is_on && own.package.setup.goes_with.iter().any(lacks);
    if is_told && app.host.switches.opened.insert(own.package.id.clone()) {
        list::open(ctx, &own.package.id);
    }
}

/// Whether the add-on `id` is here and on.
fn is_there(addons: &[AddonState], id: &str) -> bool {
    addons.iter().any(|own| own.package.id == id && own.is_on)
}

/// What the add-ons of this PC are called.
fn names(addons: &[AddonState]) -> impl Fn(&str) -> Option<String> {
    let names = addons.iter().map(|own| (own.package.id.clone(), own.package.name.clone()));
    let names: BTreeMap<String, String> = names.collect();
    move |id| names.get(id).cloned()
}

/// The question before the add-on `id` comes on, when that takes others, or whom nobody can have.
fn asks_on(addons: &[AddonState], id: &str, updates: &Updates) -> Option<Asking> {
    let own = addons.iter().find(|own| own.package.id == id)?;
    let (along, lacks) = needs::along(&stands(addons), id);
    if along.is_empty() && lacks.is_none() {
        return None;
    }
    let (name, called) = (&own.package.name, names(addons));
    let lines: Vec<_> = along.iter().map(|rests| reason(id, rests, &called)).collect();
    if let Some(rests) = lacks {
        let asking = match updates::to_have(&rests.lack, updates) {
            Some(way) => loads_first(own, (lines, reason(id, &rests, &called)), &way),
            None => cannot(own, &rests, &called),
        };
        return Some(asking);
    }
    // Whom it needs comes first, and before that whom that one needs.
    let others = along.iter().rev().filter_map(|rests| rests.lack.mended_by());
    let ids: Vec<_> = others.chain([id]).map(str::to_owned).collect();
    let yes = match ids.len() {
        2 => t!("others.both").to_owned(),
        count => t!("others.all", count),
    };
    let is_along = |own: &&AddonState| ids.contains(&own.package.id) && own.package.id != id;
    let along = addons.iter().filter(is_along).cloned().collect();
    let (title, yes, before) = (t!("others.on", name), Some(yes), None);
    Some(Asking { title, lines, ids, before, is_on: true, yes, along, open: None, is_new: true })
}

/// The question before `own` comes on, when one it needs has to come first and `way` is how: `lines`
/// say why.
fn loads_first(own: &AddonState, lines: (Vec<String>, String), way: &ToHave<'_>) -> Asking {
    let (line, yes, waits) = match way {
        ToHave::Look => (t!("others.is_not_there").to_owned(), t!("updates.look"), Waits::Look),
        ToHave::Version(other) => {
            let size = ByteSize::from_bytes(other.bytes).to_string();
            let (name, version) = (other.name.as_str(), other.version.as_str());
            let line = t!("others.is_loaded", other = name, version, size);
            (line, t!("updates.install"), Waits::Install(other.addon.clone()))
        }
    };
    let lines = lines.0.into_iter().chain([lines.1, line]).collect();
    let before = Some(Later { id: own.package.id.clone(), waits, is_going: false });
    let (title, yes) = (t!("others.on", name = &own.package.name), Some(yes.to_owned()));
    let (ids, along) = (Vec::new(), Vec::new());
    Asking { title, lines, ids, before, is_on: true, yes, along, open: None, is_new: true }
}

/// What stands there when nothing brings `own` on: it stays off.
fn cannot(own: &AddonState, rests: &Rests, called: impl Fn(&str) -> Option<String>) -> Asking {
    let (id, name) = (own.package.id.as_str(), own.package.name.as_str());
    let title = match rests.lack.other() {
        Some(other) => {
            let other = called(&other.addon).unwrap_or_else(|| other.name().to_owned());
            t!("others.lacks", name, other)
        }
        None => t!("others.cannot", name),
    };
    let lines = vec![sentence(&needs::lack(id, rests, called))];
    let (ids, before, along) = (Vec::new(), None, Vec::new());
    Asking { title, lines, ids, before, is_on: true, yes: None, along, open: None, is_new: true }
}

/// Whom one of them needs and what for.
fn reason(id: &str, rests: &Rests, called: impl Fn(&str) -> Option<String>) -> String {
    let (is_itself, own) = (rests.addon == id, rests.name.as_str());
    match &rests.lack {
        Lack::Unprovided { by, .. } => {
            let other = by.first().map(|id| called(id).unwrap_or_else(|| id.clone()));
            t!("others.needs_any", is_itself, own, other = other.unwrap_or_default())
        }
        lack => {
            let other = lack.other().cloned().unwrap_or_default();
            let why = other.why.trim().trim_end_matches('.');
            let other = called(&other.addon).unwrap_or_else(|| other.name().to_owned());
            t!("others.needs", is_itself, own, other, why)
        }
    }
}

/// The question before the add-on `id` goes off, when others need it.
fn asks_off(addons: &[AddonState], id: &str) -> Option<Asking> {
    let own = addons.iter().find(|own| own.package.id == id)?;
    let (count, names) = stopped_by(addons, id)?;
    Some(Asking {
        title: t!("others.off", name = &own.package.name),
        lines: vec![t!("others.rest_until", count, names)],
        ids: vec![id.to_owned()],
        before: None,
        is_on: false,
        yes: Some(t!("others.switch_off").to_owned()),
        along: Vec::new(),
        open: None,
        is_new: true,
    })
}

/// Who works and rests without the add-on `id`: how many, and their names.
fn stopped_by(addons: &[AddonState], id: &str) -> Option<(usize, String)> {
    let stands = stands(addons);
    let stopped = needs::stopped_by(&stands, id);
    let names: Vec<_> = stopped.iter().map(|own| own.name.as_str()).collect();
    (!names.is_empty()).then(|| (names.len(), names.join(", ")))
}

/// The way out at the row of the add-on `id` that rests: "Switch it on" where that is all it lacks, or
/// the other version of the one it needs. What a click asks.
pub(super) fn mends(ui: &mut Ui, (id, rests): (&str, &Rests), updates: &Updates) -> Option<Asked> {
    if rests.lack.mended_by().is_none() {
        let (words, name, asked) = updates::mends(&rests.lack, updates)?;
        return Button::secondary(words).named(&name).show(ui).clicked().then_some(asked);
    }
    let button = Button::secondary(t!("others.switch_it_on"));
    let is_clicked = match rests.lack.other() {
        Some(other) => {
            let name = t!("others.switch_on_named", name = other.name());
            button.named(&name).show(ui).clicked()
        }
        None => button.show(ui).clicked(),
    };
    is_clicked.then(|| Asked::Switch(id.to_owned(), true))
}

/// Who rests once the add-on `id` is uninstalled, for that question.
pub fn rest_without(addons: &[AddonState], id: &str) -> Option<String> {
    let (count, names) = stopped_by(addons, id)?;
    Some(t!("others.rest_without", count, names))
}

/// What the details of `own` say of the others: whom it needs, whom it goes well with, and who needs
/// it.
pub(super) fn told(own: &AddonState, all: &[&AddonState]) -> Vec<Told> {
    let setup = &own.package.setup;
    let line = |kind: &str, other: &Other, is_offered: bool| {
        let here = all.iter().find(|own| own.package.id == other.addon);
        let name = here.map_or(other.name(), |own| own.package.name.as_str());
        let why = other.why.as_str();
        let rule = match here {
            Some(_) => t!("others.reason", name, why),
            None => t!("others.reason_missing", name, why),
        };
        let is_off = |own: &&&AddonState| {
            is_offered && !own.is_on && !matches!(own.condition, Condition::Cannot(_))
        };
        let switches_on = here.filter(is_off).map(|_| (other.addon.clone(), name.to_owned()));
        Told { switches_on, ..Told::new(kind.to_owned(), rule) }
    };
    let needs = setup.needs_addons.iter().map(|own| line(t!("others.kind.needs"), own, false));
    let with = setup.goes_with.iter().map(|own| line(t!("others.kind.goes_with"), own, true));
    let is_needing = |other: &&&AddonState| {
        other.package.setup.needs_addons.iter().any(|needs| needs.addon == own.package.id)
    };
    let needing = all.iter().filter(is_needing).map(|own| own.package.name.as_str());
    let needing: Vec<_> = needing.collect();
    let needed_by = (!needing.is_empty())
        .then(|| Told::new(t!("others.kind.needed_by").to_owned(), needing.join(", ")));
    needs.chain(with).chain(needed_by).collect()
}

/// Draws the question while one stands, and carries out a yes.
pub fn show(app: &mut App, ctx: &Context) {
    let Some(mut asking) = app.host.switches.asking.take() else { return };
    let width = if asking.along.is_empty() { dialog::WIDTH } else { dialog::WIDE };
    let modal = dialog::show(ctx, Id::unique("switch add-on question"), width, |ui| {
        dialog::title(ui, &asking.title);
        for line in &asking.lines {
            dialog::text(ui, line);
        }
        rights(ui, &asking.along, &mut asking.open);
        dialog::foot(ui, |ui| {
            let Some(yes) = &asking.yes else {
                let close = Button::primary(t!("close")).show(ui);
                if asking.is_new {
                    close.request_focus();
                }
                return (false, close.clicked());
            };
            let yes = Button::primary(yes).show(ui);
            let no = Button::secondary(t!("ask.cancel")).show(ui);
            if asking.is_new {
                yes.request_focus();
            }
            (yes.clicked(), no.clicked())
        })
    });
    let (is_yes, is_no) = modal.inner;
    if is_yes {
        match asking.before {
            Some(before) => begin(app, before),
            None => carry_out(app, ctx, (&asking.ids, asking.is_on)),
        }
        ctx.request_repaint();
    } else if !is_no && !modal.should_close() {
        asking.is_new = false;
        app.host.switches.asking = Some(asking);
    }
}

/// Has the host do what the question waits for.
fn begin(app: &mut App, later: Later) {
    match &later.waits {
        Waits::Look => updates::look(app),
        Waits::Install(addon) => updates::update(app, vec![addon.clone()]),
    }
    app.host.switches.later = Some(later);
}

/// Every pass: asks again once what the question waited for is here, and no more once it failed; why
/// says the page. A version that waits for a yes itself is not over.
pub fn follow(app: &mut App, ctx: &Context) {
    let Some(later) = &mut app.host.switches.later else { return };
    let updates = app.host.places.updates();
    let (is_going, is_here) = match &later.waits {
        Waits::Look => (updates.looks == Looks::Looking, updates.looks == Looks::Done),
        Waits::Install(addon) => {
            let own = updates.versions.iter().find(|own| own.addon == *addon);
            let step = own.map(|own| &own.step);
            let is_going = matches!(step, Some(Step::Loading(_) | Step::Installing));
            later.is_going &= !app.host.arrivals.is_asking_of(addon);
            (is_going, step == Some(&Step::Done))
        }
    };
    if is_here {
        let id = std::mem::take(&mut later.id);
        app.host.switches.later = None;
        switch(app, ctx, &id, true);
    } else if later.is_going && !is_going {
        app.host.switches.later = None;
    } else {
        later.is_going = is_going;
    }
}

/// A card with a row for each of `addons` that may do something, which opens what that is.
fn rights(ui: &mut Ui, addons: &[AddonState], open: &mut Option<String>) {
    let addons: Vec<_> = addons.iter().filter(|own| !super::rules::of(own).is_empty()).collect();
    if addons.is_empty() {
        return;
    }
    dialog::gap(ui);
    card(ui, None, |ui, rows| {
        for (at, own) in addons.iter().enumerate() {
            let id = &own.package.id;
            let is_open = open.as_ref() == Some(id);
            let ends = (at == 0, at + 1 == addons.len() && !is_open);
            if list::folded(ui, rows, own, (t!("others.may"), is_open, ends)).clicked() {
                *open = (!is_open).then(|| id.clone());
            }
            if is_open {
                let left = ui.max_rect().left() + panel::ROW_PAD_X;
                details::rights(ui, own, left);
            }
        }
    });
}
