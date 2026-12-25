//! A switch to German and back: the words the stage keeps for the open clip (its place, what the
//! neighbours are called, when it was made) and a full-screen pill follow at
//! the next frame, and the English ones come back as they were.

use bsp_store::library::ClipEntry;
use egui::Key;
use egui::accesskit::Role;
use egui::epaint::Shape;
use egui_kittest::kittest::{NodeT, Queryable};
use ui_editor::{Labels, Neighbour, OpenClip};

use crate::fixture;
use crate::rig::{BOARD, Rig, Setup};

/// Every name the frame tells a screen reader, in the tree's order, then every text it paints.
fn names(rig: &Rig) -> Vec<String> {
    let nodes = rig.harness.root().children_recursive();
    let told = nodes.filter_map(|node| node.accesskit_node().label());
    let painted = rig.harness.output().shapes.iter().filter_map(|clipped| match &clipped.shape {
        Shape::Text(text) => Some(text.galley.text().to_owned()),
        _ => None,
    });
    told.chain(painted).collect()
}

/// Whether one of `names` holds each of `wanted`.
#[track_caller]
fn hold(names: &[String], wanted: &[&str]) {
    for words in wanted {
        assert!(names.iter().any(|name| name.contains(words)), "{words:?} is not in {names:#?}");
    }
}

#[test]
fn a_switch_rewrites_the_words_of_the_open_clip_and_back() {
    let mut rig = Rig::new("language", BOARD, Setup::labels(Labels::Off));
    let around = |name: &str, id| {
        let entry = fixture::clip_entry(rig.dir.path(), name, id);
        Some(Neighbour { entry, here: true, title: name.to_owned() })
    };
    let (previous, next) = (around("Round 3", 8), around("Round 5", 9));
    let (entry, title) = (rig.entry.clone(), "Round 4".to_owned());
    rig.open_clip(OpenClip { entry, title, previous, next, place: Some((2, 3)) });
    rig.harness.run_steps(2);
    let english = names(&rig);
    hold(&english, &["2 of 3", "Previous clip: Round 3 (Left)", "Next clip: Round 5 (Right)"]);

    let titled = |word: &'static str| {
        move |entry: &ClipEntry| {
            let round = entry.video_path.file_stem().unwrap().to_string_lossy();
            format!("{word} {}", round.strip_prefix("Round ").unwrap_or("4"))
        }
    };
    rig.editor().retitle(titled("Runde"));
    rig.speak("de");
    hold(&names(&rig), &["2 von 3", "Voriger Clip: Runde 3 (Links)", "Nächster Clip: Runde 5"]);

    rig.editor().retitle(titled("Round"));
    rig.speak("en");
    assert_eq!(names(&rig), english);
}

#[test]
fn a_full_screen_pill_follows_the_language() {
    let mut rig = Rig::open("language-pill", Labels::Off);
    rig.harness.get_by_role_and_label(Role::Button, "Full screen").click();
    rig.harness.run_steps(2);
    rig.press(Key::M);
    hold(&names(&rig), &["Muted"]);
    rig.speak("de");
    hold(&names(&rig), &["Stumm"]);
}
