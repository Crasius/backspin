//! Boards of the Add-ons page as the maintainer reads them, in German: the states of
//! `others_walkthrough` and `updates_walkthrough`. What an add-on says itself is German too, as in a
//! package that ships.

use backspin_contract::link::{AddonState, Condition, FromHost, Looks, NewVersion, Step, Updates};
use backspin_contract::package::{Opening, Opens, Permission, Wish};
use bsp_model::settings::Theme;
use egui::accesskit::Role;
use ui_theme::test_support::shots;

use super::Stage;
use super::others_walkthrough::{addons, click, says, started};
use super::updates_walkthrough::newer;
use crate::app::host::fake::{self, FakeHost};

/// The words of the add-ons, by the add-on and their place in its package.
const GERMAN: [(&str, &str, &str); 17] = [
    ("apex", "description", "Clippt deine Knocks und Eliminierungen."),
    ("cs2", "description", "Clippt deine Kills, Aces und Clutches."),
    ("cs2", "permissions.0.reason", "um zu merken, wann du einen Kill machst"),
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

fn german(name: &str, mut addons: Vec<AddonState>) -> (Stage, FakeHost) {
    for own in &mut addons {
        let words = GERMAN.iter().filter(|(id, ..)| *id == own.package.id);
        let words = words.map(|(_, place, word)| ((*place).to_owned(), (*word).to_owned()));
        own.package.translations.insert("de".to_owned(), words.collect());
        own.condition = Condition::Working;
    }
    let (mut stage, host) = started(&format!("addons-shots-{name}"), addons);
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
    let (mut stage, _host) = german("on", addons(&["league", "notes"]));
    notes(&mut stage);
    click(&mut stage, Role::Button, "League of Legends, Was es darf");
    shoot(&mut stage, "needs-switch-on");

    let (mut stage, _host) = german("chain", addons(&["matches", "league", "notes"]));
    notes(&mut stage);
    shoot(&mut stage, "needs-switch-on-chain");

    let mut without = addons(&["notes"]);
    without.retain(|own| own.package.id != "league");
    let (mut stage, _host) = german("missing", without);
    notes(&mut stage);
    shoot(&mut stage, "needs-missing");

    let (mut stage, _host) = german("off", addons(&[]));
    click(&mut stage, Role::Switch, "League of Legends");
    shoot(&mut stage, "needed-switch-off");

    let (mut stage, _host) = german("rests", addons(&["league"]));
    shoot(&mut stage, "needs-rests");

    let (mut stage, _host) = german("goes-with", addons(&["notes", "discord"]));
    notes(&mut stage);
    shoot(&mut stage, "goes-with");
}

/// Two new versions, the first one at `step`, and one that does not run on this Backspin.
fn versions(step: Step, other: Step) -> Vec<NewVersion> {
    let news = "Bemerkt Kills wieder nach dem Spiel-Update vom 12. Januar.";
    let cs2 = NewVersion { step, ..newer("cs2", "Counter-Strike 2", "1.3.0", news) };
    let matches = newer("matches", "Matches", "1.2.1", "Zeigt auch Matches ohne Clip.");
    let valorant = newer("valorant", "VALORANT", "2.0.0", "Liest den neuen Killfeed.");
    let cannot = Some("Braucht Backspin 0.9.0".to_owned());
    vec![cs2, NewVersion { step: other, ..matches }, NewVersion { cannot, ..valorant }]
}

#[test]
#[ignore = "shots: only writes boards of the Add-ons page; run with BSP_SHOTS set and --ignored"]
fn new_versions_of_add_ons_in_german() {
    let (mut stage, host) = german("updates", fake::addons());
    shoot(&mut stage, "updates-before");
    click(&mut stage, Role::Button, "Nach Updates suchen");
    says(&mut stage, &host, versions(Step::Offered, Step::Offered));
    shoot(&mut stage, "updates-offered");
    says(&mut stage, &host, versions(Step::Done, Step::Loading(70)));
    shoot(&mut stage, "updates-running");
    says(&mut stage, &host, Vec::new());
    shoot(&mut stage, "updates-none");
    let why = "Backspin hat backspin-clips.com nicht erreicht. Prüfe deine Verbindung.";
    let looks = Looks::Failed(why.to_owned());
    host.say(FromHost::Updates(Updates { looks, versions: Vec::new() }));
    stage.settle();
    shoot(&mut stage, "updates-no-list");

    let (mut stage, host) = german("stops", addons(&[]));
    let league =
        newer("league", "League of Legends", "2.0.0", "Jedes Match hat eine eigene Seite.");
    let mut all = versions(Step::Offered, Step::Offered);
    all.insert(1, league);
    says(&mut stage, &host, all);
    shoot(&mut stage, "updates-stops");

    let (mut stage, host) = german("asks", fake::addons());
    says(&mut stage, &host, versions(Step::Offered, Step::Offered));
    let wish = |permission, reason: &str| Wish { permission, reason: reason.to_owned() };
    host.say(FromHost::WantsMore {
        path: "cs2.bspaddon".to_owned(),
        addon: "cs2".to_owned(),
        name: "Counter-Strike 2".to_owned(),
        version: "1.3.0".to_owned(),
        sum: "5e0f".to_owned(),
        wishes: vec![
            wish(Permission::Internet("stats.example".to_owned()), "um Ränge zu zeigen"),
            wish(Permission::ChangeClips, "um Clips nach ihrer Runde zu benennen"),
        ],
        opens: vec![Opening {
            game: "cs2".to_owned(),
            what: Opens::Host("replays.example".to_owned()),
        }],
    });
    stage.settle();
    shoot(&mut stage, "updates-asks");
}

#[test]
#[ignore = "shots: only writes boards of the Add-ons page; run with BSP_SHOTS set and --ignored"]
fn what_an_add_on_needs_from_the_list_in_german() {
    let without = |off: &[&str]| {
        let mut addons = addons(off);
        addons.retain(|own| own.package.id != "league");
        addons
    };
    let league =
        || NewVersion { before: None, ..newer("league", "League of Legends", "1.4.0", "") };
    let (mut stage, host) = german("load", without(&["notes"]));
    says(&mut stage, &host, vec![league()]);
    click(&mut stage, Role::Switch, "Match Notes");
    shoot(&mut stage, "needs-load");

    let (mut stage, host) = german("install", without(&[]));
    says(&mut stage, &host, vec![league()]);
    shoot(&mut stage, "needs-install");

    let mut addons = fake::addons();
    for own in addons.iter_mut().filter(|own| own.package.id == "cs2") {
        own.came_with = Some("1.1.0".to_owned());
        own.package.setup.games =
            vec![r#"{"id":"cs2","poll":{"port":2999},"report":{"hosts":["a.example"]}}"#.into()];
    }
    let (mut stage, _host) = german("back", addons);
    click(&mut stage, Role::Button, "Details zu Counter-Strike 2");
    shoot(&mut stage, "updates-back");
}
