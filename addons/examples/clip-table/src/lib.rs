//! The library as a table: a line for every clip in place of the wall of pictures.
//!
//! Each line is its clip to Backspin ([`View::clip`]), so opening one, its menu, its keys, picking
//! several and dragging them work as on the wall, and nothing here has to do with any of it.

use backspin::prelude::*;

/// How high a line is.
const LINE_HEIGHT: f32 = 40.0;

#[derive(Default)]
pub struct ClipTable;

impl Addon for ClipTable {
    fn setup(app: &mut Setup<Self>) {
        app.replace(area::LIBRARY_CLIPS, t!("table"), Self::table);
    }
}

impl ClipTable {
    fn table(&self, wall: &OnWall) -> View {
        let line_at = |index| wall.clip(index).map(|clip| self.clip_line(&clip));
        let head = self.head().sticks().fill(Color::GROUND).corners(0.0);
        column((head, list(wall.count, LINE_HEIGHT, line_at))).gap(Space::None)
    }

    fn head(&self) -> View {
        let [clip, game, time, length] = [t!("clip"), t!("game"), t!("time"), t!("length")];
        self.columns([clip, game, time, length].map(|words| small(words).muted()))
    }

    fn clip_line(&self, clip: &Clip) -> View {
        let thumbnail = picture(Picture::Clip(clip.id)).width(54.0).height(LINE_HEIGHT - 8.0);
        let title = row((thumbnail, text(&clip.title).one_line().grow()));
        let game = small(&clip.game_name).one_line();
        let time = small(clip.created.when());
        let length = small(clip.length.to_string()).number();
        self.columns([title, game, time, length]).clip(clip.id)
    }

    /// Where there is little room the game and the time go.
    fn columns(&self, [clip, game, time, length]: [View; 4]) -> View {
        let leaves_when_narrow = |column: View| column.when(narrow(600.0), Roomed::gone);
        row((
            clip.grow(),
            leaves_when_narrow(game.width(200.0)),
            leaves_when_narrow(time.width(150.0)),
            length.width(64.0),
        ))
        .gap(Space::Large)
        .pad(Pads::of(8.0, 0.0))
        .height(LINE_HEIGHT)
    }
}

backspin::export!(ClipTable);

#[cfg(test)]
mod tests {
    use backspin::test::{TestApp, clip};

    use super::*;

    #[test]
    fn every_line_is_its_clip() {
        let mut app = TestApp::<ClipTable>::new();
        let ace = app.clip(Clip { title: "Ace".into(), ..clip("cs2") });
        let clutch = app.clip(Clip { title: "Clutch".into(), ..clip("cs2") });
        let mut table = app.replaced(area::LIBRARY_CLIPS, "cs2");
        assert_eq!(table.clip_of("Ace"), Some(ace));
        assert_eq!(table.clip_of("Clutch"), Some(clutch));
        assert_eq!(table.clip_of("Length"), None, "the head is no clip");
        table.sized(900.0, 300.0).shot("the wall as a table");
        app.assert_no_failure();
    }

    #[test]
    fn a_large_library_is_made_as_far_as_it_is_seen() {
        let mut app = TestApp::<ClipTable>::new();
        for at in 0..500 {
            app.clip(Clip { title: format!("Round {at}"), ..clip("cs2") });
        }
        let table = app.replaced(area::LIBRARY_CLIPS, "cs2");
        assert!(table.sees("Round 499") && !table.sees("Round 0"), "the newest first");
        app.assert_no_failure();
    }
}
