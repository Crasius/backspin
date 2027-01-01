//! Boards of the Add-ons page as the maintainer reads them, in German: the states of
//! `others_walkthrough`, and add-ons from elsewhere. What an add-on says itself is German too, as in a
//! package that ships.

use backspin_contract::link::{AddonState, Condition, FromHost};
use backspin_contract::package::{Permission, Wish};
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use ui_theme::test_support::shots;

use super::Stage;
use super::others_walkthrough::{addons, click, with_setup};
use crate::app::host::OpensSetup;
use crate::app::host::fake::FakeHost;

/// The words of the add-ons, by the add-on and their place in its package.
const GERMAN: [(&str, &str, &str); 15] = [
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
    ("cloud-s3", "description", "Speichert ältere Clips in deinem S3-Speicher."),
];

fn german(name: &str, addons: Vec<AddonState>) -> Stage {
    with_host(name, addons).0
}

/// The page as an installed Backspin has it.
fn with_host(name: &str, mut addons: Vec<AddonState>) -> (Stage, FakeHost) {
    for own in &mut addons {
        let words = GERMAN.iter().filter(|(id, ..)| *id == own.package.id);
        let words = words.map(|(_, place, word)| ((*place).to_owned(), (*word).to_owned()));
        own.package.translations.insert("de".to_owned(), words.collect());
        own.condition = Condition::Working;
    }
    let setup: OpensSetup = Box::new(|| Ok(()));
    let (mut stage, host) = with_setup(&format!("addons-shots-{name}"), addons, Some(setup));
    stage.speak(bsp_i18n::Language::of_tag("de").expect("the app speaks German"));
    stage.settle();
    (stage, host)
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

/// The question before a new add-on, before one that asks for nothing and before a version that wants
/// more, and the row of one in the list.
#[test]
#[ignore = "shots: only writes boards of the Add-ons page; run with BSP_SHOTS set and --ignored"]
fn an_add_on_from_elsewhere_in_german() {
    let mut all = addons(&["league", "notes"]);
    let at = all.iter().position(|own| own.package.id == "notes").unwrap();
    let mut theirs = AddonState { is_ours: false, is_on: true, ..all.remove(at) };
    theirs.package.author = "Mara Lindt".to_owned();
    theirs.package.setup.needs_addons.clear();
    theirs.package.setup.goes_with.clear();
    theirs.package.version = "1.2.0".to_owned();
    // A version that may do `has` and wants `wishes` of it beyond the one that is there.
    let asks = |version: &str, has: &[Wish], wishes: &[Wish]| {
        let mut package = theirs.package.clone();
        package.version = version.to_owned();
        package.description = "Deine Notizen zu jedem Match.".to_owned();
        package.setup.permissions = has.to_vec();
        let wishes = wishes.to_vec();
        FromHost::WantsMore {
            path: String::new(),
            package: Box::new(package),
            sum: String::new(),
            wishes,
        }
    };
    let wish = |permission, reason: &str| Wish { permission, reason: reason.to_owned() };
    let server = Permission::Internet("stats.example".to_owned());
    let all_wishes = [
        wish(server, "um die Ränge eines Matches zu zeigen"),
        wish(Permission::ChangeClips, "um einen Clip nach seiner Runde zu benennen"),
        wish(Permission::Game, "um zu merken, wann ein Match endet"),
        wish(Permission::Sound, "um den lautesten Moment eines Clips zu notieren"),
    ];
    let first = &all_wishes[..3];

    let (mut stage, host) = with_host("elsewhere", all.clone());
    host.say(asks("1.2.0", first, first));
    stage.settle();
    shoot(&mut stage, "elsewhere-question");
    click(&mut stage, Role::Button, "Abbrechen");
    host.say(asks("1.2.0", &[], &[]));
    stage.settle();
    shoot(&mut stage, "elsewhere-question-nothing");

    let mut there = theirs.clone();
    there.package.setup.permissions = first.to_vec();
    all.push(there);
    let (mut stage, host) = with_host("elsewhere-there", all);
    shoot(&mut stage, "elsewhere-row");
    host.say(asks("1.3.0", &all_wishes, &all_wishes[3..]));
    stage.settle();
    shoot(&mut stage, "elsewhere-update");
}

/// The page where a setup installed Backspin.
#[test]
#[ignore = "shots: only writes boards of the Add-ons page; run with BSP_SHOTS set and --ignored"]
fn the_page_with_the_setup_in_german() {
    let addons = addons(&["league", "timeline", "notes"]);
    let mut stage = german("setup", addons);
    shoot(&mut stage, "setup-head");
}
