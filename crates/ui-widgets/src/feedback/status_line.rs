//! A state as one line of text with one dot, as "Recording ready" in the library head and "Never
//! removed" in Settings: a 7 px dot, 7 px before 13 px words in the secondary colour. The
//! recorder's line says "THE FINALS, keeping the last 2:00". It is a status, not a control: it
//! takes no click and no focus, and screen readers hear it as a status with the whole line as its
//! name.
//!
//! - **Dot.** [`Dot::Live`] is the ready green dot, and the only one that moves: it breathes (its
//!   opacity from 1 to 0.35 and back over 2.4 s) while the buffer or a recording runs, as a
//!   bounded loop (UR-03) that stands still under reduced motion, while the window has no focus
//!   and once [`BREATH`]'s bound has passed. [`Dot::Quiet`] is a faint still dot (waiting,
//!   connecting); [`Dot::Warning`] and [`Dot::Error`] are rings in the warning and error colour,
//!   and their words take the primary text colour, so a problem never rests on the colour alone.
//! - **Elision.** The line is a lead (the game's name) and the rest ("keeping the last 2:00"). When
//!   it does not fit, its short form stands there ("THE FINALS, 2:00"), if it has one that does.
//!   Else the lead elides first, so the state stays readable; only when the lead has no room left
//!   does the whole line elide from its end. The whole line is the tooltip of a cut line.

use egui::accesskit::Role;
use egui::{Pos2, Rect, Response, Sense, Stroke, Ui, WidgetInfo, pos2};
use ui_theme::text;
use ui_theme::theme::tokens::{self, TypeRole};
use ui_theme::theme::{self, Palette, motion};

/// The dot's slot and its gap to the words (a 7 px dot, 7 px before the words); a ring of the same
/// size.
const DOT: f32 = tokens::STATUS_DOT;
const RING: f32 = tokens::STATUS_DOT;
const RING_WIDTH: f32 = 1.5;
const GAP: f32 = 7.0;
/// The least room the lead keeps before the whole line elides instead (our own number).
const LEAD_MIN: f32 = 32.0;
/// How far the dot fades at the middle of a breath.
const BREATH_DEPTH: f32 = 0.65;
/// The breath: a 2.4 s cycle, for at most a minute after the state last changed (our own bound: a
/// dot that breathes for hours is motion nobody asked for).
pub const BREATH: motion::Loop = motion::Loop { period: 2.4, bound: 60.0 };

/// The mark before the words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Dot {
    /// Ready, the buffer or a recording runs: the green dot, breathing while it records.
    Live,
    /// Waiting or connecting: a faint still dot.
    Quiet,
    /// A problem the recorder reports while it runs: the warning ring.
    Warning,
    /// The recorder does not run or cannot start: the error ring.
    Error,
}

/// What the line says: `lead` (the game, may be empty) and `rest` make the whole line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusLine {
    pub lead: String,
    pub rest: String,
    /// What stands there when the whole line has no room.
    pub short: Option<String>,
    pub dot: Dot,
}

impl StatusLine {
    /// A line without a lead ("Recorder not running").
    pub fn plain(text: impl Into<String>, dot: Dot) -> Self {
        Self { lead: String::new(), rest: text.into(), short: None, dot }
    }

    /// The whole line, as read and as its tooltip.
    pub fn text(&self) -> String {
        format!("{}{}", self.lead, self.rest)
    }

    /// The width the whole line takes.
    pub fn width(&self, ui: &Ui) -> f32 {
        RING + GAP + crate::elide::width(ui, &self.text(), TypeRole::Body.font())
    }

    /// The width it takes where at most `room` is free: the whole line's, its short form's, or all
    /// of the room.
    pub fn width_in(&self, ui: &Ui, room: f32) -> f32 {
        let whole = self.width(ui);
        if whole <= room {
            return whole;
        }
        self.short_in(ui, room - RING - GAP).map_or(room, |(_, width)| RING + GAP + width)
    }

    /// The short form and its width, where the words have `room` for it.
    fn short_in(&self, ui: &Ui, room: f32) -> Option<(&str, f32)> {
        let short = self.short.as_deref()?;
        let width = crate::elide::width(ui, short, TypeRole::Body.font());
        // The room may be this very width, less a rounding.
        (width <= room + 0.5).then_some((short, width))
    }

    /// Paints the line into `rect`, right-aligned in it and centred on its height; the words
    /// elide to the room as the module says.
    pub fn show(&self, ui: &mut Ui, rect: Rect) -> Response {
        let palette = theme::palette(ui.ctx());
        let whole = self.text();
        let response = ui.interact(rect, ui.scope_id().with("status line"), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Status, true, &whole));
        let color = match self.dot {
            Dot::Live | Dot::Quiet => palette.text_secondary,
            Dot::Warning | Dot::Error => palette.text_primary,
        };
        let room = (rect.width() - RING - GAP).max(0.0);
        let font = TypeRole::Body.font();
        let state = text::line(ui, &self.rest, font.clone(), color, f32::INFINITY);
        let has_lead = !self.lead.is_empty();
        let has_room = self.width(ui) <= rect.width() + 0.5;
        let short = if has_room { None } else { self.short_in(ui, room) };
        let (lead, tail, is_cut) = if let Some((short, _)) = short {
            (None, text::line(ui, short, font, color, f32::INFINITY), true)
        } else if let Some(left) = lead_room(room, state.size().x, has_lead) {
            let game = text::line(ui, &self.lead, font, color, left);
            let is_cut = game.elided;
            (Some(game), state, is_cut)
        } else {
            let line = text::line(ui, &whole, font, color, room);
            let is_cut = line.elided;
            (None, line, is_cut)
        };
        let words = lead.as_ref().map_or(0.0, |lead| lead.size().x) + tail.size().x;
        if ui.is_rect_visible(rect) {
            let left = (rect.right() - words - GAP - RING).max(rect.left());
            let center = pos2(left + RING / 2.0, rect.center().y);
            paint_dot(ui, center, (self.dot, breath_key(&whole, self.dot)), &palette);
            let mut x = left + RING + GAP;
            let y = rect.center().y - tail.size().y / 2.0;
            if let Some(lead) = lead {
                let width = lead.size().x;
                ui.painter().galley(pos2(x, y), lead, color);
                x += width;
            }
            ui.painter().galley(pos2(x, y), tail, color);
        }
        if is_cut { response.on_hover_text(whole) } else { response }
    }
}

