//! What a specimen is, and how a page shows it.

use backspin::prelude::*;

use crate::Gallery;

/// A kind of building blocks: one page of the add-on.
pub struct Chapter {
    pub id: &'static str,
    pub title: &'static str,
    pub icon: Icon,
    pub all: &'static [Specimen],
}

impl Chapter {
    pub(crate) fn view(&self, gallery: &Gallery) -> View {
        let titled = |specimen: &Specimen| {
            section(specimen.title, specimen.view(gallery)).key(specimen.name)
        };
        scroll(self.all.iter().map(titled).collect::<Vec<_>>())
    }
}

/// One building block with the code that makes it.
pub struct Specimen {
    /// The function that makes it, one of [`Gallery`].
    pub name: &'static str,
    pub title: &'static str,
    /// What of the SDK it shows, as it is written in code: `Hover`, `Fill::along`.
    pub shows: &'static str,
    /// The room its picture is taken in, in points.
    pub room: [f32; 2],
    make: fn(&Gallery) -> View,
}

impl Specimen {
    pub(crate) const fn new(
        name: &'static str,
        title: &'static str,
        make: fn(&Gallery) -> View,
    ) -> Self {
        Self { name, title, shows: name, room: [380.0, 460.0], make }
    }

    /// Another room than the usual one, for what fills whatever it gets.
    pub(crate) const fn room(mut self, width: f32, height: f32) -> Self {
        self.room = [width, height];
        self
    }

    /// It shows `what`, not what is called like itself.
    pub(crate) const fn of(mut self, what: &'static str) -> Self {
        self.shows = what;
        self
    }

    /// `kit-ring`: what its page and its pictures are called.
    pub fn id(&self, chapter: &Chapter) -> String {
        format!("{}-{}", chapter.id, self.name.replace('_', "-"))
    }

    /// It with what it remembers, apart from the others.
    pub(crate) fn view(&self, gallery: &Gallery) -> View {
        scope(self.name, || (self.make)(gallery))
    }
}

/// `specimen!(ring, "Ring")`: the specimen that `Gallery::ring` makes.
macro_rules! specimen {
    ($make:ident, $title:literal) => {
        $crate::specimen::Specimen::new(stringify!($make), $title, |gallery| {
            backspin::prelude::IntoView::into_view(gallery.$make())
        })
    };
}

pub(crate) use specimen;
