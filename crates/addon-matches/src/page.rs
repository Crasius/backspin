//! The add-on's settings page in two tabs: a switch per thing it does by itself with the Discord
//! channel a clip can be sent to, and how a play of the game is made ([`crate::play::Options`]). Drawn on the app's theme and widgets by the kit's view runner; it reads
//! [`Model`] and says what the user asked for as an [`Ask`], and touches no file itself.
//!
//! The channel's address is typed into a masked field and leaves it with the save; the page says
//! only whether one is kept.

use bsp_i18n::{Kept, decimal, t};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bsp_addon_kit::view::Draw;
use bsp_cloud::secret::Secret;
use bsp_model::clip::AudioTrackKind;
use egui::{Ui, vec2};
use ui_theme::theme::tokens;
use ui_widgets::controls::buttons::Button;
use ui_widgets::controls::chips::Tone;
use ui_widgets::controls::field::row_secret_field;
use ui_widgets::controls::info;
use ui_widgets::controls::tabs::{self, Segments};
use ui_widgets::controls::toggles::switch;
use ui_widgets::layout::page as frame;
use ui_widgets::layout::panel::{Rows, card, group_title, message};

use crate::play::Options;
use crate::prefs::Prefs;
use crate::preview::{Preview, Sample};
use crate::{cs2, deadlock, discord};

/// The view's id in `addon.json`.
pub const VIEW: &str = "settings";
/// The narrowest of the page's two columns (the storage add-ons' number).
const COLUMN_MIN: f32 = 520.0;
/// The times of a play a row offers, in milliseconds (our own).
const BEFORE: [u32; 6] = [1_000, 3_000, 5_000, 8_000, 10_000, ALL];
const AFTER: [u32; 5] = [2_000, 4_000, 6_000, 8_000, ALL];
const TITLE: [u32; 3] = [1_500, 2_500, 4_000];
const FADE: [u32; 5] = [0, 400, 700, 1_000, 2_000];
const ENDING: [u32; 4] = [0, 600, 1_200, 2_000];
/// As much as the clip holds.
const ALL: u32 = u32::MAX;
/// The games a play can be of.
static GAMES: [&bsp_integration::Game; 3] = [&game_league::GAME, &cs2::GAME, &deadlock::GAME];
/// How often the page looks at its model (our own).
const REFRESH: Duration = Duration::from_millis(500);

/// What the page shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    pub prefs: Prefs,
    /// A Discord channel is set.
    pub has_channel: bool,
    /// Why the score of Counter-Strike 2 is not read although it is switched on.
    pub cs2_problem: Option<Kept>,
    /// Why Deadlock's matches are not followed although that is switched on.
    pub deadlock_problem: Option<Kept>,
    /// The plays the preview can show, one of each game with a match that has one, the newest
    /// first.
    pub samples: Arc<[Sample]>,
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
    /// The tab that shows, by its place in the row.
    tab: usize,
    /// The game whose options show, by its place in [`GAMES`].
    game: usize,
    preview: Preview,
}

