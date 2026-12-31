//! Newer versions of our add-ons, on the settings' Add-ons page (`super::list`), and the way to install
//! a package from a file.
//!
//! - **Nothing is looked for or loaded before a click.** The page's head has "Look for updates", and
//!   beside it a button for a file: a package of ours (`.bspaddon`), or the `addon.json` in the
//!   folder of anybody's. That there is nothing new stands beside them, until the next look or until
//!   the page is left, so nothing on the page moves for it.
//! - **A row for each new version** stands over the groups: from which version to which, what
//!   changed, and "Update", which shows how far it is. One that does not run on this Backspin says so
//!   in the button's place.
//! - **What it does to others** stands in its row: who was made for the version before and would
//!   rest. "Update all", for two and more, leaves such a one out. Whom the new version needs newer
//!   comes along with it.
//! - **A page of it that is open** starts anew, and the row says so before the click.
//! - **A new version that wants to do more** than the one before asks first ([`show`]): what it wants
//!   stands there in the words of the details, and without a yes everything is as it was.

use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::{Receiver, TryRecvError};

use backspin_contract::link::{AddonState, Agreed, Looks, NewVersion, Step, ToHost, Updates};
use backspin_contract::package::{Fit, Lack};
use bsp_i18n::t;
use bsp_store::packages::needs;
use egui::accesskit::Role;
use egui::{Align, Context, Id, Layout, Rect, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use ui_base::platform::PickedPackage;
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_theme::toasts::{ToastAction, WaysOut};
use ui_view::Wants;
use ui_widgets::controls::buttons::{self, Button};
use ui_widgets::controls::slider::progress_bar;
use ui_widgets::glyph;
use ui_widgets::layout::panel::{self, Rows, card};
use ui_widgets::layout::{dialog, page};

use super::list::{self, Asked, TITLE};
use super::{details, others, rules};
use crate::app::App;

/// How wide the bar of one that is loading is.
const BAR: f32 = 96.0;
/// The most of a row that why it cannot be installed takes.
const CANNOT_SHARE: f32 = 0.4;
const GAP: f32 = tokens::SPACE_M;
/// A card's line and the gap inside it.
const CARD_EDGE: f32 = 2.0;

/// What the page waits for of a package.
#[derive(Default)]
pub struct Arrivals {
    /// The questions that stand, the oldest first.
    asking: VecDeque<Wants>,
    /// Whether the first of them stood in the pass before.
    stood: bool,
    /// The file picker, while it is open.
    picking: Option<Receiver<PickedPackage>>,
    /// Every add-on's stamp as the user picked a file, until the host has something else there.
    from_file: Option<BTreeMap<String, u64>>,
    /// Whether the user had it look since they opened the page.
    has_looked: bool,
}

impl Arrivals {
    /// Whether a question stands over the page.
    pub fn is_asking(&self) -> bool {
        !self.asking.is_empty()
    }

    /// Whether a new version of the add-on `id` waits for a yes.
    pub(super) fn is_asking_of(&self, id: &str) -> bool {
        self.asking.iter().any(|own| own.addon == id)
    }

    /// The user is on another page.
    pub fn left(&mut self) {
        self.has_looked = false;
    }

    /// The host is gone, and with it whatever it asked.
    pub fn forget(&mut self) {
        *self = Self { picking: self.picking.take(), ..Self::default() };
    }
}

/// The head of the Add-ons page: its title, and at the right end what this module does, with a word when
/// the look `arrivals` knows of found nothing new. The room under it, and what the user asked.
pub fn head(
    ui: &mut Ui,
    content: Rect,
    (updates, arrivals): (&Updates, &Arrivals),
) -> (Rect, Option<Asked>) {
    let band = Rect::from_min_size(content.min, vec2(content.width(), tokens::HEADER_HEIGHT));
    let asked = panel::page_head_in(ui, band, |ui| {
        let row = ui.available_rect_before_wrap();
        let place = UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center));
        let mut right = ui.new_child(place);
        right.spacing_mut().item_spacing.x = tokens::HEAD_GAP;
        let mut asked = None;
        let is_looking = updates.looks == Looks::Looking;
        let label = if is_looking { t!("updates.looking") } else { t!("updates.look") };
        let looks = Button::secondary(label)
            .with_icon(icons::ARROW_CLOCKWISE)
            .head()
            .busy(is_looking)
            .show(&mut right);
        if looks.clicked() && !is_looking {
            asked = Some(Asked::LookForUpdates);
        }
        let file = Button::icon(icons::FOLDER_OPEN, t!("updates.from_file")).head();
        if file.show(&mut right).clicked() {
            asked = Some(Asked::InstallFile);
        }
        let is_new = updates.versions.iter().any(is_shown);
        if arrivals.has_looked && updates.looks == Looks::Done && !is_new {
            nothing_new(&mut right);
        }
        let room = row.with_max_x(right.min_rect().left() - tokens::HEAD_GAP);
        ui_widgets::within(ui, room, |ui| panel::head_title(ui, TITLE.get()));
        asked
    });
    (content.with_min_y(band.bottom()), asked)
}

