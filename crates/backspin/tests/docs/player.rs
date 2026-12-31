//! The examples of `player.md`.

use backspin::prelude::*;

#[data]
struct Note {
    time: Span,
    text: String,
}

struct Scene {
    name: String,
    start: Span,
    end: Span,
}

#[component]
struct Review {
    clip: ClipId,
    start: State<Span>,
    end: State<Span>,
}

impl Component for Review {
    fn view(&self) -> View {
        let player = player(self.clip);
        column((
            player.picture().grow().on_click(player.play_or_pause()),
            player.strip(),
            row((player.play_button(), text(player.time_text()).number())),
        ))
    }
}

impl Review {
    fn whole(&self) -> View {
        player(self.clip).into_view()
    }

    fn with_its_place(&self, clip: &Clip) -> View {
        let is_in_storage = !clip.is_here;
        column((player(clip.id), is_in_storage.then(|| small("Plays from your storage"))))
    }

    fn note_line(&self, note: &Note, player: &Player) -> View {
        let jump = (player.go_to(note.time), player.play());
        row((button(note.time.to_string()).quiet().on_click(jump), text(&note.text).grow()))
    }

    fn scene_line(&self, scene: &Scene, player: &Player) -> View {
        let line = row((text(&scene.name).grow(), text(time_text(scene.start)).number()));
        pressable(&scene.name, card(line))
            .when(player.is_between(scene.start, scene.end), |look| look.edge(2.0, Tone::Accent))
            .on_click((player.go_to(scene.start), player.play()))
    }

    fn timeline(&self, player: &Player, length: Span) -> View {
        range("Time", player, 0.0..=length.secs())
            .face(|time| {
                let so_far = column(()).width(share(time.over(0.0, 1.0))).height(6.0);
                stack(so_far.fill(Tone::Accent)).width(share(1.0)).fill(Color::Line)
            })
            .into_view()
    }

    fn part_player(&self) -> Player {
        player(self.clip).repeats(self.start.get()..self.end.get())
    }

    fn part_length(&self) -> View {
        let length = self.end.get() - self.start.get();
        text(("You keep ", time_text(length).decimals(2)))
    }

    fn part_buttons(&self) -> View {
        let player = self.part_player();
        row((
            button("Set start").on_click(player.with_time(Self::set_start)),
            button("Set end").on_click(player.with_time(Self::set_end)),
        ))
    }

    fn set_start(&self, time: Span) {
        self.start.set(time);
    }

    fn set_end(&self, time: Span) {
        self.end.set(time);
    }
}

/// A button that begins a note at the time the user sees.
#[component]
struct NewNote {
    clip: ClipId,
    new_note_at: State<Option<Span>>,
}

impl Component for NewNote {
    fn view(&self) -> View {
        self.new_note(&player(self.clip))
    }
}

impl NewNote {
    fn new_note(&self, player: &Player) -> View {
        button("New note").on_click((player.pause(), player.with_time(Self::begin_note)))
    }

    fn begin_note(&self, time: Span) {
        self.new_note_at.set(Some(time));
    }
}

#[derive(Default)]
struct Reviews;

impl Addon for Reviews {
    fn setup(app: &mut Setup<Self>) {
        app.page("review", "Review", Self::review);
        app.player_panel("Notes", Self::notes);
    }
}

impl Reviews {
    fn review(&self) -> Option<Review> {
        clips::find().all().first().map(|clip| Review::new(clip.id))
    }

    fn notes(&self, clip: &Clip) -> NewNote {
        NewNote::new(clip.id)
    }
}

mod asks {
    use backspin::test::{TestApp, clip};

    use super::*;

    #[test]
    fn the_time_of_a_player_goes_by_without_a_clip() {
        let mut app = TestApp::<Reviews>::new();
        let ace = app.clip(Clip { length: secs(20), ..clip("cs2") });
        let mut page = app.player_panel(ace);
        page.player_at(secs(12)).click("New note");
        page.plays(secs(3));
        assert_eq!(page.player_time(), secs(15));
    }
}