impl Page {
    fn show(&mut self, ui: &mut Ui, model: &Model) -> Vec<Ask> {
        let mut asks = Vec::new();
        frame::area("matches page").show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let names = [t!("page.title"), t!("options.title")];
            tabs::tabs(ui, ui.scope_id().with("matches tabs"), &names, &mut self.tab);
            ui.add_space(tokens::SPACE_L);
            if self.tab == 1 {
                let mut prefs = model.prefs;
                let preview = &mut self.preview;
                let left = |ui: &mut Ui, (prefs, game): &mut (&mut Prefs, &mut usize)| {
                    shown_part(ui, prefs, game);
                    ui.add_space(tokens::SPACE_L);
                    let of = chosen(prefs, **game);
                    let is_shown = |sample: &&Sample| {
                        of.is_none_or(|game| sample.source.sidecar.game.as_str() == game)
                    };
                    let sample = model.samples.iter().find(is_shown);
                    let game = sample.map(|sample| sample.source.sidecar.game.as_str());
                    preview.show(ui, sample, &prefs.of(game.unwrap_or_default()));
                };
                let right = |ui: &mut Ui, (prefs, game): &mut (&mut Prefs, &mut usize)| {
                    let of = chosen(prefs, **game);
                    let has_region = of.is_none_or(|game| game == game_league::GAME.id);
                    change(prefs, **game, |options| title_and_sound(ui, options, has_region));
                };
                let mut both = (&mut prefs, &mut self.game);
                frame::columns(ui, &mut both, COLUMN_MIN, left, Some(right));
                if prefs != model.prefs {
                    asks.push(Ask::Switch(prefs));
                }
                return;
            }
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
        let Prefs { cs2, deadlock, tags, highlights, whole, .. } = &mut prefs;
        let all: [(&str, &str, &str, &mut bool); 5] = [
            (t!("page.cs2"), t!("page.cs2_hint"), t!("page.cs2_how"), cs2),
            (t!("page.deadlock"), t!("page.deadlock_hint"), t!("page.deadlock_how"), deadlock),
            (t!("page.tags"), t!("page.tags_hint"), t!("page.tags_how"), tags),
            (
                t!("page.highlights"),
                t!("page.highlights_hint"),
                t!("page.highlights_how"),
                highlights,
            ),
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

/// The game whose options show; `None` while every game has the same.
fn chosen(prefs: &Prefs, game: usize) -> Option<&'static str> {
    GAMES.get(game).filter(|_| prefs.per_game).map(|game| game.id)
}

/// Lets `edit` change the options that show. Only a change gives a game options of its own.
fn change(prefs: &mut Prefs, game: usize, edit: impl FnOnce(&mut Options)) {
    let game = chosen(prefs, game);
    let old = game.map_or(prefs.options, |game| prefs.of(game));
    let mut new = old;
    edit(&mut new);
    if new != old {
        *prefs.of_mut(game) = new;
    }
}

/// Whether plays are made, and how much of the match one shows.
fn shown_part(ui: &mut Ui, prefs: &mut Prefs, game: &mut usize) {
    group_title(ui, t!("options.title"));
    card(ui, None, |ui, rows| {
        rows.setting(ui, (t!("page.play"), Some(t!("page.play_hint"))), |ui| {
            switch(ui, &mut prefs.play, t!("page.play"));
            info::mark(ui, t!("page.play"), t!("page.how"));
        });
        rows.setting(ui, (t!("options.per_game"), Some(t!("options.per_game_hint"))), |ui| {
            switch(ui, &mut prefs.per_game, t!("options.per_game"));
            info::mark(ui, t!("options.per_game"), t!("options.per_game_how"));
        });
        if prefs.per_game {
            rows.setting(ui, (t!("options.of_game"), None), |ui| {
                let names = GAMES.map(|game| game.name);
                tabs::segmented_marked(ui, Segments::Row, &names, game, None);
            });
        }
        let usual = Options::default();
        change(prefs, *game, |options| {
            let words = [t!("options.before"), t!("options.before_hint"), t!("options.before_how")];
            time(ui, rows, words, &BEFORE, (&mut options.before, usual.before));
            let words = [t!("options.after"), t!("options.after_hint"), t!("options.after_how")];
            time(ui, rows, words, &AFTER, (&mut options.after, usual.after));
        });
        message(ui, t!("options.from_now"), Tone::Neutral, None);
    });
}

fn title_and_sound(ui: &mut Ui, options: &mut Options, has_region: bool) {
    let usual = Options::default();
    group_title(ui, t!("options.cover"));
    card(ui, None, |ui, rows| {
        let words = [t!("options.shown"), t!("options.shown_hint"), t!("options.shown_how")];
        time(ui, rows, words, &TITLE, (&mut options.title, usual.title));
        let words = [t!("options.fade"), t!("options.fade_hint"), t!("options.fade_how")];
        time(ui, rows, words, &FADE, (&mut options.fade, usual.fade));
        let words = [t!("options.ending"), t!("options.ending_hint"), t!("options.ending_how")];
        time(ui, rows, words, &ENDING, (&mut options.ending, usual.ending));
        let label = t!("options.facts");
        rows.setting(ui, (label, Some(t!("options.facts_hint"))), |ui| {
            switch(ui, &mut options.facts, label);
            info::mark(ui, label, t!("options.facts_how"));
        });
        if !options.facts {
            return;
        }
        let facts = [
            (
                t!("options.name"),
                t!("options.name_hint"),
                t!("options.name_how"),
                &mut options.name,
            ),
            (
                t!("options.score"),
                t!("options.score_hint"),
                t!("options.score_how"),
                &mut options.score,
            ),
        ];
        // Only League of Legends tells a server.
        let region = has_region.then_some((
            t!("options.region"),
            t!("options.region_hint"),
            t!("options.region_how"),
            &mut options.region,
        ));
        for (label, hint, how, on) in facts.into_iter().chain(region) {
            rows.setting(ui, (label, Some(hint)), |ui| {
                switch(ui, on, label);
                info::mark(ui, label, how);
            });
        }
    });
    ui.add_space(tokens::SPACE_L);
    group_title(ui, t!("options.sound"));
    card(ui, None, |ui, rows| {
        let tracks = [
            (AudioTrackKind::Game, t!("options.game_hint"), &mut options.game),
            (AudioTrackKind::System, t!("options.system_hint"), &mut options.system),
            (AudioTrackKind::Microphone, t!("options.microphone_hint"), &mut options.microphone),
        ];
        for (kind, hint, on) in tracks {
            rows.setting(ui, (kind.label(), Some(hint)), |ui| {
                switch(ui, on, kind.label());
                info::mark(ui, kind.label(), t!("options.sound_how"));
            });
        }
    });
}

/// A row named by `words` (its name, hint and tip) that picks one of `times`, in milliseconds;
/// the `usual` one has the dot.
fn time(
    ui: &mut Ui,
    rows: &mut Rows,
    [label, hint, how]: [&str; 3],
    times: &[u32],
    (chosen, usual): (&mut u32, u32),
) {
    let names: Vec<String> = times.iter().map(|time| seconds(*time)).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let place = |of: u32| times.iter().position(|time| *time == of);
    rows.setting(ui, (label, Some(hint)), |ui| {
        // Past the end chooses none: a time only the file has.
        let mut at = place(*chosen).unwrap_or(times.len());
        let marked = place(usual).map(|at| (at, t!("options.suggested")));
        // Two rows may offer the same time at the same place.
        let picked = ui.push_id(label, |ui| {
            tabs::segmented_marked(ui, Segments::Row, &names, &mut at, marked)
        });
        if picked.inner
            && let Some(time) = times.get(at)
        {
            *chosen = *time;
        }
        info::mark(ui, label, how);
    });
}

/// "Off", "0.7 s", "3 s", "All".
fn seconds(millis: u32) -> String {
    if millis == 0 {
        return t!("options.off").to_owned();
    }
    if millis == ALL {
        return t!("options.all").to_owned();
    }
    let places = usize::from(!millis.is_multiple_of(1_000));
    t!("options.seconds", number = decimal(f64::from(millis) / 1_000.0, places))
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
            .with_size(vec2(width, 800.0))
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
    fn the_play_of_the_game_has_a_tab_of_its_own() {
        let mut harness = harness(Model::default(), Theme::Dark, 1212.0);
        harness.run();
        assert!(harness.query_by_label("Play of the game after every match").is_none());
        harness.get_by_role_and_label(Role::Tab, "Play of the game").click();
        harness.run();
        shot(&mut harness, "play");
        harness.get_by_label_contains("only to new plays");
        let mut pick = |role, label: &str| {
            harness.get_by_role_and_label(role, label).click();
            harness.run();
            let asks = std::mem::take(&mut harness.state_mut().2);
            let [Ask::Switch(prefs)] = asks.as_slice() else { panic!("{label}: {}", asks.len()) };
            *prefs
        };
        let (base, all) = (Prefs::default(), Options::default());
        let with = |options| Prefs { options, ..base };
        let play = pick(Role::Switch, "Play of the game after every match");
        assert_eq!(play, Prefs { play: true, ..base });
        assert_eq!(pick(Role::Switch, "Game"), with(Options { game: false, ..all }));
        assert_eq!(pick(Role::Switch, "Other apps"), with(Options { system: false, ..all }));
        assert_eq!(pick(Role::Switch, "Microphone"), with(Options { microphone: false, ..all }));
        assert_eq!(pick(Role::Switch, "Account name"), with(Options { name: false, ..all }));
        assert_eq!(pick(Role::Switch, "KDA and damage"), with(Options { score: false, ..all }));
        assert_eq!(pick(Role::Switch, "Server"), with(Options { region: false, ..all }));
        assert_eq!(pick(Role::Switch, "Match details"), with(Options { facts: false, ..all }));
        // Each time is picked by a part no other row has.
        assert_eq!(pick(Role::RadioButton, "10 s"), with(Options { before: 10_000, ..all }));
        assert_eq!(pick(Role::RadioButton, "6 s"), with(Options { after: 6_000, ..all }));
        assert_eq!(pick(Role::RadioButton, "1.5 s"), with(Options { title: 1_500, ..all }));
        assert_eq!(pick(Role::RadioButton, "0.4 s"), with(Options { fade: 400, ..all }));
        assert_eq!(pick(Role::RadioButton, "0.6 s"), with(Options { ending: 600, ..all }));
    }

    #[test]
    fn each_game_can_have_choices_of_its_own() {
        let mut harness = harness(Model::default(), Theme::Dark, 1212.0);
        harness.state_mut().0.tab = 1;
        harness.run();
        assert!(harness.query_by_label("Deadlock").is_none());
        let mut click = |role, label: &str| {
            harness.get_all_by_role_and_label(role, label).next().unwrap().click();
            harness.run();
            // The program keeps what was asked, as `draw` does.
            let (_, model, asks) = harness.state_mut();
            if let Some(Ask::Switch(prefs)) = asks.first() {
                model.prefs = *prefs;
            }
            asks.clear();
            let prefs = model.prefs;
            harness.run();
            harness.state_mut().2.clear();
            prefs
        };
        let on = click(Role::Switch, "Different settings per game");
        assert!(on.per_game);
        // To look at a game changes nothing.
        assert_eq!(click(Role::RadioButton, "Deadlock"), on);
        let own = click(Role::Switch, "KDA and damage");
        let own = [own, click(Role::RadioButton, "All")][1];
        let before = Options { before: ALL, score: false, ..Options::default() };
        assert_eq!(own.of("deadlock"), before);
        assert_eq!((own.options, own.of("cs2")), (Options::default(), Options::default()));
        shot(&mut harness, "per-game");
        assert!(harness.query_by_label("Server").is_none(), "Deadlock tells none");
    }

    fn samples() -> Arc<[Sample]> {
        let source = crate::montage::Source {
            video: std::env::var_os("BSP_STILL").map(Into::into).unwrap_or_default(),
            sidecar: crate::sessions::tests::clip(
                "cs2",
                None,
                1_000,
                &[("kill", 12), ("kill", 14)],
            ),
        };
        let card = crate::card::Card {
            name: "Backspin Player".to_owned(),
            is_account: true,
            run: "Double kill".to_owned(),
            ..Default::default()
        };
        let play = crate::play::pick(std::slice::from_ref(&source), &[]).unwrap();
        Arc::new([Sample { card, play, source }])
    }

    #[test]
    fn the_preview_follows_the_choices_and_rests_unless_it_plays() {
        let mut harness = harness(Model::default(), Theme::Dark, 1212.0);
        harness.state_mut().0.tab = 1;
        harness.run();
        harness.get_by_label_contains("after your first match with a kill");
        harness.state_mut().1.samples = samples();
        // `run` ends only once nothing asks for a frame.
        harness.run();
        harness.get_by_label("Lasts 12.2 s");
        harness.get_by_label_contains("Game, Other apps, Microphone");
        shot(&mut harness, "preview");
        harness.state_mut().1.prefs.options =
            Options { before: 1_000, system: false, ..Options::default() };
        harness.run();
        harness.get_by_label("Lasts 10.2 s");
        harness.get_by_label_contains("Game, Microphone");
        harness.get_by_label("Play the preview").click();
        harness.run_steps(8);
        assert!(harness.ctx.has_requested_repaint(), "it plays");
        // Past the title, which is 2.5 s long, the clip's picture stands alone.
        harness.run_steps(10);
        shot(&mut harness, "preview-plays");
        harness.get_by_label("Stop the preview").click();
        harness.run();
        harness.get_by_label("Play the preview");
        assert!(harness.state().2.is_empty(), "it changes nothing");
    }

    #[test]
    fn the_plays_tab_fits_in_every_language() {
        for tag in ["en", "es", "de"] {
            bsp_i18n::set_language(bsp_i18n::Language::of_tag(tag).unwrap());
            for (name, width) in [("wide", 1212.0), ("narrow", 640.0)] {
                let model = Model { samples: samples(), ..Model::default() };
                let mut harness = harness(model, Theme::Dark, width);
                harness.state_mut().0.tab = 1;
                harness.state_mut().1.prefs.per_game = true;
                harness.state_mut().0.game = 1;
                harness.run();
                shot(&mut harness, &format!("play-{tag}-{name}"));
                let found = test_support::clip_check::inspect_with_elisions(&mut harness);
                assert_eq!(found, Vec::<String>::new(), "{tag}, {name}");
            }
        }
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
            ..Prefs::default()
        };
        let mut model = Model {
            prefs: Prefs { whole: false, ..all },
            has_channel: true,
            cs2_problem: Some(bsp_i18n::kept!("cs2.not_found")),
            deadlock_problem: Some(bsp_i18n::kept!("deadlock.no_log")),
            samples: Arc::default(),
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