/// The room the lead elides to, or `None` when the whole line elides from its end instead (no
/// lead, or too little room left beside the rest).
fn lead_room(room: f32, rest_width: f32, has_lead: bool) -> Option<f32> {
    let left = room - rest_width;
    (has_lead && left >= LEAD_MIN).then_some(left)
}

/// The loop's key: a new state (another game, recording after buffering) breathes anew; the
/// changing figures of the same state do not.
fn breath_key(whole: &str, dot: Dot) -> u64 {
    let words = whole.split(|c: char| c.is_ascii_digit()).next().unwrap_or_default();
    egui::Id::unique((dot, words)).value()
}

fn paint_dot(ui: &Ui, center: Pos2, (dot, key): (Dot, u64), palette: &Palette) {
    match dot {
        Dot::Live => {
            let id = ui.scope_id().with("status line breath");
            let alpha = BREATH.phase(ui.ctx(), id, key).map_or(1.0, |phase| {
                1.0 - BREATH_DEPTH * (std::f32::consts::PI * phase).sin().powi(2)
            });
            ui.painter().circle_filled(center, DOT / 2.0, palette.success.gamma_multiply(alpha));
        }
        Dot::Quiet => {
            ui.painter().circle_filled(center, DOT / 2.0, palette.text_faint);
        }
        Dot::Warning | Dot::Error => {
            let color = if dot == Dot::Warning { palette.warning } else { palette.error };
            let radius = RING / 2.0 - RING_WIDTH / 2.0;
            ui.painter().circle_stroke(center, radius, Stroke::new(RING_WIDTH, color));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use egui::accesskit::Role;
    use egui::{Key, Rect, pos2, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};
    use ui_theme::test_support;
    use ui_theme::theme::motion;

    use super::{Dot, LEAD_MIN, StatusLine, lead_room};

    #[test]
    fn the_status_is_one_named_line_that_takes_no_focus() {
        let mut harness = Harness::builder()
            .with_size(vec2(480.0, 60.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(|ui| {
                let line = StatusLine {
                    lead: "THE FINALS".to_owned(),
                    rest: ", keeping the last 2:00".to_owned(),
                    short: None,
                    dot: Dot::Live,
                };
                line.show(ui, Rect::from_min_size(pos2(0.0, 0.0), vec2(480.0, 40.0)));
            });
        harness.run();
        let node = harness.get_by_label("THE FINALS, keeping the last 2:00");
        assert_eq!(node.accesskit_node().role(), Role::Status);
        harness.key_press(Key::Tab);
        harness.run();
        assert_eq!(harness.ctx.memory(egui::Memory::focused), None, "a status, not a control");
    }

    #[test]
    fn only_the_live_dot_breathes_and_only_while_motion_is_on() {
        let dot = Rc::new(Cell::new(Dot::Live));
        let shown = Rc::clone(&dot);
        let mut harness = Harness::builder()
            .with_size(vec2(480.0, 60.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(move |ui| {
                let line =
                    StatusLine::plain("Counter-Strike 2, keeping the last 1:30", shown.get());
                line.show(ui, Rect::from_min_size(pos2(0.0, 0.0), vec2(480.0, 40.0)));
            });
        harness.run();
        let asked = |harness: &Harness<'_>| test_support::repaint_sources(&harness.ctx);
        assert_eq!(asked(&harness), Vec::<String>::new(), "reduced motion: the dot stands still");
        motion::set_reduced(&harness.ctx, false);
        harness.step();
        harness.step();
        assert!(!asked(&harness).is_empty(), "live with motion on: it breathes");
        for still in [Dot::Quiet, Dot::Warning, Dot::Error] {
            dot.set(still);
            harness.step();
            harness.step();
            assert_eq!(asked(&harness), Vec::<String>::new(), "{still:?} stands still");
        }
    }

    #[test]
    fn a_narrow_line_cuts_the_game_before_the_state() {
        assert_eq!(lead_room(300.0, 160.0, true), Some(140.0), "the game takes what is left");
        assert_eq!(lead_room(160.0 + LEAD_MIN, 160.0, true), Some(LEAD_MIN));
        assert_eq!(lead_room(170.0, 160.0, true), None, "too little: the whole line elides");
        assert_eq!(lead_room(300.0, 160.0, false), None, "no game: the line elides as one");
    }
}
