//! The user's own pictures over a clip. The app shows them (`backspin::layer::Film`); this add-on is why
//! they can be added, and switched off it hides them.

use backspin::layer::Film;
use backspin::prelude::*;

#[derive(Default)]
pub struct Beside;

impl Addon for Beside {
    fn setup(app: &mut Setup<Self>) {
        app.enabled_by_default();
        app.film("picture", t!("picture"), Film::Picture).icon(Icon::IMAGE);
    }
}

backspin::export!(Beside);

#[cfg(test)]
mod tests {
    use backspin::contract::place::Place;
    use backspin::test::TestApp;

    use super::*;

    /// Every clip with a picture names it, and every add-on list its place.
    #[test]
    fn a_picture_is_added_under_a_name_that_stays() {
        let app = TestApp::<Beside>::new();
        let [own] = &app.setup().contributions[..] else { panic!("one thing to add") };
        assert_eq!((own.id.as_str(), &own.place), ("picture", &Place::Overlay));
        assert_eq!(own.layer.as_ref().and_then(|layer| layer.film), Some(Film::Picture));
    }
}
