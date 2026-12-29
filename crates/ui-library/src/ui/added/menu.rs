//! The entries add-ons put into a clip's menu and into the menu of a day or a group.
//!
//! - A clip's menu holds the entries for its game and those for every game; on a selection only
//!   those that fit all its clips, and none that takes one clip alone. An entry that needs the video
//!   or a track of sound rests, with the reason, where a clip has none: the app knows that without
//!   asking.
//! - An entry whose add-on decides per clip ([`Contribution::asks`]) is asked for when the menu
//!   opens. Until the answer it stands there resting under its own name, so nothing jumps.
//! - Entries that name the same submenu stand together in it, of whichever add-on they are. The menu
//!   has one level beside it; what an add-on nests deeper follows in the same one.
//! - An entry's key works on the clip with the keyboard and on the selection
//!   ([`keys`](fn@keys)), wherever the menu is closed.

use std::rc::Rc;

use backspin_contract::clip::ClipId as Id;
use backspin_contract::link::About;
use backspin_contract::op::Track;
use backspin_contract::place::{Content, Contribution, Does as Becomes, Place};
use backspin_contract::view::{MenuEntry, Value};
use bsp_i18n::{Text, text};
use bsp_model::clip::AudioTrackKind;
use bsp_model::ids::ClipId;
use egui::{Key, KeyboardShortcut, Modifiers, Response, Ui};
use ui_theme::theme::icons::Icon;
use ui_view::{Added, Places};
use ui_widgets::controls::menu::{self, Entry, Menu};

use super::heading::Said;
use crate::logic::Model;
use crate::ui::Page;

/// Why an entry rests that needs the video, on one clip and on a selection.
const NOT_HERE: Text = text!("menu.why.not_here");
const NOT_ALL_HERE: Text = text!("menu.why.not_all_here");
/// Why one rests that needs a track of sound the clips do not have.
const NO_TRACK: Text = text!("menu.why.no_track");

/// What a menu is about: its clips and what the app knows of them.
pub(in crate::ui) struct Target<'a> {
    pub places: &'a Places,
    pub place: Place,
    pub model: &'a Model,
    pub clips: &'a [ClipId],
}

impl Target<'_> {
    /// Why the entry `own` rests on these clips, as far as the app knows it without asking.
    fn why(&self, own: &Contribution) -> Option<Text> {
        let is_many = self.clips.len() > 1;
        if own.needs_video && !self.clips.iter().all(|&clip| self.model.is_here(clip)) {
            return Some(if is_many { NOT_ALL_HERE } else { NOT_HERE });
        }
        let kind = match own.needs_track? {
            Track::Game => AudioTrackKind::Game,
            Track::Others => AudioTrackKind::System,
            Track::Microphone => AudioTrackKind::Microphone,
            Track::Newer => return Some(NO_TRACK),
        };
        let has_track = |clip: &ClipId| {
            let entry = self.model.entry(*clip);
            entry.is_some_and(|entry| entry.sidecar.audio.iter().any(|track| track.kind == kind))
        };
        (!self.clips.iter().all(has_track)).then_some(NO_TRACK)
    }
}

/// The game all of `clips` are of; none where they are of several.
fn game_of<'m>(model: &'m Model, clips: &[ClipId]) -> Option<&'m str> {
    let game = |clip: &ClipId| Some(model.entry(*clip)?.sidecar.game.as_str());
    let first = clips.first().and_then(game)?;
    clips.iter().all(|clip| game(clip) == Some(first)).then_some(first)
}

/// What a line does when it is picked.
#[derive(Clone, Debug)]
pub(in crate::ui) enum Does {
    Run(Rc<Added>),
    Act(Rc<Added>, u32),
}

/// One line of a menu, and those beside it.
#[derive(Clone, Debug, Default)]
pub(in crate::ui) struct Line {
    label: String,
    icon: Option<Icon>,
    key: Option<String>,
    is_resting: bool,
    why: Option<String>,
    is_checked: bool,
    is_danger: bool,
    pub does: Option<Does>,
    pub beside: Vec<Line>,
}

impl Line {
    fn of(own: &Contribution) -> Self {
        Self {
            label: own.title.clone(),
            icon: own.icon.as_ref().and_then(|icon| Icon::named(&icon.0)),
            key: own.key.clone(),
            ..Self::default()
        }
    }

    fn entry<'a>(&'a self, beside: Option<&'a Menu<'a>>) -> Entry<'a> {
        let entry = if self.is_checked {
            Entry::check(&self.label, true)
        } else {
            Entry::item(&self.label)
        };
        let entry = match self.icon {
            Some(icon) if !self.is_checked => entry.with_icon(icon),
            _ => entry,
        };
        let entry = match &self.key {
            Some(key) => entry.shortcut(key),
            None => entry,
        };
        let entry = if self.is_danger { entry.danger() } else { entry };
        match (&self.why, beside) {
            (Some(why), _) => entry.disabled_because(why),
            (None, _) if self.is_resting => entry.enabled(false),
            (None, Some(beside)) => entry.submenu(beside),
            (None, None) => entry,
        }
    }
}

