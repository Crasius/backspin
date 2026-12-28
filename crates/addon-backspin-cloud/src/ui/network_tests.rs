//! Walkthrough of the Network and Upload hours cards (`bsp_addon_kit::view::network`) on this page,
//! in both languages: what each control asks for, and the speed test's row in this add-on's words.

use bsp_addon_kit::uploads::measure::Run;
use bsp_cloud::settings::{LineMeasurement, NetworkLimits};
use bsp_i18n::{LANGUAGES, set_language};
use bsp_model::time::WallTime;
use bsp_model::units::Bitrate;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::tests::{State, asked, shown, state};
use super::{Ask, Model};

/// The cards' words in one language.
struct Words {
    limit: &'static str,
    metered: &'static str,
    line: &'static str,
    hours: &'static str,
    test: &'static str,
    testing: &'static str,
    uploading: &'static str,
    tested: &'static str,
    typed: &'static str,
}

/// English and German, as [`LANGUAGES`].
const WORDS: [Words; 2] = [
    Words {
        limit: "Limit upload speed",
        metered: "Upload on metered connections",
        line: "Line speed",
        hours: "Set hours",
        test: "Test speed",
        testing: "Testing…",
        uploading: "Testing upload speed… 84 Mbit/s, 6 s left",
        tested: "121 Mbit/s to Backspin Cloud; tested",
        typed: "Uploads need 80 % of it free.",
    },
    Words {
        limit: "Upload-Geschwindigkeit begrenzen",
        metered: "Über getaktete Verbindungen hochladen",
        line: "Geschwindigkeit der Leitung",
        hours: "Zeiten festlegen",
        test: "Geschwindigkeit testen",
        testing: "Testet…",
        uploading: "Upload-Geschwindigkeit wird getestet… 84 Mbit/s, noch 6 s",
        tested: "121 Mbit/s zu Backspin Cloud; getestet",
        typed: "Uploads brauchen 80 % davon frei.",
    },
];

pub(super) const MEASURED: LineMeasurement = LineMeasurement {
    at: WallTime::from_unix_millis(1_794_519_000_000),
    interface: 7,
    upload: Bitrate::from_mbps(121),
    download: None,
};

/// Some painted words of the page hold `part`: a row's hint is painted, not a node.
fn painted(page: &Harness<'_, State>, part: &str) -> bool {
    page.output().shapes.iter().any(|clipped| {
        matches!(&clipped.shape, egui::epaint::Shape::Text(text) if text.galley.text().contains(part))
    })
}

/// What the page asked for since the last look, past the pointer's coming to it.
fn asks(page: &mut Harness<'_, State>) -> Vec<Ask> {
    let mut asks = std::mem::take(&mut page.state_mut().2);
    asks.retain(|ask| *ask != Ask::Back);
    asks
}

/// The one change of the rules in `asks`, taken by the page's model as the add-on takes it.
fn taken(page: &mut Harness<'_, State>, asks: &[Ask]) -> NetworkLimits {
    let [Ask::Rules(rules)] = asks else { panic!("{asks:?}") };
    page.state_mut().1.settings = (**rules).clone();
    page.run();
    rules.network.clone()
}

fn switched(page: &mut Harness<'_, State>, label: &str) -> NetworkLimits {
    page.get_by_role_and_label(Role::Switch, label).scroll_to_me();
    page.run();
    page.get_by_role_and_label(Role::Switch, label).click();
    page.run();
    let asks = asks(page);
    taken(page, &asks)
}

#[test]
fn the_network_cards_take_the_limits_in_both_languages() {
    for (language, words) in LANGUAGES.iter().zip(&WORDS) {
        set_language(language);
        let mut page = shown(&state("running"));
        assert_eq!(page.state().1.settings.network, NetworkLimits::default());
        let limits = switched(&mut page, words.limit);
        assert_eq!(limits.rate_limit, Some(Bitrate::from_mbps(50)));
        assert!(limits.by_hand.rate_limit);
        assert!(switched(&mut page, words.metered).metered);

        page.get_by_role_and_label(Role::TextInput, words.line).scroll_to_me();
        page.run();
        page.get_by_role_and_label(Role::TextInput, words.line).click();
        page.run();
        page.get_by_role_and_label(Role::TextInput, words.line).type_text("500");
        page.run();
        page.key_press(egui::Key::Enter);
        page.run();
        let asks = asks(&mut page);
        let limits = taken(&mut page, &asks);
        assert_eq!(limits.line, Some(Bitrate::from_mbps(500)));
        assert_eq!(limits.quiet_line, Bitrate::from_mbps(100), "busy above 20 % of it");
        assert!(painted(&page, words.typed));

        let asks = asked(&mut page, words.hours);
        let limits = taken(&mut page, &asks);
        assert_eq!(limits.hours.len(), 1);
        assert!(limits.metered && limits.rate_limit.is_some(), "the others stay");
    }
}

#[test]
fn the_speed_test_names_backspin_cloud_in_both_languages() {
    for (language, words) in LANGUAGES.iter().zip(&WORDS) {
        set_language(language);
        let mut page = shown(&state("running"));
        assert_eq!(asked(&mut page, words.test), [Ask::Measure]);
        page.get_by_label(words.testing);

        let model: &mut Model = &mut page.state_mut().1;
        model.speed.asks = 1;
        let rate = Some(Bitrate::from_mbps(84));
        model.speed.run = Some(Run::Uploading { left: 6, rate });
        page.run();
        page.get_by_label(words.uploading);

        let model = &mut page.state_mut().1;
        model.settings.network.measured = Some(MEASURED);
        (model.speed.run, model.speed.done) = (None, 1);
        model.speed.local_now = MEASURED.at;
        page.run();
        assert!(painted(&page, words.tested));
    }
}