fn nothing_new(ui: &mut Ui) {
    let ink = theme::palette(ui.ctx()).text_secondary;
    let room = ui.available_width().max(0.0);
    let words = text::line(ui, t!("updates.none"), TypeRole::Body.font(), ink, room);
    let (rect, response) = ui.allocate_exact_size(words.size(), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, t!("updates.none")));
    ui.painter().galley(rect.min, words, ink);
}

/// What a new version means for the add-ons here.
#[derive(Debug, Default, PartialEq, Eq)]
struct Meaning {
    /// Whom it needs newer, or at all, and what is to be had: they come before it.
    along: Vec<String>,
    /// What it needs that nobody can have, so that it would rest.
    lacks: Option<String>,
    /// Who works now and would rest with it.
    stops: Vec<String>,
}

impl Meaning {
    /// `own`, and before it who comes along.
    fn with(&self, own: &NewVersion) -> Vec<String> {
        self.along.iter().chain([&own.addon]).cloned().collect()
    }
}

/// What `new` means for `all` add-ons, with the other `versions` there are.
fn meaning(new: &NewVersion, all: &[&AddonState], versions: &[NewVersion]) -> Meaning {
    let mut meaning = Meaning::default();
    for other in &new.needs {
        let here = all.iter().find(|own| own.package.id == other.addon);
        if here.is_some_and(|own| other.fits(&own.package.version) == Fit::Yes) {
            continue;
        }
        let offered = versions.iter().find(|own| own.addon == other.addon);
        let fits = |own: &&NewVersion| own.cannot.is_none() && other.fits(&own.version) == Fit::Yes;
        if let Some(own) = offered.filter(fits) {
            meaning.along.push(own.addon.clone());
        } else {
            let (name, from) = (other.name(), other.from.as_str());
            meaning.lacks = Some(t!("updates.lacks", name, from));
        }
    }
    let stops = needs::stopped_by_version(&others::stands(all.iter().copied()), new);
    meaning.stops = stops.into_iter().map(|own| own.name.clone()).collect();
    meaning
}

/// Whether a row of the block is about `own`: a newer version of what is here, or one somebody wanted.
fn is_shown(own: &NewVersion) -> bool {
    own.before.is_some() || own.step != Step::Offered
}

/// Draws the block over the groups (module doc); `opens` says of which add-on a page is open. What the
/// user asked.
pub(super) fn block(
    ui: &mut Ui,
    updates: &Updates,
    all: &[&AddonState],
    opens: &dyn Fn(&str) -> bool,
) -> Option<Asked> {
    if let Looks::Failed(why) = &updates.looks {
        no_list(ui, why);
        return None;
    }
    let shown: Vec<_> = updates.versions.iter().filter(|own| is_shown(own)).collect();
    if shown.is_empty() {
        return None;
    }
    let mut asked = None;
    let meanings: Vec<_> = shown.iter().map(|own| meaning(own, all, &updates.versions)).collect();
    let is_easy = |(own, meaning): &(&&NewVersion, &Meaning)| {
        let waits = matches!(own.step, Step::Offered | Step::Failed(_));
        waits && own.cannot.is_none() && meaning.lacks.is_none() && meaning.stops.is_empty()
    };
    let easy: Vec<_> = shown.iter().zip(&meanings).filter(is_easy).collect();
    let has_all = easy.len() > 1;
    if shown.len() == 1 {
        panel::group_title(ui, t!("updates.title"));
    } else if title_with_all(ui, has_all) {
        let ids = easy.iter().flat_map(|(own, means)| means.with(own));
        asked = Some(Asked::Update(ids.collect()));
    }
    card(ui, None, |ui, rows| {
        for (own, meaning) in shown.iter().zip(&meanings) {
            let here = all.iter().find(|addon| addon.package.id == own.addon).copied();
            let notes = notes(own, meaning, (opens(&own.addon), has_all));
            if row(ui, rows, (own, here), &notes) {
                let ids = meaning.with(own);
                asked = Some(Asked::Update(ids));
            }
        }
    });
    ui.add_space(page::LINE_GAP);
    asked
}

