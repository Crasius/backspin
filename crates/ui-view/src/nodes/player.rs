//! A clip's player in a view ([`Kind::Player`]) and its parts.
//!
//! - **The picture** is the film of the player that is open ([`Players::film`]), and a still of the clip at
//!   the time another one stands at. With the controls below it a click on it plays and pauses.
//! - **The bar** has the app's own controls. Where they have no room the last ones in [`WISHES`] go first.
//! - **The row of pictures** goes to a place: at once with a click, and with the hand while it is held.
//!   The arrows go [`SKIP`] seconds there.
//! - **Whose time.** All of it is drawn from what the core knows of the player in this frame, whoever plays
//!   it. The words of the time change once a second, and the playhead goes on without the page
//!   ([`Players::playhead`]).
//! - **One that waits for its clip**, from a storage, says for what over its picture ([`Players::waits`]).
//! - **One that does not play** says why where the user sees it: over its picture, else in its controls. A
//!   click on the play button has it try again.
//!
//! [`Kind::Player`]: backspin_contract::view::Kind::Player

use backspin_contract::clip::ClipId;
use backspin_contract::view::{Picture, Played, PlayerNow, PlayerPart, Steer, time};
use bsp_i18n::t;
use bsp_view::{Id, Stage, look as core};
use egui::accesskit::Role;
use egui::epaint::RectShape;
use egui::{
    Align, Color32, CornerRadius, EventFilter, Key, Layout, Modifiers, Rect, Response, Sense, Ui,
    Vec2, WidgetInfo, pos2, vec2,
};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, icons};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::filmstrip::{self, fraction_at};
use ui_widgets::controls::{playing, slider, tabs};
use ui_widgets::{focus, keeps};

use super::{clips, words};
use crate::painter::{Drawer, Hand};
use crate::parts::Shown;
use crate::players::{Film, Level, Players, Strip};
use crate::stage::eid;

const GAP: f32 = tokens::GAP_6;
/// How far an arrow key goes on the row of pictures.
const SKIP: f64 = 1.0;
/// The speeds of the bar, and how many digits each is written with.
const SPEEDS: [(f32, usize); 5] = [(0.25, 2), (0.5, 1), (1.0, 0), (1.5, 1), (2.0, 0)];
const SPEEDS_LOOK: tabs::Segments = tabs::Segments::Toolbar;

/// A player as it is in this frame.
struct Seen<'d> {
    clip: ClipId,
    /// The clip's name.
    name: String,
    key: &'d str,
    own: Played,
    now: PlayerNow,
    /// Why it does not play.
    why: Option<String>,
    id: egui::Id,
}

pub(crate) fn draw<'d>(
    view: &mut Drawer<'d, '_>,
    ui: &mut Ui,
    (clip, key, part): (ClipId, &'d str, PlayerPart),
    (id, rect): (Id, Rect),
) {
    let Some((own, now)) = view.player(key) else {
        // Nobody steers it.
        return clips::large(&mut view.stage, ui, clip, (id, rect));
    };
    let Some(name) = view.stage.painter.parts.title_of(clip) else { return };
    let whose = view.stage.whose(key, &own);
    let is_running = whose.run.is_some();
    let players = view.stage.painter.players.as_deref();
    let why = players.and_then(|players| players.fault(whose));
    let seen = Seen { clip, name, key, own, now, why, id: eid(id) };
    ui_widgets::within(ui, rect, |ui| {
        if !is_running {
            // It looks as before and takes nothing.
            ui.visuals_mut().disabled_alpha = 1.0;
            ui.disable();
        }
        draw_part(view, ui, seen, (part, rect));
    });
}

fn draw_part(
    view: &mut Drawer<'_, '_>,
    ui: &mut Ui,
    seen: Seen<'_>,
    (part, rect): (PlayerPart, Rect),
) {
    match part {
        PlayerPart::Whole => {
            let bar = rect.with_min_y(rect.bottom() - core::PLAYER_BAR);
            whole_picture(view, ui, &seen, rect.with_max_y(bar.top()));
            // The picture says why.
            controls(view, ui, &Seen { why: None, ..seen }, bar);
        }
        PlayerPart::Picture => {
            picture(view, ui, &seen, rect);
            words::name(ui, rect, Role::Image, &seen.name);
        }
        PlayerPart::Strip => strip(view, ui, &seen, rect),
        PlayerPart::Controls => controls(view, ui, &seen, rect),
        PlayerPart::PlayButton => {
            let is_clicked =
                ui_widgets::within(ui, rect, |ui| play_button(ui, &seen, seen.why.as_deref()))
                    .clicked();
            if is_clicked {
                view.steer(seen.key, Steer::PlayOrPause);
            }
        }
        // One this version does not know.
        _ => {}
    }
}

