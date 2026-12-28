//! The add-on's settings page: a switch per thing it does by itself, and the Discord channel a
//! clip can be sent to. Drawn on the app's theme and widgets by the kit's view runner; it reads
//! [`Model`] and says what the user asked for as an [`Ask`], and touches no file itself.
//!
//! The channel's address is typed into a masked field and leaves it with the save; the page says
//! only whether one is kept.

use bsp_i18n::{Kept, t};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bsp_addon_kit::view::Draw;
use bsp_cloud::secret::Secret;
use egui::{Ui, vec2};
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::chips::Tone;
use ui_widgets::controls::field::row_secret_field;
use ui_widgets::controls::info;
use ui_widgets::controls::toggles::switch;
use ui_widgets::layout::page as frame;
use ui_widgets::layout::panel::{card, group_title, message};

use crate::discord;
use crate::prefs::Prefs;

/// The view's id in `addon.json`.
pub const VIEW: &str = "settings";
/// The narrowest of the page's two columns (the storage add-ons' number).
const COLUMN_MIN: f32 = 520.0;
/// How often the page looks at its model (our own).
const REFRESH: Duration = Duration::from_millis(500);

/// What the page shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Model {
    pub prefs: Prefs,
    /// A Discord channel is set.
    pub has_channel: bool,
    /// Why the score of Counter-Strike 2 is not read although it is switched on.
    pub cs2_problem: Option<Kept>,
    /// Why Deadlock's matches are not followed although that is switched on.
    pub deadlock_problem: Option<Kept>,
}

/// What the user asked for.
pub enum Ask {
    Switch(Prefs),
    Channel(Secret),
    ForgetChannel,
}

#[derive(Default)]
struct Page {
    typed: String,
}

impl Page {
    fn show(&mut self, ui: &mut Ui, model: &Model) -> Vec<Ask> {
        let mut asks = Vec::new();
        frame::area("matches page").show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let right = |ui: &mut Ui, (page, asks): &mut (&mut Self, &mut Vec<Ask>)| {
                page.channel(ui, model, asks);
            };
            let left = |ui: &mut Ui, (_, asks): &mut (&mut Self, &mut Vec<Ask>)| {
                switches(ui, model, asks);
            };
            frame::columns(ui, &mut (self, &mut asks), COLUMN_MIN, left, Some(right));
        });
        asks
    }

    fn channel(&mut self, ui: &mut Ui, model: &Model, asks: &mut Vec<Ask>) {
        group_title(ui, "Discord");
        card(ui, None, |ui, rows| {
            let hint = if model.has_channel { t!("page.stored") } else { t!("page.from") };
            rows.setting(ui, (t!("page.webhook"), Some(hint)), |ui| {
                let field = row_secret_field(ui, &mut self.typed, ("", t!("page.webhook")));
                info::mark(ui, t!("page.webhook"), t!("page.webhook_how"));
                field
            });
            let address = discord::address(&self.typed);
            let is_wrong = !self.typed.trim().is_empty() && address.is_none();
            rows.setting(ui, (t!("page.channel"), None), |ui| {
                if model.has_channel && self.typed.is_empty() {
                    if Button::secondary(t!("page.remove")).show(ui).clicked() {
                        asks.push(Ask::ForgetChannel);
                    }
                    return;
                }
                let save = Button::primary(t!("page.save"));
                let is_pressed = ui.add_enabled_ui(address.is_some(), |ui| save.show(ui)).inner;
                if let Some(address) = address.filter(|_| is_pressed.clicked()) {
                    self.typed.clear();
                    asks.push(Ask::Channel(address));
                }
            });
            let (words, tone) = if is_wrong {
                (t!("page.wrong"), Tone::Warning)
            } else if model.has_channel {
                (t!("page.has_channel"), Tone::Neutral)
            } else {
                (t!("page.where"), Tone::Neutral)
            };
            message(ui, words, tone, None);
        });
    }
}

fn switches(ui: &mut Ui, model: &Model, asks: &mut Vec<Ask>) {
    group_title(ui, t!("page.title"));
    card(ui, None, |ui, rows| {
        let mut prefs = model.prefs;
        let Prefs { cs2, deadlock, tags, highlights, play, whole } = &mut prefs;
        let all: [(&str, &str, &str, &mut bool); 6] = [
            (t!("page.cs2"), t!("page.cs2_hint"), t!("page.cs2_how"), cs2),
            (t!("page.deadlock"), t!("page.deadlock_hint"), t!("page.deadlock_how"), deadlock),
            (t!("page.tags"), t!("page.tags_hint"), t!("page.tags_how"), tags),
            (
                t!("page.highlights"),
                t!("page.highlights_hint"),
                t!("page.highlights_how"),
                highlights,
            ),
            (t!("page.play"), t!("page.play_hint"), t!("page.how"), play),
            (t!("page.whole"), t!("page.whole_hint"), t!("page.whole_how"), whole),
        ];
        for (label, hint, how, on) in all {
            rows.setting(ui, (label, Some(hint)), |ui| {
                switch(ui, on, label);
                info::mark(ui, label, how);
            });
        }
        let problems = [
            model.cs2_problem.as_ref().filter(|_| model.prefs.cs2),
            model.deadlock_problem.as_ref().filter(|_| model.prefs.deadlock),
        ];
        for problem in problems.into_iter().flatten() {
            message(ui, &problem.said(), Tone::Warning, None);
        }
        if prefs != model.prefs {
            asks.push(Ask::Switch(prefs));
        }
    });
}

