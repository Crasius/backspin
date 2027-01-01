//! Walkthrough of the Network and Upload hours cards (`kit_storage::network`) on the page of
//! Backspin Cloud, in both languages: what each control changes, and the speed test's row in this
//! add-on's words.

use backspin_contract::storage::{Found, Line, Speed, SpeedTest, StorageOp, StorageState};
use bsp_i18n::{LANGUAGES, set_language};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable as _;

use crate::bench::{AT, Page, click, goes, painted, type_into};
use crate::cloud::{shown, state};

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
        line: "Geschwindigkeit der Verbindung",
        hours: "Zeiten festlegen",
        test: "Geschwindigkeit testen",
        testing: "Wird getestet…",
        uploading: "Upload-Geschwindigkeit wird getestet… 84 Mbit/s, noch 6 s",
        tested: "121 Mbit/s zu Backspin Cloud; getestet",
        typed: "Uploads brauchen 80 % davon frei.",
    },
];

fn line(page: &Page) -> Line {
    page.state().storage().line.expect("a line of its own")
}

fn switched(page: &mut Page, label: &str) -> Line {
    click(page, label, Some(Role::Switch));
    line(page)
}

#[test]
fn the_network_cards_take_the_limits_in_both_languages() {
    for (language, words) in LANGUAGES.iter().zip(&WORDS) {
        set_language(language);
        let mut page = shown(&state("running"));
        assert_eq!(line(&page), Line::default());
        assert_eq!(switched(&mut page, words.limit).most, Some(50_000_000));
        assert!(switched(&mut page, words.metered).metered);

        page.get_by_role_and_label(Role::TextInput, words.line).scroll_to_me();
        page.run();
        type_into(&mut page, Role::TextInput, words.line, "500");
        page.key_press(egui::Key::Enter);
        page.run();
        assert_eq!(line(&page).speed, Some(500_000_000));
        assert!(painted(&page, words.typed));

        click(&mut page, words.hours, Some(Role::Button));
        let line = line(&page);
        assert_eq!(line.hours.len(), 1);
        assert!(line.metered && line.most.is_some(), "the others stay");
    }
}

#[test]
fn the_speed_test_names_backspin_cloud_in_both_languages() {
    for (language, words) in LANGUAGES.iter().zip(&WORDS) {
        set_language(language);
        let is = state("running");
        let mut page = shown(&is);
        click(&mut page, words.test, Some(Role::Button));
        assert_eq!(page.state().asked(), [StorageOp::Measure]);
        page.get_by_label(words.testing);

        let of = |speed: Speed| StorageState { speed, ..is.state.clone() };
        let test = Some(SpeedTest::Uploading { left: 6, rate: Some(84_000_000) });
        goes(&mut page, of(Speed { asks: 1, test, ..Speed::default() }));
        page.get_by_label(words.uploading);

        let found = Some(Found { at: AT, upload: 121_000_000 });
        goes(&mut page, of(Speed { asks: 1, done: 1, found, ..Speed::default() }));
        assert!(painted(&page, words.tested));
    }
}