/// `entries` of `added` as lines (module doc).
fn lines_of(added: &Rc<Added>, entries: &[MenuEntry]) -> Vec<Line> {
    let line = |entry: &MenuEntry| Line {
        label: entry.label.clone(),
        icon: entry.icon.as_ref().and_then(|icon| Icon::named(&icon.0)),
        why: entry.disabled_because.clone(),
        key: Some(entry.key.clone()).filter(|key| !key.is_empty()),
        is_checked: entry.is_checked,
        is_danger: entry.is_danger,
        does: entry.action.map(|action| Does::Act(Rc::clone(added), action)),
        beside: inner(added, &entry.entries),
        ..Line::default()
    };
    entries.iter().map(line).collect()
}

/// The entries beside one, those nested deeper after the one they are of.
fn inner(added: &Rc<Added>, entries: &[MenuEntry]) -> Vec<Line> {
    let mut flat = Vec::new();
    for mut line in lines_of(added, entries) {
        let deeper = std::mem::take(&mut line.beside);
        if deeper.is_empty() || line.does.is_some() {
            flat.push(line);
        }
        flat.extend(deeper);
    }
    flat
}

/// The add-ons' lines in the menu of `target` (module doc). `is_open` says that the menu stands
/// open, so an add-on that decides per clip is asked.
pub(in crate::ui) fn lines(target: &Target<'_>, is_open: bool) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let is_many = target.clips.len() > 1;
    for added in target.places.at(&target.place, game_of(target.model, target.clips)) {
        let own = &added.contribution;
        if is_many && own.one_clip {
            continue;
        }
        let made = if let Some(why) = target.why(own) {
            vec![Line { why: Some(why.get().to_owned()), ..Line::of(own) }]
        } else if own.does == Becomes::Asks {
            let content = is_open.then(|| target.places.show(&added, about(target.clips)));
            match content.flatten().as_deref() {
                Some(Content::Menu(entries)) => lines_of(&added, entries),
                Some(_) => Vec::new(),
                None => vec![Line { is_resting: true, ..Line::of(own) }],
            }
        } else {
            vec![Line { does: Some(Does::Run(Rc::clone(&added))), ..Line::of(own) }]
        };
        match &own.submenu {
            Some(name) if !made.is_empty() => {
                let is_it = |line: &&mut Line| line.label == *name && line.does.is_none();
                if let Some(held) = lines.iter_mut().find(is_it) {
                    held.beside.extend(made);
                } else {
                    lines.push(Line { label: name.clone(), beside: made, ..Line::default() });
                }
            }
            _ => lines.extend(made),
        }
    }
    lines
}

fn about(clips: &[ClipId]) -> About {
    About::Clips(clips.iter().map(|clip| Id(clip.as_u128())).collect())
}

/// The entries beside each of `lines`, for [`menus`].
pub(in crate::ui) fn beside(lines: &[Line]) -> Vec<Vec<Entry<'_>>> {
    lines.iter().map(|line| line.beside.iter().map(|line| line.entry(None)).collect()).collect()
}

/// The menus beside the lines, for [`rows`].
pub(in crate::ui) fn menus<'a>(beside: &'a [Vec<Entry<'a>>]) -> Vec<Menu<'a>> {
    beside.iter().map(|entries| Menu::new(entries)).collect()
}

/// The lines as rows of a menu.
pub(in crate::ui) fn rows<'a>(lines: &'a [Line], menus: &'a [Menu<'a>]) -> Vec<Entry<'a>> {
    let menu = |menu: &'a Menu<'a>| Some(menu).filter(|menu| !menu.entries.is_empty());
    lines.iter().zip(menus).map(|(line, beside)| line.entry(menu(beside))).collect()
}

/// Does what the line at `index`, or the one at `sub` beside it, is for.
pub(in crate::ui) fn pick(target: &Target<'_>, (index, sub): (usize, Option<usize>)) {
    let lines = lines(target, true);
    let line = lines.get(index);
    let line = line.and_then(|line| sub.map_or(Some(line), |sub| line.beside.get(sub)));
    if let Some(does) = line.and_then(|line| line.does.as_ref()) {
        run(target, does);
    }
}

fn run(target: &Target<'_>, does: &Does) {
    match does {
        Does::Run(added) => target.places.run(added, about(target.clips)),
        Does::Act(added, action) => {
            target.places.act(added, &about(target.clips), *action, Value::None);
        }
    }
}

