//! The column of controls in a settings card: every row's controls end at the card's right padding,
//! and controls of one kind share one width, so their left edges line up too. Without it a stepper
//! or a dropdown that grew to show its value whole started further left than its neighbours, and a
//! card of rows read as a staircase (the Network group of Cloud storage).
//!
//! A card opens a [`Scope`] around its rows; a stepper and a panel dropdown ask
//! [`width`] for their width with the width they need. The answer is the widest a control of
//! that kind needed in this card on the pass before, so a card settles in one extra layout pass
//! (`request_discard`) whenever its widest control changes, and stays put after that. Outside a
//! scope a control keeps the width it needs.
//!
//! The scopes stack: a card inside a card's row (a popover) has a column of its own.

use egui::{Context, Id};

/// The kinds of control that share a width in a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A number stepper ("− 250 +"), typed or not.
    Stepper,
    /// A settings row's dropdown (`dropdown::Look::Panel`).
    Dropdown,
}

const KINDS: usize = 2;

impl Kind {
    const fn index(self) -> usize {
        match self {
            Self::Stepper => 0,
            Self::Dropdown => 1,
        }
    }
}

/// The widths of one card's column: what the last pass agreed on and what this pass needs.
#[derive(Clone, Copy, Debug, Default)]
struct Widths {
    known: [f32; KINDS],
    widest: [f32; KINDS],
}

/// The open scopes, innermost last.
#[derive(Clone, Debug, Default)]
struct Stack(Vec<(Id, Widths)>);

fn stack_id() -> Id {
    Id::unique("ui_widgets column stack")
}

/// A card's column while its rows are drawn (module doc); [`Scope::close`] ends it.
#[must_use = "a scope ends with close"]
pub struct Scope {
    id: Id,
}

/// Opens the column of the card `id` (module doc).
pub fn open(ctx: &Context, id: Id) -> Scope {
    let known = ctx.data(|data| data.get_temp::<[f32; KINDS]>(id)).unwrap_or_default();
    ctx.data_mut(|data| {
        let stack = data.get_temp_mut_or_default::<Stack>(stack_id());
        stack.0.push((id, Widths { known, widest: [0.0; KINDS] }));
    });
    Scope { id }
}

impl Scope {
    /// Ends the column: keeps what this pass needed for the next, and lays the pass out again
    /// when that moved.
    pub fn close(self, ctx: &Context) {
        let ended = ctx.data_mut(|data| {
            let stack = data.get_temp_mut_or_default::<Stack>(stack_id());
            let at = stack.0.iter().rposition(|(id, _)| *id == self.id)?;
            let (_, widths) = stack.0.remove(at);
            data.insert_temp(self.id, widths.widest);
            Some(widths)
        });
        let moved = ended.is_some_and(|widths| {
            widths
                .known
                .iter()
                .zip(widths.widest)
                .any(|(known, widest)| (known - widest).abs() > 0.5)
        });
        if moved {
            ctx.request_discard("a card's column of controls changed its width");
        }
    }
}

/// The width a control of `kind` that needs `needed` takes (module doc): the card's widest of
/// that kind, never less than `needed`.
pub fn width(ctx: &Context, kind: Kind, needed: f32) -> f32 {
    ctx.data_mut(|data| {
        let stack = data.get_temp_mut_or_default::<Stack>(stack_id());
        let Some((_, widths)) = stack.0.last_mut() else { return needed };
        let index = kind.index();
        let (Some(widest), Some(known)) = (widths.widest.get_mut(index), widths.known.get(index))
        else {
            return needed;
        };
        *widest = widest.max(needed);
        needed.max(*known)
    })
}

#[cfg(test)]
mod tests {
    use egui::{Align, Layout, vec2};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use crate::controls::dropdown::{Look, choose};
    use crate::controls::stepper::stepper;
    use crate::layout::panel::card;

    /// Regression: a wide value grew its stepper alone, so the rows of a card started at different
    /// places. In a card both steppers take the wider one's width and both dropdowns the wider
    /// one's, each ending at the card's right padding.
    #[test]
    fn controls_of_a_kind_share_the_cards_widest_width() {
        let mut harness = Harness::builder()
            .with_size(vec2(700.0, 300.0))
            .with_context_setup(|ctx| {
                ui_theme::test_support::install(ctx);
                crate::install(ctx);
            })
            .build_ui(|ui| {
                card(ui, None, |ui, rows| {
                    rows.setting(ui, ("Short", None), |ui| {
                        stepper(ui, "5", ("Fewer", "More"), 100.0);
                    });
                    rows.setting(ui, ("Long", None), |ui| {
                        stepper(ui, "1000 kbit/s at most", ("Lower", "Higher"), 100.0);
                    });
                    rows.setting(ui, ("Units", None), |ui| {
                        choose(ui, Look::Panel(100.0), &["days"], &mut 0, "Unit");
                    });
                    rows.setting(ui, ("Who", None), |ui| {
                        let options = ["The one running the game"];
                        choose(ui, Look::Panel(100.0), &options, &mut 0, "Card");
                    });
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    stepper(ui, "7", ("Less", "Plus"), 150.0);
                });
            });
        harness.run();
        let short = harness.get_by_label("5").rect();
        let long = harness.get_by_label("1000 kbit/s at most").rect();
        assert!(long.width() > 100.0, "grown: {long:?}");
        assert_eq!((short.left(), short.right()), (long.left(), long.right()), "one column");
        let unit = harness.get_by_label("Unit").rect();
        let who = harness.get_by_label("Card").rect();
        assert_eq!((unit.left(), unit.right()), (who.left(), who.right()), "one column");
        assert_eq!(unit.right(), short.right(), "every control ends at the padding");
        assert_eq!(harness.get_by_label("7").rect().width(), 150.0, "outside a card: its own");
    }
}
