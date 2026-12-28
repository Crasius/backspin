//! Walkthroughs of the About page: its head and rows, the publisher's link, the translators, the search that finds
//! its rows, and the licences dialog with its search, a package's licence, Back, Escape, Copy and
//! Copy all.

use bsp_i18n::LANGUAGES;
use bsp_model::settings::Settings;
use egui::accesskit::Role;
use egui::{Key, OutputCommand, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_theme::test_support::{clip_check, shots};

use super::Settle as _;
use super::{NOTICES, Scratch, State, harness, press, search, show_page, shows};
use crate::ui::about::licences;
use crate::{Action, Page};

const AREA: Vec2 = vec2(1212.0, 900.0);

fn copied(harness: &Harness<'_, State>) -> Option<String> {
    harness.output().platform_output.commands.iter().find_map(|command| match command {
        OutputCommand::CopyText(text) => Some(text.clone()),
        _ => None,
    })
}

fn is_open(harness: &Harness<'_, State>, title: &str) -> bool {
    harness.query_by_role_and_label(Role::Heading, title).is_some()
}

/// The head with the version, the build line and the publisher, then Licences and For bug reports;
/// the link asks the shell to open the site, Copy version copies the build.
#[test]
fn about_shows_the_build_the_publisher_and_its_rows_and_the_link_opens_the_site() {
    let scratch = Scratch::new("about-page");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    show_page(&mut harness, Page::About);
    assert!(shows(&harness, "Backspin 0.3.0"));
    assert!(shows(&harness, "Built 20 November 2026"));
    assert!(shows(&harness, "By Northbyte"));
    assert!(harness.query_by_label_contains("a3f91c2e0").is_none(), "the commit is not shown");
    for group in ["Licences", "For bug reports"] {
        assert!(harness.query_by_role_and_label(Role::Label, group).is_some(), "{group}");
    }
    for row in ["Backspin", "Third-party software", "Log files", "Settings file", "Activity"] {
        assert!(harness.query_by_role_and_label(Role::Label, row).is_some(), "{row}");
    }
    assert!(shows(&harness, "FSL-1.1-ALv2 licence, © 2026 Northbyte"));
    let count = crate::about::notices::parse(NOTICES).packages.len();
    assert!(shows(&harness, &format!("{count} packages Backspin is built with.")));
    press(&mut harness, Role::Link, "Northbyte");
    harness.run_settled();
    assert_eq!(harness.state().actions.last(), Some(&Action::OpenLink("https://northbyte.sh/")));
    press(&mut harness, Role::Button, "Copy version");
    harness.step();
    assert_eq!(
        copied(&harness).as_deref(),
        Some("Backspin 0.3.0, built 2026-11-20, commit a3f91c2e0")
    );
}

/// The PC's parts, and beside them what is recommended for it with the part it follows from.
#[test]
fn about_shows_the_pc_and_where_the_recommendation_comes_from() {
    use bsp_ipc::Notice;
    use bsp_model::control::codec_test::{CodecTests, CodecVerdict};
    use bsp_model::control::{CodecSupport, EncodeSupport, GpuInfo};
    use bsp_model::units::ByteSize;

    let scratch = Scratch::new("about-pc");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    show_page(&mut harness, Page::About);
    assert!(harness.query_by_role_and_label(Role::Label, "Processor").is_none(), "not known");
    for (gib, buffer) in [(32, "RAM"), (16, "SSD")] {
        let machine = ui_base::platform::Machine {
            processor: Some("AMD Ryzen 7 7800X3D".to_owned()),
            memory: Some(ByteSize::from_gib(gib).as_bytes()),
            memory_mhz: Some(3600),
            refresh_hz: Some(144),
        };
        harness.state_mut().page_mut().advice =
            crate::page::encoder::recommended::Advice::new(machine);
        let works = Some(CodecVerdict::Works);
        let card = GpuInfo {
            luid: 7,
            name: "AMD Radeon RX 6800 XT".to_owned(),
            dedicated_memory: ByteSize::from_gib(16),
            driver: 7,
            is_default: true,
            encode: EncodeSupport {
                hevc: CodecSupport::TenBit,
                h264: CodecSupport::EightBit,
                tests: CodecTests { hevc: works, h264: works, ..Default::default() },
                ..Default::default()
            },
        };
        harness.state_mut().page_mut().on_notice(&Notice::Gpus(vec![card]));
        harness.run_settled();
        for said in ["Your PC", "AMD Ryzen 7 7800X3D", "AMD Radeon RX 6800 XT", "SSD, 1\u{a0}TB"] {
            assert!(shows(&harness, said), "{said}");
        }
        assert!(shows(&harness, &format!("{gib}\u{a0}GB, 3600\u{a0}MHz")));
        assert!(shows(&harness, "Recommended for this PC"));
        assert!(shows(&harness, "Codec: HEVC"));
        assert!(shows(&harness, "It passed the test on your graphics card."));
        assert!(shows(&harness, &format!("Replay buffer: {buffer}")), "{gib} GB");
        shots::save(&mut harness, &format!("settings-about-pc-{gib}")).unwrap();
    }
    for word in ["specs", "ryzen", "6800", "recommended"] {
        assert!(harness.state().page().finds(word).contains(&Page::About), "{word}");
    }
    for tag in ["en", "es", "de"] {
        bsp_i18n::set_language(bsp_i18n::Language::of_tag(tag).unwrap());
        for size in [AREA, vec2(508.0, 1700.0)] {
            harness.set_size(size);
            harness.run_settled();
            let found = clip_check::inspect_with_elisions(&mut harness);
            assert!(found.is_empty(), "{tag} {size}: {found:#?}");
            shots::save(&mut harness, &format!("settings-about-pc-{tag}-{}", size.x)).unwrap();
        }
    }
}

/// About says what the clips take and leads to Storage, and holds the switch of General's start
/// with Windows, which the search finds once.
#[test]
fn about_leads_to_storage_and_starts_backspin_with_windows() {
    use bsp_model::units::ByteSize;
    use bsp_store::library::view::{GameUsage, KindUsage};

    let scratch = Scratch::new("about-app");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    let usage = |gib, count| KindUsage { count, bytes: ByteSize::from_gib(gib) };
    harness.state_mut().page_mut().set_usage(&[GameUsage {
        game: bsp_model::game::GameId::new("cs2"),
        manual: usage(30, 40),
        auto: usage(20, 60),
        recording: usage(6, 2),
        export: usage(5, 1),
    }]);
    show_page(&mut harness, Page::About);
    super::writes_end(&harness);
    harness.run_settled();
    let folder = scratch.paths().clips_dir().display().to_string();
    let words = format!("56 GB used. 612 GB free on this drive. {folder}");
    assert!(shows(&harness, "Clip storage") && shows(&harness, &words), "{words}");
    press(&mut harness, Role::Button, "Open Storage");
    harness.run_settled();
    assert_eq!(harness.state().actions.last(), Some(&Action::Open(Page::Storage)));

    let was = harness.state().page().settings().general.start_with_windows;
    press(&mut harness, Role::Switch, "Start with Windows");
    harness.run_settled();
    assert_eq!(harness.state().page().settings().general.start_with_windows, !was);
    for word in ["start with windows", "clip storage"] {
        assert!(!harness.state().page().finds(word).contains(&Page::About), "{word}");
    }
    shots::save(&mut harness, "settings-about-app").unwrap();
}

/// Every contributed language is credited under Community translations by the name its translator
/// chose, and the button names the site and asks the shell for their page; the app's own languages
/// have no row.
#[test]
fn about_credits_every_translator_and_opens_their_page() {
    let scratch = Scratch::new("about-translations");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    show_page(&mut harness, Page::About);
    assert!(harness.query_by_role_and_label(Role::Label, "Community translations").is_some());
    for language in &LANGUAGES {
        let is_named = harness.query_by_role_and_label(Role::Label, language.name).is_some();
        assert_eq!(is_named, language.translator.is_some(), "{}", language.name);
        let Some(by) = &language.translator else { continue };
        assert!(shows(&harness, &format!("Translated by {}", by.name)));
        press(&mut harness, Role::Button, &format!("Open {} on {}", by.name, by.site));
        harness.run_settled();
        assert_eq!(harness.state().actions.last(), Some(&Action::OpenLink(by.url)));
    }
    shots::save(&mut harness, "settings-about-translations").unwrap();
}

/// The sidebar's search finds About's rows by their words.
#[test]
fn the_search_finds_abouts_rows() {
    let scratch = Scratch::new("about-search");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    for word in [
        "licence",
        "license",
        "third-party",
        "northbyte",
        "version",
        "logs",
        "activity",
        "translator",
    ] {
        assert_eq!(harness.state().page().finds(word), [Page::About], "{word}");
    }
    search(&mut harness, "licence");
    assert!(harness.query_by_role_and_label(Role::Label, "About, Licences").is_some());
    press(&mut harness, Role::Button, "Open the third-party licences");
    harness.run_settled();
    assert!(is_open(&harness, licences::TITLE.get()), "a result's Open opens the dialog");
}

/// The list: the search by name and by licence with its count, the empty state, a package's
/// licence with Back, Escape back to the list with the search kept, Copy, Copy all and Close.
#[test]
fn the_licences_dialog_searches_opens_a_package_and_goes_back() {
    let scratch = Scratch::new("about-licences");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    show_page(&mut harness, Page::About);
    press(&mut harness, Role::Button, "Open the third-party licences");
    harness.run_settled();
    assert!(is_open(&harness, licences::TITLE.get()));
    let field = harness.get_by_role(Role::TextInput);
    assert!(field.is_focused(), "the search has the focus as the dialog opens");
    field.type_text("symphonia-core");
    harness.run_settled();
    assert!(shows(&harness, "1 package"), "the count in the field");
    let row = harness.query_all_by_role(Role::Button).find(|node| {
        node.accesskit_node().label().is_some_and(|label| label.starts_with("symphonia-core,"))
    });
    let row = row.expect("the package's row");
    assert_eq!(row.accesskit_node().label().as_deref(), Some("symphonia-core, MPL-2.0"));
    row.click();
    harness.run_settled();
    let heading = harness
        .query_all_by_role(Role::Heading)
        .find(|node| node.accesskit_node().label().is_some_and(|label| label == "symphonia-core"));
    assert!(heading.is_some(), "the package's licence");
    assert!(shows(&harness, "Mozilla Public License 2.0 (MPL-2.0)"));
    assert!(shows(&harness, "Source: https://github.com/pdeljanov/Symphonia"));
    assert!(shows(&harness, "In: Backspin.exe"));
    press(&mut harness, Role::Button, "Copy the licence");
    harness.step();
    assert!(copied(&harness).is_some_and(|text| text.contains("Mozilla Public License")));
    press(&mut harness, Role::Button, "Back to the licences");
    harness.run_settled();
    assert!(is_open(&harness, licences::TITLE.get()), "Back returns to the list");
    assert_eq!(harness.get_by_role(Role::TextInput).value().as_deref(), Some("symphonia-core"));
    let row = harness.query_all_by_role(Role::Button).find(|node| {
        node.accesskit_node().label().is_some_and(|label| label.starts_with("symphonia-core,"))
    });
    row.expect("the row again").click();
    harness.run_settled();
    harness.key_press(Key::Escape);
    harness.run_settled();
    assert!(is_open(&harness, licences::TITLE.get()), "Escape on a licence returns to the list");
    let field = harness.get_by_role(Role::TextInput);
    field.type_text("zzz");
    harness.run_settled();
    assert!(shows(&harness, "No package matches \u{201c}symphonia-corezzz\u{201d}"));
    assert!(shows(&harness, "Search by a package's name or a licence, such as MIT."));
    press(&mut harness, Role::Button, "Copy all");
    harness.step();
    assert_eq!(copied(&harness).as_deref(), Some(NOTICES), "Copy all copies the whole file");
    harness.key_press(Key::Escape);
    harness.run_settled();
    assert!(!is_open(&harness, licences::TITLE.get()), "Escape on the list closes the dialog");
    press(&mut harness, Role::Button, "Open the third-party licences");
    harness.run_settled();
    assert_eq!(harness.get_by_role(Role::TextInput).value().as_deref(), Some(""), "a new search");
    press(&mut harness, Role::Button, licences::CLOSE.get());
    harness.run_settled();
    assert!(!is_open(&harness, licences::TITLE.get()), "Close");
}

/// The licence search by a licence's id finds only packages under it.
#[test]
fn the_licences_search_finds_packages_by_their_licence() {
    let scratch = Scratch::new("about-by-licence");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    show_page(&mut harness, Page::About);
    press(&mut harness, Role::Button, "Open the third-party licences");
    harness.run_settled();
    harness.get_by_role(Role::TextInput).type_text("mpl");
    harness.run_settled();
    let rows: Vec<String> = harness
        .query_all_by_role(Role::Button)
        .filter_map(|node| node.accesskit_node().label())
        .filter(|label| label.contains(", "))
        .collect();
    assert!(!rows.is_empty(), "packages under MPL");
    assert!(rows.iter().all(|row| row.contains("MPL")), "{rows:?}");
}

/// The app's own licence opens without Back; Escape closes it.
#[test]
fn backspin_own_licence_opens_its_text_and_escape_closes_it() {
    let scratch = Scratch::new("about-own");
    let mut harness = harness(&scratch, Settings::default(), AREA);
    show_page(&mut harness, Page::About);
    press(&mut harness, Role::Button, "View the licence of Backspin");
    harness.run_settled();
    assert!(is_open(&harness, "Backspin"), "the own licence's title");
    assert!(shows(&harness, "A Competing Use"), "LICENSE's text");
    assert!(harness.query_by_role_and_label(Role::Button, "Back to the licences").is_none());
    let close = harness.get_by_role_and_label(Role::Button, licences::CLOSE.get());
    assert!(close.accesskit_node().is_focused(), "Close has the focus");
    harness.key_press(Key::Escape);
    harness.run_settled();
    assert!(
        harness.query_by_role_and_label(Role::Button, licences::CLOSE.get()).is_none(),
        "closed"
    );
}