/// Why there is no list, where the headings begin and with the page's room above and under it. The
/// button in the page's head tries it again.
fn no_list(ui: &mut Ui, why: &str) {
    let ink = theme::palette(ui.ctx()).warning;
    let left = panel::GROUP_INSET + tokens::ICON + tokens::SPACE_S;
    let room = (ui.available_width() - left).max(1.0);
    let room = (room, usize::MAX, Align::LEFT);
    let words = text::wrapped(ui, why, (TypeRole::Body.font(), ink), room);
    let size = vec2(ui.available_width(), words.size().y);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, why));
    let center = pos2(rect.left() + panel::GROUP_INSET + tokens::ICON / 2.0, rect.center().y);
    glyph::paint(ui, icons::WARNING, center, tokens::ICON, ink);
    ui.painter().galley(pos2(rect.left() + left, rect.top()), words, ink);
    ui.add_space(f32::from(page::PAD_TOP));
}

/// The title over several rows, and "Update all" at its end, over the buttons of the rows, when
/// `has_all`; whether that was clicked. It is as high without the button, which goes while they load,
/// so nothing under it moves.
fn title_with_all(ui: &mut Ui, has_all: bool) -> bool {
    let size = vec2(ui.available_width(), tokens::ROW_CONTROL);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, t!("updates.title")));
    let ink = theme::palette(ui.ctx()).text_secondary;
    let words = text::line(ui, t!("updates.title"), TypeRole::Group.font(), ink, rect.width());
    let at = pos2(rect.left() + panel::GROUP_INSET, rect.center().y - words.size().y / 2.0);
    ui.painter().galley(at, words, ink);
    ui.add_space(tokens::SPACE_S);
    if !has_all {
        return false;
    }
    let place = rect.with_max_x(rect.right() - CARD_EDGE - panel::ROW_PAD_X);
    let layout = Layout::right_to_left(Align::Center);
    let place = UiBuilder::new().id_salt("update all").max_rect(place).layout(layout);
    Button::secondary(t!("updates.all")).show(&mut ui.new_child(place)).clicked()
}

/// A line under what changed, and whether it is a warning.
type Note = (String, bool);

/// The notes to `own`, of which a page may be open, with "Update all" over it or not.
fn notes(own: &NewVersion, meaning: &Meaning, (is_open, has_all): (bool, bool)) -> Vec<Note> {
    let mut notes = Vec::new();
    if let Step::Failed(why) = &own.step {
        notes.push((why.clone(), true));
    }
    if own.cannot.is_some() || own.step == Step::Done {
        return notes;
    }
    notes.extend(meaning.lacks.clone().map(|lacks| (lacks, true)));
    if !meaning.stops.is_empty() {
        let (count, names) = (meaning.stops.len(), meaning.stops.join(", "));
        let mut stops = t!("updates.stops", count, names, version = own.version.as_str());
        if has_all {
            stops = format!("{stops} {}", t!("updates.left_out"));
        }
        notes.push((stops, true));
    }
    if is_open {
        notes.push((t!("updates.is_open").to_owned(), false));
    }
    notes
}