/// The keys of the add-ons' entries on the clip with the keyboard, else on the selection.
pub(in crate::ui) fn keys(ui: &Ui, page: &Page<'_>) {
    let Some(places) = page.places else { return };
    let ctx = ui.ctx();
    if !ui.is_enabled() || ui_theme::keys::is_typing(ctx) || page.state.grid.has_menu {
        return;
    }
    let focused = page.state.grid.focused(ctx);
    let clips = match focused {
        Some(clip) => crate::ui::card::answer::chosen_with(page, clip),
        None => crate::ui::card::answer::selected(page),
    };
    if clips.is_empty() {
        return;
    }
    let target = Target { places, place: Place::ClipMenu, model: page.model, clips: &clips };
    let lines = lines(&target, false);
    let all = lines.iter().flat_map(|line| std::iter::once(line).chain(&line.beside));
    for line in all.filter(|line| line.why.is_none() && !line.is_resting) {
        let (Some(does), Some(key)) = (&line.does, line.key.as_deref().and_then(shortcut)) else {
            continue;
        };
        if ctx.input_mut(|input| ui_theme::keys::consume_shortcut(input, key)) {
            run(&target, does);
            return;
        }
    }
}

/// The key an add-on names: `Ctrl+D`, `Ctrl+Shift+M`, `C`.
fn shortcut(named: &str) -> Option<KeyboardShortcut> {
    let mut modifiers = Modifiers::NONE;
    let mut key = None;
    for part in named.split('+').map(str::trim) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" => modifiers |= Modifiers::COMMAND,
            "shift" => modifiers |= Modifiers::SHIFT,
            "alt" => modifiers |= Modifiers::ALT,
            _ => key = Some(Key::from_name(part)?),
        }
    }
    Some(KeyboardShortcut::new(modifiers, key?))
}

/// The menu of a group's or a day's heading `owner` while it is open: the group's own entries, then
/// those the add-ons have for any (`target`).
pub(in crate::ui) fn heading(
    ui: &Ui,
    owner: &Response,
    group: Option<&Said>,
    target: &Target<'_>,
) -> bool {
    if !owner.secondary_clicked() && !menu::is_open(ui, owner) {
        return false;
    }
    let own = group
        .and_then(|group| Some(lines_of(&group.added, &group.group()?.menu)))
        .unwrap_or_default();
    let count = own.len();
    let mut all = own;
    all.extend(lines(target, true));
    if all.is_empty() {
        return false;
    }
    let (beside, mut at) = (beside(&all), None);
    let menus = menus(&beside);
    let mut rows = rows(&all, &menus);
    let has_line = count > 0 && count < rows.len();
    if has_line {
        rows.insert(count, Entry::Separator);
    }
    if let Some(picked) = menu::show(ui, owner, &Menu::new(&rows)) {
        at = Some((picked.entry, picked.sub));
    }
    let Some((entry, sub)) = at else { return true };
    if entry >= count {
        pick(target, (entry - count - usize::from(has_line), sub));
    } else if let Some(group) = group {
        pick_own(target.places, group, (entry, sub));
    }
    true
}

/// Runs the entry at `at` of the group's own menu. What the wall shows can be older than what the
/// add-on answered last, whose actions are the ones it knows: the entry is found again there.
fn pick_own(places: &Places, group: &Said, (index, sub): (usize, Option<usize>)) {
    let find = |entries: &[MenuEntry]| -> Option<Line> {
        let line = lines_of(&group.added, entries).into_iter().nth(index)?;
        match sub {
            Some(sub) => line.beside.into_iter().nth(sub),
            None => Some(line),
        }
    };
    let Some(own) = group.group() else { return };
    let Some(shown) = find(&own.menu) else { return };
    let Some(now) = places.show(&group.added, group.about.clone()) else { return };
    let Content::Groups(groups) = &*now else { return };
    let now = groups.iter().find(|now| now.key == own.key);
    let Some(line) = now.and_then(|now| find(&now.menu)) else { return };
    if line.label == shown.label
        && let Some(Does::Act(added, action)) = line.does
    {
        places.act(&added, &group.about, action, Value::None);
    }
}

/// Whether a heading over clips of `game` has a menu.
pub(in crate::ui) fn has_any(places: &Places, group: Option<&Said>, game: Option<&str>) -> bool {
    group.and_then(Said::group).is_some_and(|group| !group.menu.is_empty())
        || !places.at(&Place::GroupMenu, game).is_empty()
}

#[cfg(test)]
mod tests {
    use egui::{Key, KeyboardShortcut, Modifiers};

    use super::shortcut;

    #[test]
    fn the_keys_add_ons_name_are_read() {
        let of = |modifiers, key| Some(KeyboardShortcut::new(modifiers, key));
        assert_eq!(shortcut("Ctrl+D"), of(Modifiers::COMMAND, Key::D));
        assert_eq!(shortcut("ctrl + Shift+m"), of(Modifiers::COMMAND | Modifiers::SHIFT, Key::M));
        assert_eq!(shortcut("C"), of(Modifiers::NONE, Key::C));
        assert_eq!(shortcut("Ctrl+"), None);
        assert_eq!(shortcut("Hyper+D"), None);
    }
}
