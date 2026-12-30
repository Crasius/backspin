//! A board: the user moves a part, the add-on keeps the place and shows it there.

use backspin::prelude::*;
use backspin::test::TestApp;

#[derive(Default)]
struct Shelf {
    at: State<[f32; 2]>,
    picked: State<String>,
}

impl Addon for Shelf {
    fn setup(app: &mut Setup<Self>) {
        app.page("shelf", "Shelf", Self::page);
    }
}

impl Shelf {
    fn page(&self) -> View {
        let part = |key: &str, at| board_part((key, key), at, [20.0, 10.0], Drawing::default());
        let parts = [part("cup", self.at.get()), part("book", [60.0, 0.0])];
        let board = board([100.0, 50.0], parts).step(5.0).picked(self.picked.get());
        column((board.on_pick(Self::pick).on_change(Self::place),))
    }

    fn pick(&self, Picked { key, .. }: Picked) {
        self.picked.set(key);
    }

    fn place(&self, Placed { key, at, .. }: Placed) {
        if key == "cup" {
            self.at.set(at);
        }
    }
}

#[test]
fn a_part_stands_where_the_user_left_it_and_only_when_the_add_on_keeps_it() {
    let mut app = TestApp::<Shelf>::new();
    let mut page = app.page("shelf");
    page.places("cup", [15.0, 5.0], [20.0, 10.0]);
    page.places("book", [0.0, 40.0], [20.0, 10.0]);
    let at: Vec<[f32; 2]> = page.parts().iter().map(|part| part.at).collect();
    assert_eq!(at, [[15.0, 5.0], [60.0, 0.0]]);
}