/// The row of `own`, an update of the add-on `here`; whether the user wants it.
fn row(
    ui: &mut Ui,
    rows: &mut Rows,
    (own, here): (&NewVersion, Option<&AddonState>),
    notes: &[Note],
) -> bool {
    let palette = theme::palette(ui.ctx());
    let width = ui.available_width() - 2.0 * panel::ROW_PAD_X;
    let left = tokens::ICON_LARGE + GAP;
    let end = End::of(own);
    let right = end.width(ui, width) + GAP;
    let room = (width - left - right).max(1.0);
    let small = |words: &str, is_warning: bool| {
        let ink = if is_warning { palette.warning } else { palette.text_secondary };
        let room = (room, usize::MAX, Align::LEFT);
        (text::wrapped(ui, words, (TypeRole::Small.font(), ink), room), ink)
    };
    let versions = match &own.before {
        Some(before) if own.step != Step::Done && *before != own.version => {
            t!("updates.versions", before = before.as_str(), version = own.version.as_str())
        }
        _ => own.version.clone(),
    };
    let name = text::line(ui, &own.name, TypeRole::Label.font(), palette.text_primary, room);
    let after = (room - name.size().x - tokens::SPACE_S).max(0.0);
    let ink = palette.text_secondary;
    let versions_line = text::line(ui, &versions, TypeRole::Small.font(), ink, after);
    let news = (!own.news.is_empty()).then(|| small(&own.news, false));
    let lines: Vec<_> =
        news.into_iter().chain(notes.iter().map(|(words, is)| small(words, *is))).collect();
    let words: f32 = lines.iter().map(|(line, _)| panel::HINT_GAP + line.size().y).sum();
    let height = (name.size().y + words + 2.0 * panel::ROW_PAD_Y + 1.0).max(tokens::SETTINGS_ROW);
    let (rect, has_line) = rows.part(ui, height);
    let inner = panel::row_inner(rect, has_line);

    let response = ui.interact(inner, ui.scope_id().with(("update", &own.addon)), Sense::hover());
    let said = [own.name.as_str(), &versions, &own.news].into_iter();
    let said = said.chain(notes.iter().map(|(words, _)| words.as_str()));
    let said: Vec<_> = said.filter(|own| !own.is_empty()).collect();
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, said.join(", ")));

    let top = inner.center().y - f32::midpoint(name.size().y, words);
    let center = pos2(inner.left() + tokens::ICON_LARGE / 2.0, inner.center().y);
    let icon = here.map_or(icons::SLIDERS_HORIZONTAL, |own| list::icon_of(&own.package));
    glyph::paint(ui, icon, center, tokens::ICON_LARGE, palette.text_strong);
    let mut at = pos2(inner.left() + left, top);
    let base = at.y + name.size().y - versions_line.size().y;
    let beside = pos2(at.x + name.size().x + tokens::SPACE_S, base);
    at.y += name.size().y;
    ui.painter().galley(pos2(at.x, top), name, palette.text_primary);
    ui.painter().galley(beside, versions_line, ink);
    for (line, ink) in lines {
        at.y += panel::HINT_GAP;
        let height = line.size().y;
        ui.painter().galley(at, line, ink);
        at.y += height;
    }
    let layout = Layout::right_to_left(Align::Center);
    let place = UiBuilder::new().id_salt(("update of", &own.addon)).max_rect(inner);
    end.show(&mut ui.new_child(place.layout(layout)), own)
}