/// The picture over the app's controls, which plays and pauses.
fn whole_picture(view: &mut Drawer<'_, '_>, ui: &mut Ui, seen: &Seen<'_>, rect: Rect) {
    picture(view, ui, seen, rect);
    let response = ui.interact(rect, seen.id.with("picture"), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, response.enabled(), &seen.name));
    if response.hovered() && !seen.now.is_playing {
        clips::play_sign(ui, rect.center(), &view.stage.palette);
    }
    focus::ring_control(ui, &response, rect);
    if response.clicked() {
        view.steer(seen.key, Steer::PlayOrPause);
    }
}

fn picture(view: &mut Drawer<'_, '_>, ui: &mut Ui, seen: &Seen<'_>, rect: Rect) {
    let corners = CornerRadius::same(tokens::RADIUS_SMALL);
    let hand = &mut view.stage;
    let whose = hand.whose(seen.key, &seen.own);
    let (film, waits) = match hand.painter.players.as_deref_mut() {
        Some(players) => (players.film(ui, whose, rect, corners), players.waits(whose)),
        None => (Film::Still(None), None),
    };
    if !ui.is_rect_visible(rect) {
        return;
    }
    if film != Film::Shown {
        still(hand, ui, seen, (film, rect, corners));
    }
    if let Some(words) = waits {
        waits_for(ui, rect, seen.id.with("waits"), &words);
    }
}

/// What stands in the place of a film that is not there.
fn still(
    hand: &mut Hand<'_, '_>,
    ui: &Ui,
    seen: &Seen<'_>,
    (film, rect, corners): (Film, Rect, CornerRadius),
) {
    let addon = &hand.added.addon;
    let mut find = |own| hand.painter.pictures.picture(ui.ctx(), addon, &own, rect.size());
    let its_own = Picture::Clip(seen.clip);
    let shown = match film {
        // The clip's own one until that is there.
        Film::Still(Some(at)) => match find(Picture::ClipAt { clip: seen.clip, at }) {
            Shown::Ready(texture, size) => Shown::Ready(texture, size),
            Shown::Loading | Shown::Missing => find(its_own),
        },
        _ => find(its_own),
    };
    let place = if let Shown::Ready(texture, size) = shown {
        let place = contained(rect, size);
        let uncut = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let still = RectShape::filled(place, corners, Color32::WHITE).with_texture(texture, uncut);
        ui.painter().add(still);
        place
    } else {
        ui.painter().rect_filled(rect, corners, hand.palette.raise);
        rect
    };
    if let Film::Fails(why) = film {
        fails(ui, place, seen.id.with("why"), &why);
    }
}

/// The largest rect of the shape of `size` in the middle of `rect`.
fn contained(rect: Rect, size: Vec2) -> Rect {
    let scale = (rect.width() / size.x.max(1.0)).min(rect.height() / size.y.max(1.0));
    Rect::from_center_size(rect.center(), size * scale)
}

/// What the film waits for, on a plate right above the play sign: that near the middle it lies on the film,
/// however much room there is around that.
fn waits_for(ui: &Ui, rect: Rect, id: egui::Id, words: &str) {
    let palette = theme::on_picture(ui.ctx());
    let pad = vec2(tokens::SPACE_M, tokens::SPACE_S);
    let room = (rect.width() - 4.0 * pad.x).max(0.0);
    let line = text::line(ui, words, TypeRole::Small.font(), palette.text_primary, room);
    let size = line.size() + 2.0 * pad;
    let foot = rect.center().y - tokens::ICON_LARGE - tokens::SPACE_M;
    let at = pos2(rect.center().x - size.x / 2.0, foot - size.y);
    let plate = Rect::from_min_size(at, size).intersect(rect);
    let response = ui.interact(plate, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
    ui.painter().rect_filled(plate, tokens::RADIUS_CONTROL, palette.deep.gamma_multiply(0.75));
    ui.painter().galley(plate.min + pad, line, palette.text_primary);
}

/// Why the clip does not play, over its still.
fn fails(ui: &Ui, rect: Rect, id: egui::Id, why: &str) {
    let response = ui.interact(rect, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, why));
    let palette = theme::on_picture(ui.ctx());
    ui.painter().rect_filled(rect, tokens::RADIUS_SMALL, palette.deep.gamma_multiply(0.7));
    let room = (rect.width() - 2.0 * tokens::SPACE_L).max(0.0);
    let ink = (TypeRole::Body.font(), palette.text_primary);
    let words = text::wrapped(ui, why, ink, (room, usize::MAX, Align::Center));
    let at = pos2(rect.center().x, rect.center().y - words.size().y / 2.0);
    ui.painter().galley(at, words, palette.text_primary);
}