/// The page as a view's draw; what the user asks for goes to `post`.
pub fn draw(shown: Arc<Mutex<Model>>, post: impl Fn(Ask) + Send + 'static) -> Draw {
    let mut page = Page::default();
    Box::new(move |ui, _anchor| {
        let model = shown.lock().unwrap_or_else(PoisonError::into_inner).clone();
        for ask in page.show(ui, &model) {
            if let Ask::Switch(prefs) = &ask {
                // The next pass shows the switch where the user put it.
                shown.lock().unwrap_or_else(PoisonError::into_inner).prefs = *prefs;
            }
            post(ask);
        }
        // What the program found out meanwhile shows without a move of the mouse.
        ui.ctx().request_repaint_after(REFRESH);
    })
}

#[cfg(test)]
mod tests {
    use bsp_model::settings::Theme;
    use egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use ui_theme::{test_support, theme};

    use super::*;

    type State = (Page, Model, Vec<Ask>);

    fn harness(model: Model, tone: Theme, width: f32) -> Harness<'static, State> {
        let egui_theme = if tone == Theme::Light { egui::Theme::Light } else { egui::Theme::Dark };
        Harness::builder()
            .with_size(vec2(width, 680.0))
            .with_theme(egui_theme)
            .with_context_setup(move |ctx| {
                test_support::install_with(ctx, tone);
                ui_widgets::install(ctx);
            })
            .build_ui_state(
                |ui, (page, model, asks): &mut State| {
                    let frame = theme::palette(ui.ctx()).frame;
                    ui.painter().rect_filled(ui.max_rect(), 0, frame);
                    asks.extend(page.show(ui, model));
                },
                (Page::default(), model, Vec::new()),
            )
    }

    fn shot(harness: &mut Harness<'_, State>, name: &str) {
        test_support::shots::save(harness, &format!("matches-{name}")).unwrap();
    }

    #[test]
    fn each_switch_asks_for_its_own_change() {
        let mut harness = harness(Model::default(), Theme::Dark, 1212.0);
        harness.run();
        shot(&mut harness, "off");
        harness.get_by_role_and_label(Role::Switch, "Tag clips").click();
        harness.run();
        let asks = std::mem::take(&mut harness.state_mut().2);
        // The model stands still here, so every pass after the click asks nothing more.
        let [Ask::Switch(prefs)] = asks.as_slice() else { panic!("{} asks", asks.len()) };
        assert_eq!(*prefs, Prefs { tags: true, ..Prefs::default() });
    }

    #[test]
    fn every_row_has_a_tip_in_plain_words() {
        let mut harness = harness(Model::default(), Theme::Dark, 1212.0);
        harness.run();
        let rows = [
            ("Counter-Strike 2 score", t!("page.cs2_how")),
            ("Deadlock matches", t!("page.deadlock_how")),
            ("Tag clips", t!("page.tags_how")),
            ("Highlights after every match", t!("page.highlights_how")),
            ("Record whole matches", t!("page.whole_how")),
            ("Channel webhook", t!("page.webhook_how")),
            ("Play of the game after every match", t!("page.how")),
        ];
        for (name, words) in rows {
            assert!(harness.query_by_label(words).is_none(), "{name}: closed");
            let mark = harness.get_by(|node| {
                let is_button = node.role() == Role::Button;
                is_button && node.label().is_some_and(|label| label.contains(name))
            });
            mark.hover();
            harness.run_steps(60);
            harness.get_by_label(words);
        }
        shot(&mut harness, "how");
    }

    #[test]
    fn a_webhook_is_saved_masked_and_leaves_the_field() {
        let mut harness = harness(Model::default(), Theme::Light, 1212.0);
        harness.run();
        let field = |harness: &mut Harness<'_, State>, text: &str| {
            let field = harness.get_by_role_and_label(Role::PasswordInput, "Channel webhook");
            field.click();
            harness.run();
            harness.get_by_role_and_label(Role::PasswordInput, "Channel webhook").type_text(text);
            harness.run();
        };
        field(&mut harness, "https://evil.example/hush");
        harness.get_by_label("This is no Discord webhook address.");
        harness.get_by_label("Save").click();
        harness.run();
        assert!(harness.state().2.is_empty());
        harness.state_mut().0.typed.clear();
        field(&mut harness, "https://discord.com/api/webhooks/1/hush");
        assert!(harness.query_by_label_contains("hush").is_none(), "it shows as dots");
        shot(&mut harness, "webhook-light");
        harness.get_by_label("Save").click();
        harness.run();
        assert!(matches!(harness.state().2.as_slice(), [Ask::Channel(_)]));
        assert_eq!(harness.state().0.typed, "");
    }

    #[test]
    fn a_problem_shows_while_its_switch_is_on() {
        let all = Prefs {
            cs2: true,
            deadlock: true,
            tags: true,
            highlights: true,
            play: true,
            whole: true,
        };
        let mut model = Model {
            prefs: Prefs { whole: false, ..all },
            has_channel: true,
            cs2_problem: Some(bsp_i18n::kept!("cs2.not_found")),
            deadlock_problem: Some(bsp_i18n::kept!("deadlock.no_log")),
        };
        let mut on = harness(model.clone(), Theme::Dark, 640.0);
        on.run();
        on.get_by_label_contains("was not found");
        on.get_by_label_contains("wrote no log");
        shot(&mut on, "on-narrow");
        on.get_by_label("Remove").click();
        on.run();
        assert!(matches!(on.state().2.as_slice(), [Ask::ForgetChannel]));
        model.prefs.cs2 = false;
        let mut off = harness(model, Theme::Dark, 640.0);
        off.run();
        assert!(off.query_by_label_contains("was not found").is_none());
    }
}
