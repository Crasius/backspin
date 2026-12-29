use super::{ALL, Example};
use crate::Setup;
use crate::view::{Alive, Children, View, card, column, heading, scope, small};

/// An add-on whose pages show every component of the kit: for `backspin preview`, for the pictures
/// and for the tests.
#[derive(Default)]
pub struct Gallery;

impl crate::Addon for Gallery {
    fn setup(app: &mut Setup<Self>) {
        app.page("kit", "Kit", |_: &Self| {
            column(ALL.iter().map(|own| shown(own.0)).collect::<Vec<_>>())
        });
        for (name, _) in ALL {
            app.page(name, name, move |_: &Self| shown(name));
        }
    }
}

/// The examples of one component below each other.
fn shown(name: &str) -> View {
    let own = ALL.iter().find(|own| own.0 == name);
    let examples = own.map(|(_, make)| scope(name, make)).unwrap_or_default();
    let one = |own: Example| card((small(own.name), own.view)).group(own.name);
    let examples: Vec<View> = examples.into_iter().map(one).collect();
    let head = heading(name);
    column((head, examples.into_views())).pad(16.0)
}