/// `why` it does not play belongs to the button's name where nothing else says it.
fn play_button(ui: &mut Ui, seen: &Seen<'_>, why: Option<&str>) -> Response {
    let is_playing = seen.now.is_playing;
    let name = if is_playing { t!("player.pause") } else { t!("player.play") };
    let failed = why.map(|why| format!("{name}. {why}"));
    let name = failed.as_deref().unwrap_or(name);
    playing::play_button(ui, seen.id.with("play"), is_playing, name, playing::Look::Disc)
}

/// What stands in the bar beside the play button and the time, the most wanted first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wish {
    Mute,
    Steps,
    Volume,
    Speeds,
}

static WISHES: [Wish; 4] = [Wish::Mute, Wish::Steps, Wish::Volume, Wish::Speeds];

/// The wishes that have room in `room`; each is as wide as `wide` says.
fn granted(room: f32, wide: impl Fn(Wish) -> f32) -> &'static [Wish] {
    let mut left = room;
    let has_room = |own: &&Wish| {
        left -= wide(**own);
        left >= 0.0
    };
    let count = WISHES.iter().take_while(has_room).count();
    &WISHES[..count]
}

/// The bar of a clip that does not play: the button that tries again, and why.
fn failed_controls(
    view: &mut Drawer<'_, '_>,
    ui: &mut Ui,
    (seen, why): (&Seen<'_>, &str),
    rect: Rect,
) {
    let ink = view.stage.palette.text_strong;
    let is_clicked = ui_widgets::within(ui, rect, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0 * GAP;
            let is_clicked = play_button(ui, seen, None).clicked();
            let words = text::line(ui, why, TypeRole::Control.font(), ink, ui.available_width());
            let (rect, response) = ui.allocate_exact_size(words.size(), Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, why));
            ui.painter().galley(rect.min, words, ink);
            response.on_hover_text(why);
            is_clicked
        })
        .inner
    });
    if is_clicked {
        view.steer(seen.key, Steer::PlayOrPause);
    }
}

/// The app's bar: play, the steps and the time at its left, the sound and the speeds at its right.
fn controls(view: &mut Drawer<'_, '_>, ui: &mut Ui, seen: &Seen<'_>, rect: Rect) {
    if let Some(why) = &seen.why {
        return failed_controls(view, ui, (seen, why), rect);
    }
    let palette = view.stage.palette;
    let level = view.stage.painter.players.as_deref().map(Players::level);
    let labels = SPEEDS.map(|(speed, digits)| speed_label(speed, digits));
    let labels = labels.each_ref().map(String::as_str);
    let chosen = SPEEDS.iter().position(|(own, _)| (own - seen.now.speed).abs() < 0.01);
    let chosen = chosen.unwrap_or(SPEEDS.len());

    let whole = |own| time(own, 0, view.stage.point());
    let (at, length) = (whole(seen.now.at), whole(seen.own.length.secs()));
    let second = seen.now.at.floor();
    view.looks_the_same(seen.key, [second, second + 1.0]);
    let words = format!("{at} / {length}");
    let font = TypeRole::Control.font();
    let words = text::line(ui, &words, font, palette.text_strong, f32::INFINITY);
    let one = tokens::BAR_CONTROL + GAP;
    let granted = granted(rect.width() - one - 2.0 * GAP - words.size().x, |own| match own {
        Wish::Mute | Wish::Volume if level.is_none() => 0.0,
        Wish::Mute => one,
        Wish::Steps => 2.0 * one,
        Wish::Volume => tokens::VOLUME_WIDTH + GAP,
        Wish::Speeds => GAP + tabs::segmented_width(ui, SPEEDS_LOOK, &labels, chosen),
    });
    let has = |own| granted.contains(&own);

    let mut to = None;
    let mut heard = None;
    ui_widgets::within(ui, rect, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            if play_button(ui, seen, None).clicked() {
                to = Some(Steer::PlayOrPause);
            }
            if has(Wish::Steps) {
                to = steps(ui).map(Steer::Step).or(to);
            }
            ui.add_space(GAP);
            let (rect, response) = ui.allocate_exact_size(words.size(), Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words.text()));
            ui.painter().galley(rect.min, words, palette.text_strong);
        });
    });
    let right = Layout::right_to_left(Align::Center);
    ui_widgets::within(ui, rect, |ui| {
        ui.with_layout(right, |ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            let mut picked = chosen;
            if has(Wish::Speeds) && tabs::segmented(ui, SPEEDS_LOOK, &labels, &mut picked) {
                to = SPEEDS.get(picked).map(|(speed, _)| Steer::Speed(*speed));
            }
            if let Some(level) = level {
                heard = sound(ui, level, (has(Wish::Mute), has(Wish::Volume)));
            }
        });
    });

    if let Some(to) = to {
        view.steer(seen.key, to);
    }
    if let (Some(level), Some(players)) = (heard, view.stage.players_of_now()) {
        players.set_level(level);
        ui.ctx().request_repaint();
    }
}

