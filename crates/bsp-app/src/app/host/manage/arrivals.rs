//! Add-ons from elsewhere, on the settings' Add-ons page (`super::list`): the button in its head that
//! installs one from a file, and the question before one that wants to do more than the version before.
//!
//! - **The user picks** the `addon.json` in the folder of the add-on; the host judges the package,
//!   copies it and says what is wrong with one it does not take (`bsp_host`'s `install`).
//! - **A new version that wants to do more** than the one before asks first ([`show`]): what it wants
//!   stands there in the words of the details, and without a yes everything is as it was.

use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::{Receiver, TryRecvError};

use backspin_contract::link::{AddonState, Agreed, ToHost};
use bsp_i18n::t;
use egui::{Align, Context, Id, Layout, Rect, Ui, UiBuilder, vec2};
use ui_base::platform::PickedPackage;
use ui_theme::theme::{icons, tokens};
use ui_theme::toasts::{ToastAction, WaysOut};
use ui_view::Wants;
use ui_widgets::controls::buttons::Button;
use ui_widgets::layout::dialog;
use ui_widgets::layout::panel::{self, card};

use super::list::{Asked, TITLE};
use super::{details, rules};
use crate::app::App;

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
}

impl Arrivals {
    /// Whether a question stands over the page.
    pub fn is_asking(&self) -> bool {
        !self.asking.is_empty()
    }

    /// The host is gone, and with it whatever it asked.
    pub fn forget(&mut self) {
        *self = Self { picking: self.picking.take(), ..Self::default() };
    }
}

/// The head of the Add-ons page: its title, and at the right end the button for a file. The room under
/// it, and what the user asked.
pub fn head(ui: &mut Ui, content: Rect) -> (Rect, Option<Asked>) {
    let band = Rect::from_min_size(content.min, vec2(content.width(), tokens::HEADER_HEIGHT));
    let asked = panel::page_head_in(ui, band, |ui| {
        let row = ui.available_rect_before_wrap();
        let place = UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center));
        let mut right = ui.new_child(place);
        let file = Button::icon(icons::FOLDER_OPEN, t!("arrivals.from_file")).head();
        let asked = file.show(&mut right).clicked().then_some(Asked::InstallFile);
        let room = row.with_max_x(right.min_rect().left() - tokens::HEAD_GAP);
        ui_widgets::within(ui, room, |ui| panel::head_title(ui, TITLE.get()));
        asked
    });
    (content.with_min_y(band.bottom()), asked)
}

/// Lets the user pick an add-on in a file; one picker at a time.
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
    app.toasts.success(now, t!("arrivals.installed", name, version), None);
}

/// Draws the oldest question while one stands (module doc), and carries out a yes.
pub fn show(app: &mut App, ctx: &Context) {
    let Some(own) = app.host.arrivals.asking.front().cloned() else { return };
    let is_new = !std::mem::replace(&mut app.host.arrivals.stood, true);
    let addons = app.host.places.addons();
    let before = addons.iter().find(|addon| addon.package.id == own.addon);
    let told = rules::beyond(&own.wishes);
    let is_update = before.is_some_and(|before| before.package.version != own.version);
    let modal = dialog::show(ctx, Id::unique("install add-on question"), dialog::WIDE, |ui| {
        let (name, version) = (own.name.as_str(), own.version.as_str());
        let title = if is_update {
            t!("arrivals.ask_update", name, version)
        } else {
            t!("arrivals.ask", name, version)
        };
        dialog::title(ui, &title);
        dialog::text(
            ui,
            &match before {
                Some(before) => t!("arrivals.wants_more", before = before.package.version.as_str()),
                None => t!("arrivals.wants").to_owned(),
            },
        );
        dialog::gap(ui);
        card(ui, None, |ui, _| {
            details::lines(ui, (&own.addon, &told), ui.max_rect().left() + panel::ROW_PAD_X);
        });
        dialog::foot(ui, |ui| {
            let yes = if is_update { t!("arrivals.update") } else { t!("arrivals.install") };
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
        let agreed = Agreed { addon: own.addon, version: own.version, sum: own.sum, permissions };
        app.host.places.send(ToHost::Install { path: own.path, agreed: Some(agreed) });
    } else {
        failed(app);
    }
    ctx.request_repaint();
}