/// What stands at the end of a row.
enum End<'a> {
    Button(&'static str),
    Bar(Option<f32>),
    Done,
    Cannot(&'a str),
}

impl<'a> End<'a> {
    fn of(own: &'a NewVersion) -> Self {
        match (&own.step, &own.cannot) {
            (Step::Done, _) => Self::Done,
            (Step::Loading(part), _) => Self::Bar(Some(f32::from(*part) / 100.0)),
            (Step::Installing, _) => Self::Bar(None),
            (_, Some(why)) => Self::Cannot(why),
            (Step::Failed(_), None) => Self::Button(t!("updates.again")),
            (Step::Offered, None) if own.before.is_none() => Self::Button(t!("updates.install")),
            (Step::Offered, None) => Self::Button(t!("updates.update")),
        }
    }

    fn width(&self, ui: &Ui, row: f32) -> f32 {
        match self {
            Self::Button(label) => buttons::width_of(ui, label, false),
            Self::Bar(_) => BAR,
            Self::Done => self.words(ui, row).0.size().x + tokens::SPACE_XS + tokens::ICON,
            Self::Cannot(_) => self.words(ui, row).0.size().x,
        }
    }

    fn words(&self, ui: &Ui, row: f32) -> (std::sync::Arc<egui::Galley>, egui::Color32) {
        let ink = theme::palette(ui.ctx()).text_secondary;
        let words = match self {
            Self::Cannot(why) => why,
            _ => t!("updates.done"),
        };
        let room = (row * CANNOT_SHARE, usize::MAX, Align::LEFT);
        (text::wrapped(ui, words, (TypeRole::Body.font(), ink), room), ink)
    }

    /// Draws it at the right end of `ui`; whether it was a click for the version.
    fn show(&self, ui: &mut Ui, own: &NewVersion) -> bool {
        let place = ui.available_rect_before_wrap();
        match self {
            Self::Button(label) => {
                let name = t!("updates.named", action = *label, name = own.name.as_str());
                return Button::secondary(label).named(&name).show(ui).clicked();
            }
            Self::Bar(part) => {
                progress_bar(ui, *part, BAR, &t!("updates.loading", name = own.name.as_str()));
            }
            Self::Done | Self::Cannot(_) => {
                let row = ui.max_rect().width();
                let (words, ink) = self.words(ui, row);
                let size = words.size();
                let at = pos2(place.right() - size.x, place.center().y - size.y / 2.0);
                let rect = Rect::from_min_size(at, size);
                let response = ui.interact(rect, ui.scope_id().with("end"), Sense::hover());
                let said = words.text().to_owned();
                response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
                ui.painter().galley(at, words, ink);
                if matches!(self, Self::Done) {
                    let half = tokens::ICON / 2.0;
                    let center = pos2(at.x - tokens::SPACE_XS - half, place.center().y);
                    let good = theme::palette(ui.ctx()).success;
                    glyph::paint(ui, icons::CHECK_CIRCLE, center, tokens::ICON, good);
                }
            }
        }
        false
    }
}

/// How the version of another add-on that one lacks is to be had.
pub(super) enum ToHave<'a> {
    /// Nobody looked yet, so it may be there.
    Look,
    Version(&'a NewVersion),
}

/// What mends `lack` where that is another version of the other add-on; `None` when nothing does.
pub(super) fn to_have<'a>(lack: &Lack, updates: &'a Updates) -> Option<ToHave<'a>> {
    let (Lack::Missing(other) | Lack::Old(other, _)) = lack else { return None };
    if matches!(updates.looks, Looks::Not | Looks::Failed(_)) {
        return Some(ToHave::Look);
    }
    let fits = |own: &&NewVersion| {
        own.addon == other.addon
            && own.cannot.is_none()
            && other.fits(&own.version) == Fit::Yes
            && !matches!(own.step, Step::Loading(_) | Step::Installing)
    };
    updates.versions.iter().find(fits).map(ToHave::Version)
}

/// The button that mends `lack` at a row that rests: its words, its name, and what it asks.
pub(super) fn mends(lack: &Lack, updates: &Updates) -> Option<(&'static str, String, Asked)> {
    Some(match to_have(lack, updates)? {
        ToHave::Look => {
            let words = t!("updates.look");
            (words, words.to_owned(), Asked::LookForUpdates)
        }
        ToHave::Version(own) => {
            let is_first = own.before.is_none();
            let words = if is_first { t!("updates.install") } else { t!("updates.update") };
            let name = t!("updates.named", action = words, name = own.name.as_str());
            (words, name, Asked::Update(vec![own.addon.clone()]))
        }
    })
}

/// Has the host look which versions there are.
pub fn look(app: &mut App) {
    app.host.arrivals.has_looked = true;
    app.host.places.send(ToHost::LookForUpdates);
}

/// Has the host install these, in this order.
pub fn update(app: &App, ids: Vec<String>) {
    let mut sent: Vec<String> = Vec::new();
    for addon in ids {
        if !sent.contains(&addon) {
            app.host.places.send(ToHost::Update { addon: addon.clone() });
            sent.push(addon);
        }
    }
}

/// Lets the user pick a package in a file.
pub fn pick(app: &mut App, ctx: &Context) {
    if app.host.arrivals.picking.is_none() {
        app.host.arrivals.picking = Some((app.pick_package)(ctx));
    }
}