fn speed_label(speed: f32, digits: usize) -> String {
    format!("{}×", bsp_i18n::decimal(f64::from(speed), digits))
}

/// One picture back and one on; how many the user goes.
fn steps(ui: &mut Ui) -> Option<i32> {
    let back = Button::icon(icons::CARET_LINE_LEFT, t!("player.back")).show(ui).clicked();
    let on = Button::icon(icons::CARET_LINE_RIGHT, t!("player.on")).show(ui).clicked();
    if back { Some(-1) } else { on.then_some(1) }
}

/// The volume and its mute from the right of `ui`; what the user made of them.
fn sound(ui: &mut Ui, level: Level, (has_mute, has_volume): (bool, bool)) -> Option<Level> {
    let mut heard = None;
    let mut volume = level.volume;
    if has_volume && slider::volume(ui, &mut volume, t!("player.volume")).changed() {
        heard = Some(Level { volume, is_muted: false });
    }
    let (icon, name) = if level.is_muted {
        (icons::SPEAKER_X, t!("player.unmute"))
    } else {
        (icons::SPEAKER_HIGH, t!("player.mute"))
    };
    if has_mute && Button::icon(icon, name).show(ui).clicked() {
        heard = Some(Level { is_muted: !level.is_muted, ..level });
    }
    heard
}

/// The clip's row of pictures with the playhead, which goes with the hand.
fn strip(view: &mut Drawer<'_, '_>, ui: &mut Ui, seen: &Seen<'_>, rect: Rect) {
    // As wide as its room, and the playhead stands out above and below it.
    let row = rect.shrink2(vec2(0.0, tokens::PLAYHEAD_OVERHANG + 1.0));
    let length = seen.own.length.secs();
    let share = if length > 0.0 { ui_theme::narrow(seen.now.at / length) } else { 0.0 };
    let response = ui.interact(rect, seen.id.with("strip"), Sense::click_and_drag());
    let percent = f64::from(share * 100.0);
    let name = t!("player.strip");
    response.widget_info(|| WidgetInfo::slider(response.enabled(), percent, name));
    let to = match response.interact_pointer_pos() {
        Some(pointer) => {
            let at = f64::from(fraction_at(row, pointer.x)) * length;
            // A hand that rests has said where it is.
            let has_moved = ui.input(|input| input.pointer.delta() != Vec2::ZERO);
            let is_held = response.drag_started() || (response.dragged() && has_moved);
            let held = is_held.then_some(Steer::Drag(at));
            if response.clicked() { Some(Steer::GoTo(at)) } else { held }
        }
        None => by_keys(ui, &response, seen),
    };
    if ui.is_rect_visible(rect) {
        let whose = view.stage.whose(seen.key, &seen.own);
        let mut players = view.stage.painter.players.as_deref_mut();
        let strip = players.as_mut().map(|own| own.strip(seen.clip));
        let Strip { cells, aspect } = strip.unwrap_or_default();
        let pixels = row.width() * ui.ctx().pixels_per_point();
        let playhead = players.and_then(|own| own.playhead(whose, pixels));
        let shown = filmstrip::Strip {
            frames: &cells,
            frame_aspect: aspect,
            playhead: Some(share),
            follow: playhead.as_deref(),
            hover: response.hover_pos().map(|pointer| fraction_at(row, pointer.x)),
            ..filmstrip::Strip::default()
        };
        shown.paint(ui.painter(), row, &view.stage.palette);
        focus::ring_control(ui, &response, rect);
    }
    if let Some(to) = to {
        view.steer(seen.key, to);
    }
}

/// Where the arrows go while the row of pictures has the keyboard.
fn by_keys(ui: &Ui, response: &Response, seen: &Seen<'_>) -> Option<Steer> {
    if !response.has_focus() || !response.enabled() {
        return None;
    }
    let arrows = EventFilter { horizontal_arrows: true, ..EventFilter::default() };
    keeps::focused(ui, response.id, arrows);
    let ways = [(Key::ArrowLeft, -SKIP), (Key::ArrowRight, SKIP)];
    let pressed = |(key, by): (Key, f64)| {
        let is_pressed = ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        is_pressed.then_some(Steer::GoTo(seen.now.at + by))
    };
    ways.into_iter().find_map(pressed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_bar_keeps_what_the_user_needs_most() {
        let wide = |own| match own {
            Wish::Mute => 40.0,
            Wish::Steps => 80.0,
            Wish::Volume => 120.0,
            Wish::Speeds => 200.0,
        };
        let shown = |room| granted(room, wide).len();
        assert_eq!([39.0, 40.0, 239.0, 240.0, 440.0].map(shown), [0, 1, 2, 3, 4]);
    }
}
