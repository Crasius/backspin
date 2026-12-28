//! The add-on's settings page in four tabs: which games are read and what clips get, with the
//! Discord channel one can be sent to; how a highlights video is cut ([`crate::montage::Cut`]); how
//! a play of the game is made ([`crate::play::Options`]); and what the library and a clip's menu
//! show. The finer choices of a switch show while it is on. Drawn on the app's theme and widgets by the kit's view runner; it reads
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

use crate::montage::Cut;
use crate::play::Options;
use crate::prefs::{Library, Menu, Picked, Prefs, Sending};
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
/// What a highlights video's rows offer, in milliseconds and in kills (our own).
const LONGEST: [u32; 4] = [30_000, 60_000, 120_000, ALL];
const LEAD: [u32; 4] = [1_000, 3_000, 5_000, 8_000];
const REST: [u32; 4] = [1_000, 2_000, 4_000, 6_000];
const FEWEST: [u32; 4] = [1, 3, 5, 10];
/// The files Discord takes, in MiB: from any server, and from one of boost level 2 and 3.
const LARGEST: [u32; 3] = [10, 50, 100];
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

/// A row's name, hint and tip.
type Words<'a> = [&'a str; 3];

/// The columns' contents: the page and what the user changes.
type Both<'a> = (&'a mut Page, &'a mut Prefs, &'a mut Vec<Ask>);