/// Takes what the user picked, once they did.
fn take_picked(app: &mut App, now: f64) {
    let Some(picking) = &app.host.arrivals.picking else { return };
    let path = match picking.try_recv() {
        Err(TryRecvError::Empty) => return,
        Ok(PickedPackage::Chosen(file)) => Some(file.display().to_string()),
        Ok(PickedPackage::Failed(why)) => {
            let ways = WaysOut::new(ToastAction::copy(t!("copy_message"), why.clone()));
            app.toasts.error(now, t!("ask.no_picker", why), ways);
            None
        }
        Ok(PickedPackage::Cancelled) | Err(TryRecvError::Disconnected) => None,
    };
    app.host.arrivals.picking = None;
    let Some(path) = path else { return };
    let addons = app.host.places.addons();
    let stamps = addons.iter().map(|own| (own.package.id.clone(), own.stamp));
    app.host.arrivals.from_file = Some(stamps.collect());
    app.host.places.send(ToHost::Install { path, agreed: None });
}

/// A file did not become an add-on: nobody waits for one any more.
pub fn failed(app: &mut App) {
    app.host.arrivals.from_file = None;
}

/// Every pass: takes the host's questions, and says when a file is installed.
pub fn follow(app: &mut App, now: f64) {
    take_picked(app, now);
    app.host.arrivals.asking.extend(app.host.places.take_wants());
    let Some(before) = &app.host.arrivals.from_file else { return };
    let addons = app.host.places.addons();
    let is_new = |own: &&AddonState| before.get(&own.package.id) != Some(&own.stamp);
    let Some(own) = addons.iter().find(is_new) else { return };
    let (name, version) = (own.package.name.as_str(), own.package.version.as_str());
    app.host.arrivals.from_file = None;
    app.toasts.success(now, t!("updates.installed", name, version), None);
}

/// Draws the oldest question while one stands (module doc), and carries out a yes.
pub fn show(app: &mut App, ctx: &Context) {
    let Some(own) = app.host.arrivals.asking.front().cloned() else { return };
    let is_new = !std::mem::replace(&mut app.host.arrivals.stood, true);
    let addons = app.host.places.addons();
    let before = addons.iter().find(|addon| addon.package.id == own.addon);
    let told = rules::beyond(&own.wishes, &own.opens);
    let is_update = before.is_some_and(|before| before.package.version != own.version);
    let modal = dialog::show(ctx, Id::unique("update add-on question"), dialog::WIDE, |ui| {
        let (name, version) = (own.name.as_str(), own.version.as_str());
        let title = if is_update {
            t!("updates.ask_update", name, version)
        } else {
            t!("updates.ask", name, version)
        };
        dialog::title(ui, &title);
        dialog::text(
            ui,
            &match before {
                Some(before) => t!("updates.wants_more", before = before.package.version.as_str()),
                None => t!("updates.wants").to_owned(),
            },
        );
        dialog::gap(ui);
        card(ui, None, |ui, _| {
            details::lines(ui, (&own.addon, &told), ui.max_rect().left() + panel::ROW_PAD_X);
        });
        dialog::foot(ui, |ui| {
            let yes = if is_update { t!("updates.update") } else { t!("updates.install") };
            let yes = Button::primary(yes).show(ui);
            let no = Button::secondary(t!("ask.cancel")).show(ui);
            if is_new {
                no.request_focus();
            }
            (yes.clicked(), no.clicked())
        })
    });
    let (is_yes, is_no) = modal.inner;
    if !is_yes && !is_no && !modal.should_close() {
        return;
    }
    app.host.arrivals.stood = false;
    app.host.arrivals.asking.pop_front();
    if is_yes {
        let permissions = own.wishes.into_iter().map(|own| own.permission).collect();
        let (addon, version, sum, opens) = (own.addon, own.version, own.sum, own.opens);
        let agreed = Some(Agreed { addon, version, sum, permissions, opens });
        app.host.places.send(ToHost::Install { path: own.path, agreed });
    } else {
        failed(app);
        app.host.switches.forget();
    }
    ctx.request_repaint();
}
