//! Boards of the Add-ons page as the maintainer reads them, in German: the states of
//! `others_walkthrough`. What an add-on says itself is German too, as in a package that ships.

use backspin_contract::link::{AddonState, Condition};
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use ui_theme::test_support::shots;

use super::Stage;
use super::others_walkthrough::{addons, click, started};

/// The words of the add-ons, by the add-on and their place in its package.
const GERMAN: [(&str, &str, &str); 16] = [
    ("apex", "description", "Clippt deine Knocks und Eliminierungen."),
    ("cs2", "description", "Clippt deine Kills, Aces und Clutches."),
    ("finals", "description", "Clippt deine Eliminierungen und Team-Wipes."),
    ("valorant", "description", "Clippt deine Kills und Multi-Kills."),
    ("league", "description", "Clippt deine Kills und kennt jedes Match."),
    ("league", "permissions.0.reason", "um zu merken, wann du einen Kill machst"),
    ("aim", "name", "Aim-Trainer"),
    ("aim", "description", "Zeigt deinen Highscore neben dem Clip des Laufs."),
    ("highlights", "description", "Schneidet deine besten Momente zu einem Film."),
    ("matches", "description", "Ordnet deine Clips nach Matches, mit dem Ergebnis."),
    ("discord", "description", "Postet einen Clip in deinen Discord-Kanal."),
    ("notes", "description", "Deine Notizen zu jedem Match."),
    ("notes", "needs_addons.league.why", "um deine Notizen neben jedem Match zu zeigen"),
    ("notes", "goes_with.discord.why", "um eine Notiz mit ihrem Clip zu schicken"),
    ("cloud-s3", "name", "Eigener Speicher"),
    ("cloud-s3", "description", "Bewahrt ältere Clips in deinem Speicher auf."),
];

fn german(name: &str, mut addons: Vec<AddonState>) -> Stage {
    for own in &mut addons {
        let words = GERMAN.iter().filter(|(id, ..)| *id == own.package.id);
        let words = words.map(|(_, place, word)| ((*place).to_owned(), (*word).to_owned()));
        own.package.translations.insert("de".to_owned(), words.collect());
        own.condition = Condition::Working;
    }
    let (mut stage, _host) = started(&format!("addons-shots-{name}"), addons);
    stage.speak(bsp_i18n::Language::of_tag("de").expect("the app speaks German"));
    stage.settle();
    stage
}

/// Writes what stands there in both themes.
fn shoot(stage: &mut Stage, name: &str) {
    for (theme, name) in [(Theme::Light, format!("{name}-light")), (Theme::Dark, name.to_owned())] {
        ui_theme::theme::activate(&stage.harness.ctx, theme);
        stage.settle();
        shots::save(&stage.harness, &name).unwrap();
    }
}

#[test]
#[ignore = "shots: only writes boards of the Add-ons page; run with BSP_SHOTS set and --ignored"]
fn add_ons_that_need_each_other_in_german() {
    let notes = |stage: &mut Stage| click(stage, Role::Switch, "Match Notes");
    let mut stage = german("on", addons(&["league", "notes"]));
    notes(&mut stage);
    click(&mut stage, Role::Button, "League of Legends, Was es darf");
    shoot(&mut stage, "needs-switch-on");

    let mut stage = german("chain", addons(&["matches", "league", "notes"]));
    notes(&mut stage);
    shoot(&mut stage, "needs-switch-on-chain");

    let mut without = addons(&["notes"]);
    without.retain(|own| own.package.id != "league");
    let mut stage = german("missing", without);
    notes(&mut stage);
    shoot(&mut stage, "needs-missing");

    let mut stage = german("off", addons(&[]));
    click(&mut stage, Role::Switch, "League of Legends");
    shoot(&mut stage, "needed-switch-off");

    let mut stage = german("rests", addons(&["league"]));
    shoot(&mut stage, "needs-rests");

    let mut stage = german("goes-with", addons(&["notes", "discord"]));
    notes(&mut stage);
    shoot(&mut stage, "goes-with");
}