impl Page {
    fn show(&mut self, ui: &mut Ui, model: &Model) -> Vec<Ask> {
        let mut asks = Vec::new();
        let mut prefs = model.prefs;
        frame::area("matches page").show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let names = [t!("page.title"), t!("page.cut"), t!("options.title"), t!("page.library")];
            tabs::tabs(ui, ui.scope_id().with("matches tabs"), &names, &mut self.tab);
            ui.add_space(tokens::SPACE_L);
            let tab = self.tab;
            let mut both: Both<'_> = (self, &mut prefs, &mut asks);
            let left = |ui: &mut Ui, (page, prefs, _): &mut Both<'_>| match tab {
                1 => highlights(ui, prefs),
                2 => page.play(ui, model, prefs),
                3 => library(ui, &mut prefs.library),
                _ => {
                    games(ui, model, prefs);
                    ui.add_space(tokens::SPACE_L);
                    whole(ui, prefs);
                }
            };
            let right = |ui: &mut Ui, (page, prefs, asks): &mut Both<'_>| match tab {
                1 => each_moment(ui, &mut prefs.cut),
                2 => {
                    let of = chosen(prefs, page.game);
                    let has_region = of.is_none_or(|game| game == game_league::GAME.id);
                    change(prefs, page.game, |options| title_and_sound(ui, options, has_region));
                }
                3 => menu(ui, &mut prefs.menu),
                _ => {
                    tags(ui, prefs);
                    ui.add_space(tokens::SPACE_L);
                    page.channel(ui, model, prefs, asks);
                }
            };
            frame::columns(ui, &mut both, COLUMN_MIN, left, Some(right));
        });
        if prefs != model.prefs {
            asks.push(Ask::Switch(prefs));
        }
        asks
    }

    /// How a play is made and what it will look like.
    fn play(&mut self, ui: &mut Ui, model: &Model, prefs: &mut Prefs) {
        shown_part(ui, prefs, &mut self.game);
        ui.add_space(tokens::SPACE_L);
        let of = chosen(prefs, self.game);
        let is_shown =
            |sample: &&Sample| of.is_none_or(|game| sample.source.sidecar.game.as_str() == game);
        let sample = model.samples.iter().find(is_shown);
        let game = sample.map(|sample| sample.source.sidecar.game.as_str());
        self.preview.show(ui, sample, &prefs.of(game.unwrap_or_default()));
    }

    fn channel(&mut self, ui: &mut Ui, model: &Model, prefs: &mut Prefs, asks: &mut Vec<Ask>) {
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
            if model.has_channel {
                let how = &mut prefs.discord;
                let words = [t!("page.words"), t!("page.words_hint"), t!("page.words_how")];
                toggle(ui, rows, words, &mut how.words);
                let words = [t!("page.largest"), t!("page.largest_hint"), t!("page.largest_how")];
                let largest = (&mut how.largest, Sending::default().largest);
                pick(ui, rows, words, &LARGEST, largest, |size| format!("{size} MB"));
            }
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

/// A row with a switch and its tip.
fn toggle(ui: &mut Ui, rows: &mut Rows, [label, hint, how]: Words<'_>, on: &mut bool) {
    rows.setting(ui, (label, Some(hint)), |ui| {
        switch(ui, on, label);
        info::mark(ui, label, how);
    });
}

/// The games whose matches are read.
fn games(ui: &mut Ui, model: &Model, prefs: &mut Prefs) {
    group_title(ui, t!("page.games"));
    card(ui, None, |ui, rows| {
        let words = [t!("page.league"), t!("page.league_hint"), t!("page.league_how")];
        toggle(ui, rows, words, &mut prefs.league);
        let words = [t!("page.cs2"), t!("page.cs2_hint"), t!("page.cs2_how")];
        toggle(ui, rows, words, &mut prefs.cs2);
        let words = [t!("page.deadlock"), t!("page.deadlock_hint"), t!("page.deadlock_how")];
        toggle(ui, rows, words, &mut prefs.deadlock);
        let problems = [
            model.cs2_problem.as_ref().filter(|_| model.prefs.cs2),
            model.deadlock_problem.as_ref().filter(|_| model.prefs.deadlock),
        ];
        for problem in problems.into_iter().flatten() {
            message(ui, &problem.said(), Tone::Warning, None);
        }
    });
}

/// Whether whole matches are recorded, and of which games.
fn whole(ui: &mut Ui, prefs: &mut Prefs) {
    group_title(ui, t!("page.whole"));
    card(ui, None, |ui, rows| {
        let how = t!("page.whole_how");
        toggle(ui, rows, [t!("page.whole"), t!("page.whole_hint"), how], &mut prefs.whole);
        if prefs.whole {
            let hint = t!("page.whole_game_hint");
            toggle(ui, rows, [game_league::GAME.name, hint, how], &mut prefs.whole_league);
            toggle(ui, rows, [cs2::GAME.name, hint, how], &mut prefs.whole_cs2);
        }
    });
}

/// Whether clips get tags, and which.
fn tags(ui: &mut Ui, prefs: &mut Prefs) {
    group_title(ui, t!("page.tags"));
    card(ui, None, |ui, rows| {
        let words = [t!("page.tags"), t!("page.tags_hint"), t!("page.tags_how")];
        toggle(ui, rows, words, &mut prefs.tags);
        if !prefs.tags {
            return;
        }
        let Picked { who, mode, result, run } = &mut prefs.tag;
        for (label, hint, on) in [
            (t!("page.tag_who"), t!("page.tag_who_hint"), who),
            (t!("page.tag_mode"), t!("page.tag_mode_hint"), mode),
            (t!("page.tag_result"), t!("page.tag_result_hint"), result),
            (t!("page.tag_run"), t!("page.tag_run_hint"), run),
        ] {
            toggle(ui, rows, [label, hint, t!("page.tag_how")], on);
        }
    });
}

/// When a highlights video is made, and how long it is.
fn highlights(ui: &mut Ui, prefs: &mut Prefs) {
    let usual = Prefs::default();
    group_title(ui, t!("page.cut"));
    card(ui, None, |ui, rows| {
        let words = [t!("page.highlights"), t!("page.highlights_hint"), t!("page.highlights_how")];
        toggle(ui, rows, words, &mut prefs.highlights);
        if prefs.highlights {
            let words = [t!("page.fewest"), t!("page.fewest_hint"), t!("page.fewest_how")];
            let fewest = (&mut prefs.fewest, usual.fewest);
            pick(ui, rows, words, &FEWEST, fewest, |kills| kills.to_string());
        }
        let words = [t!("page.longest"), t!("page.longest_hint"), t!("page.longest_how")];
        time(ui, rows, words, &LONGEST, (&mut prefs.cut.longest, usual.cut.longest));
        message(ui, t!("page.cut_from_now"), Tone::Neutral, None);
    });
}

/// How much of the match each part of a highlights video shows.
fn each_moment(ui: &mut Ui, cut: &mut Cut) {
    let usual = Cut::default();
    group_title(ui, t!("page.each"));
    card(ui, None, |ui, rows| {
        let words = [t!("page.before"), t!("page.before_hint"), t!("page.each_how")];
        time(ui, rows, words, &LEAD, (&mut cut.before, usual.before));
        let words = [t!("page.after"), t!("page.after_hint"), t!("page.each_how")];
        time(ui, rows, words, &REST, (&mut cut.after, usual.after));
    });
}

/// What the library shows of a match.
fn library(ui: &mut Ui, shown: &mut Library) {
    group_title(ui, t!("page.library"));
    card(ui, None, |ui, rows| {
        let how = t!("page.library_how");
        toggle(ui, rows, [t!("page.line"), t!("page.line_hint"), how], &mut shown.line);
        toggle(ui, rows, [t!("page.kills"), t!("page.kills_hint"), how], &mut shown.kills);
        toggle(ui, rows, [t!("page.group"), t!("page.group_hint"), how], &mut shown.group);
        if shown.group {
            toggle(ui, rows, [t!("page.items"), t!("page.items_hint"), how], &mut shown.items);
            toggle(ui, rows, [t!("page.damage"), t!("page.damage_hint"), how], &mut shown.damage);
        }
    });
}

/// The entries of a clip's menu.
fn menu(ui: &mut Ui, wanted: &mut Menu) {
    group_title(ui, t!("page.menu"));
    card(ui, None, |ui, rows| {
        let Menu { copy, highlights, play, day, clean, phone } = wanted;
        for (label, on) in [
            (t!("page.menu_copy"), copy),
            (t!("page.menu_highlights"), highlights),
            (t!("options.title"), play),
            (t!("page.menu_day"), day),
            (t!("page.menu_clean"), clean),
            (t!("page.menu_phone"), phone),
        ] {
            rows.setting(ui, (label, None), |ui| {
                switch(ui, on, label);
                info::mark(ui, label, t!("page.menu_how"));
            });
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
            toggle(ui, rows, [label, hint, how], on);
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
            toggle(ui, rows, [kind.label(), hint, t!("options.sound_how")], on);
        }
    });
}

/// [`pick`] of a time, in milliseconds.
fn time(ui: &mut Ui, rows: &mut Rows, words: Words<'_>, times: &[u32], chosen: (&mut u32, u32)) {
    pick(ui, rows, words, times, chosen, seconds);
}

/// A row that picks one of `values`, each called as `name` says; the `usual` one has the dot.
fn pick(
    ui: &mut Ui,
    rows: &mut Rows,
    [label, hint, how]: Words<'_>,
    values: &[u32],
    (chosen, usual): (&mut u32, u32),
    name: impl Fn(u32) -> String,
) {
    let names: Vec<String> = values.iter().map(|value| name(*value)).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let place = |of: u32| values.iter().position(|value| *value == of);
    rows.setting(ui, (label, Some(hint)), |ui| {
        // Past the end chooses none: a value only the file has.
        let mut at = place(*chosen).unwrap_or(values.len());
        let marked = place(usual).map(|at| (at, t!("options.suggested")));
        // Two rows may offer the same value at the same place.
        let picked = ui.push_id(label, |ui| {
            tabs::segmented_marked(ui, Segments::Row, &names, &mut at, marked)
        });
        if picked.inner
            && let Some(value) = values.get(at)
        {
            *chosen = *value;
        }
        info::mark(ui, label, how);
    });
}

/// "Off", "0.7 s", "3 s", "2 min", "All".
fn seconds(millis: u32) -> String {
    if millis == 0 {
        return t!("options.off").to_owned();
    }
    if millis == ALL {
        return t!("options.all").to_owned();
    }
    if millis >= 60_000 && millis.is_multiple_of(60_000) {
        return format!("{} min", millis / 60_000);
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
            ("League of Legends matches", t!("page.league_how")),
            ("Counter-Strike 2 score", t!("page.cs2_how")),
            ("Deadlock matches", t!("page.deadlock_how")),
            ("Tag clips", t!("page.tags_how")),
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
        harness.state_mut().0.tab = 2;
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
        harness.state_mut().0.tab = 2;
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
    fn every_tab_fits_in_every_language() {
        let mut cut_off = Vec::new();
        for tag in ["en", "es", "de"] {
            bsp_i18n::set_language(bsp_i18n::Language::of_tag(tag).unwrap());
            for (name, width) in [("wide", 1212.0), ("narrow", 640.0)] {
                for tab in 0..4 {
                    let prefs = Prefs {
                        tags: true,
                        highlights: true,
                        whole: true,
                        per_game: true,
                        ..Prefs::default()
                    };
                    let model =
                        Model { prefs, has_channel: true, samples: samples(), ..Model::default() };
                    let mut harness = harness(model, Theme::Dark, width);
                    harness.state_mut().0.tab = tab;
                    harness.state_mut().0.game = 1;
                    harness.run();
                    shot(&mut harness, &format!("tab{tab}-{tag}-{name}"));
                    let found = test_support::clip_check::inspect_with_elisions(&mut harness);
                    cut_off.extend(found.iter().map(|one| format!("{tag} {name} {tab}: {one}")));
                }
            }
        }
        assert_eq!(cut_off, Vec::<String>::new());
    }

    #[test]
    fn a_switchs_finer_choices_show_while_it_is_on_and_change_alone() {
        let prefs = Prefs { tags: true, highlights: true, whole: true, ..Prefs::default() };
        let model = Model { prefs, has_channel: true, ..Model::default() };
        let mut harness = harness(model, Theme::Dark, 1212.0);
        harness.run();
        let mut pick = |tab, role, label: &str| {
            harness.state_mut().0.tab = tab;
            harness.run();
            harness.get_all_by_role_and_label(role, label).next().unwrap().click();
            harness.run();
            let asks = std::mem::take(&mut harness.state_mut().2);
            let [Ask::Switch(prefs)] = asks.as_slice() else { panic!("{label}: {}", asks.len()) };
            *prefs
        };
        let (switch, choice) = (Role::Switch, Role::RadioButton);
        let tag = Picked { result: false, ..prefs.tag };
        assert_eq!(pick(0, switch, "Result"), Prefs { tag, ..prefs });
        let league = pick(0, switch, "League of Legends");
        assert_eq!(league, Prefs { whole_league: false, ..prefs });
        let discord = Sending { largest: 50, ..prefs.discord };
        assert_eq!(pick(0, choice, "50 MB"), Prefs { discord, ..prefs });
        assert_eq!(pick(1, choice, "5"), Prefs { fewest: 5, ..prefs });
        let cut = |cut| Prefs { cut, ..prefs };
        assert_eq!(pick(1, choice, "2 min"), cut(Cut { longest: 120_000, ..prefs.cut }));
        assert_eq!(pick(1, choice, "8 s"), cut(Cut { before: 8_000, ..prefs.cut }));
        assert_eq!(pick(1, choice, "6 s"), cut(Cut { after: 6_000, ..prefs.cut }));
        let shown = Library { group: false, ..prefs.library };
        assert_eq!(pick(3, switch, "Clips together by match"), Prefs { library: shown, ..prefs });
        let menu = Menu { phone: false, ..prefs.menu };
        assert_eq!(pick(3, switch, "Send to phone"), Prefs { menu, ..prefs });
        harness.state_mut().1 = Model::default();
        harness.state_mut().0.tab = 0;
        harness.run();
        for label in ["Result", "League of Legends", "50 MB"] {
            assert!(harness.query_by_label(label).is_none(), "{label}: its switch is off");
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
        on.get_by_label("Remove").scroll_to_me();
        on.run();
        on.get_by_label("Remove").click();
        on.run();
        assert!(matches!(on.state().2.as_slice(), [Ask::ForgetChannel]));
        model.prefs.cs2 = false;
        let mut off = harness(model, Theme::Dark, 640.0);
        off.run();
        assert!(off.query_by_label_contains("was not found").is_none());
    }
}
