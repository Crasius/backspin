//! What opens over the app: a dialog, and a stage like the clip viewer.

use backspin::prelude::*;

use crate::Gallery;
use crate::specimen::{Specimen, specimen};

pub(crate) const ALL: &[Specimen] = &[
    specimen!(stage, "A stage with two cards").of("surface").room(1100.0, 720.0),
    specimen!(smallest_stage, "The smallest stage").of("sheet::stage").room(1100.0, 720.0),
    specimen!(foot, "A dialog with a foot").of("sheet::open").room(620.0, 420.0),
];

/// A round of a match, and what the team says about it.
#[component]
struct Round {
    #[default(12)]
    number: State<u32>,
    note: State<String>,
}

impl Component for Round {
    fn view(&self) -> View {
        let scene = picture(asset("pictures/dusk.png")).width(share(1.0)).ratio(16.0 / 9.0);
        let notes = column((
            text("The smoke came too late"),
            text("Hold the ramp until the call"),
            field(&self.note).placeholder("New note"),
        ));
        row((
            surface((scene, small("Two players against three, 32 seconds left"))).grow(),
            surface(notes).width(348.0),
        ))
    }
}

impl Sheet for Round {
    fn head(&self) -> View {
        small(format!("Round {}", self.number.get()))
    }

    fn foot(&self) -> View {
        button("Save").primary().on_click(Self::save)
    }

    fn next(&self) -> View {
        button("The next round").on_click(Self::go_on)
    }

    fn unsaved(&self) -> Option<String> {
        (!self.note.get().is_empty()).then(|| "Your note is not saved.".to_owned())
    }
}

impl Round {
    fn go_on(&self) {
        self.number.update(|number| *number += 1);
    }

    fn save(&self) {
        self.note.set(String::new());
    }
}

impl Gallery {
    /// The last card has the title, the X and the foot. The app asks before a note that is not saved is
    /// lost.
    fn stage(&self) -> View {
        button("Look at a round").on_click(Self::open_round)
    }

    fn open_round(&self) {
        sheet::stage("Old Mill, 8 : 5", Round::new());
    }
}

/// The score of a match.
struct Score;

impl Component for Score {
    fn view(&self) -> View {
        title("8 : 5")
    }
}

impl Sheet for Score {}

impl Gallery {
    /// Without a `surface(..)` the view stands on one card.
    fn smallest_stage(&self) -> View {
        button("Show the score").on_click(Self::show_score)
    }

    fn show_score(&self) {
        sheet::stage("Old Mill", Score);
    }
}

/// Asks for the name of a new folder.
#[component]
struct NewFolder {
    name: State<String>,
    on_create: Output<String>,
}

impl Component for NewFolder {
    fn view(&self) -> View {
        field(&self.name).placeholder("Name of the folder").into_view()
    }
}

impl Sheet for NewFolder {
    fn foot(&self) -> View {
        row((
            button("Cancel").on_click(sheet::close),
            button("Create").primary().on_click(Self::create),
        ))
    }
}

impl NewFolder {
    fn create(&self) {
        self.on_create.send(self.name.get());
        sheet::close();
    }
}

impl Gallery {
    /// The buttons of the foot stay where they are while the view above them scrolls.
    fn foot(&self) -> View {
        button("New folder").on_click(Self::open_new_folder)
    }

    fn open_new_folder(&self) {
        sheet::open("New folder", NewFolder::new().on_create(Self::typed));
    }
}
