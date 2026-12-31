//! Cuts a clip by hand and saves the kept part as a new clip: a stage with the clip's player.
//! Shows `player` in parts, `with_time`, a drawing with handles over its strip, and `media::compose`.
#![expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "a clip lasts some hundred thousand milliseconds"
)]

use backspin::prelude::*;

const SHORTEST_PART: Span = secs(1);
/// How near a handle has to be let go to jump to a moment.
const SNAP_DISTANCE: Span = millis(500);

const ZOOM_STEP: f32 = 0.5;
const MOST_ZOOM: f32 = 6.0;

const RULER_HEIGHT: f32 = 24.0;
const STRIP_HEIGHT: f32 = 48.0;
/// The strip leaves this much room above and below its pictures, where the playhead stands out.
const ROOM_FOR_PLAYHEAD: f32 = 7.0;
const HANDLE_WIDTH: f32 = 8.0;

/// The part of a clip that is kept, and what is heard in it.
#[component]
pub struct TrimPlan {
    clip: Clip,
    start: State<Span>,
    #[default(clip.length)]
    end: State<Span>,
    #[default(clip.tracks.clone())]
    heard_tracks: State<Vec<Track>>,
    #[default(true)]
    snaps: State<bool>,
    #[default(1.0)]
    zoom: State<f32>,
}

impl Component for TrimPlan {
    fn view(&self) -> View {
        let player = self.player();
        let film = player.picture().named("Play or pause").on_click(player.play_or_pause());
        let timeline = column((self.timeline(&player), self.controls(&player)));
        let has_sound = !self.clip.tracks.is_empty();
        let sound = has_sound.then(|| column((heading("Sound"), self.tracks())));
        let kept_part = column((heading("Keep"), self.kept_times(), sound));
        row((
            column((surface(film.grow()).grow(), surface(timeline))).grow(),
            surface(kept_part).width(300.0),
        ))
    }
}

impl Sheet for TrimPlan {
    fn keys(&self) -> Vec<Entry> {
        let player = self.player();
        vec![
            entry("Play or pause", player.play_or_pause()).key("Space"),
            entry("Set start", player.with_time(Self::set_start)).key("I"),
            entry("Set end", player.with_time(Self::set_end)).key("O"),
        ]
    }

    fn foot(&self) -> View {
        row((
            button("Cancel").on_click(sheet::close),
            button("Save as new clip").primary().on_click(Self::save),
        ))
    }

    fn unsaved(&self) -> Option<String> {
        let is_cut = self.start.get() > Span(0) || self.end.get() < self.clip.length;
        is_cut.then(|| "The part you keep is not saved.".to_owned())
    }
}

impl TrimPlan {
    /// Plays the kept part again and again, with the tracks that are kept.
    fn player(&self) -> Player {
        player(self.clip.id)
            .repeats(self.start.get()..self.end.get())
            .tracks(&self.heard_tracks.get())
    }

    /// The time, and below it the app's strip of pictures with the two handles.
    fn timeline(&self, player: &Player) -> View {
        let strip = stack((player.strip().width(share(1.0)).height(share(1.0)), self.handles()));
        let zoomed = column((self.ruler(), strip.height(STRIP_HEIGHT)))
            .width(share(self.zoom.get()))
            .named("Timeline")
            .on(Wheel.ctrl(), Self::zoom_by_wheel);
        scroll(zoomed).scrolls(Scrolls::across())
    }

    /// A drawing as wide as the clip is long, so that a place in it is a time.
    fn drawing_over_time(&self, height: f32) -> Drawing {
        Drawing::new(place_of(self.clip.length), height)
    }

    /// The shade over what is cut away, and a handle at each end of what is kept.
    fn handles(&self) -> View {
        let start = place_of(self.start.get());
        let end = place_of(self.end.get());
        let length = place_of(self.clip.length);
        // Each handle stands on the kept side of its time.
        drawing(self.drawing_over_time(STRIP_HEIGHT))
            .area("cut from the start", |area| {
                cut_away(area, 0.0, start).corners(Corners::Points([6.0, 0.0, 0.0, 6.0]))
            })
            .area("cut from the end", |area| {
                cut_away(area, end, length).corners(Corners::Points([0.0, 6.0, 6.0, 0.0]))
            })
            .area("start", |area| {
                let handle = trim_handle(area, start).shift(HANDLE_WIDTH / 2.0, 0.0);
                handle.named("Start of the kept part").on(Drag, Self::drag_start)
            })
            .area("end", |area| {
                let handle = trim_handle(area, end).shift(-HANDLE_WIDTH / 2.0, 0.0);
                handle.named("End of the kept part").on(Drag, Self::drag_end)
            })
            .spread_out()
            .width(share(1.0))
            .height(share(1.0))
    }

    /// The time every few seconds, and a mark at each of the clip's moments.
    fn ruler(&self) -> View {
        let mut marks = self.drawing_over_time(RULER_HEIGHT);
        let seconds = self.clip.length.millis() / 1000;
        let step = (seconds / 8).max(1);
        for time in (0..seconds).filter(|second| second % step == 0).map(secs) {
            marks = marks.text([place_of(time), 0.0], time.to_string(), 11.0, Color::Text);
        }
        for moment in &self.clip.moments {
            let left = place_of(moment.at);
            marks = marks.line(vec![[left, 16.0], [left, RULER_HEIGHT]], 2.0, Tone::Accent);
        }
        drawing(marks).spread_out().width(share(1.0)).height(RULER_HEIGHT)
    }

    fn controls(&self, player: &Player) -> View {
        let time = text((player.time_text().decimals(2), format!(" / {}", self.clip.length)));
        row((
            player.play_button(),
            time.number(),
            button("Set start").on_click(player.with_time(Self::set_start)),
            button("Set end").on_click(player.with_time(Self::set_end)),
            spacer(),
            check("Snap to moments", &self.snaps),
        ))
        .align(Align::Center)
    }

    fn kept_times(&self) -> View {
        let (start, end) = (self.start.get(), self.end.get());
        let lines = [("Start", start), ("End", end), ("Length", end - start)];
        column(lines.map(|(name, time)| setting(name, text(precise_time(time)).number())))
    }

    /// A switch for each track of the clip.
    fn tracks(&self) -> View {
        let heard_tracks = self.heard_tracks.get();
        column(self.clip.tracks.iter().map(|&track| {
            let is_heard = switch(heard_tracks.contains(&track));
            setting(track_name(track), is_heard.on_change(Self::keep_or_drop_track.with(track)))
        }))
    }

    fn set_start(&self, time: Span) {
        let latest_start = self.end.get() - SHORTEST_PART;
        self.start.set(time.min(latest_start).max(Span(0)));
    }

    fn set_end(&self, time: Span) {
        let earliest_end = self.start.get() + SHORTEST_PART;
        self.end.set(time.max(earliest_end).min(self.clip.length));
    }

    fn drag_start(&self, hand: HandAt) {
        self.set_start(self.time_under(&hand));
    }

    fn drag_end(&self, hand: HandAt) {
        self.set_end(self.time_under(&hand));
    }

    /// The time a handle is dragged to. Only a handle that is let go jumps to a moment.
    fn time_under(&self, hand: &HandAt) -> Span {
        let [place, _] = hand.at;
        let time = millis(place as i64);
        if hand.phase == Phase::End && self.snaps.get() {
            self.nearest_moment(time).unwrap_or(time)
        } else {
            time
        }
    }

    /// The moment a handle jumps to from here, if there is one that near.
    fn nearest_moment(&self, time: Span) -> Option<Span> {
        let distance = |moment: &Span| (moment.millis() - time.millis()).abs();
        let moments = self.clip.moments.iter().map(|moment| moment.at);
        moments.min_by_key(distance).filter(|moment| distance(moment) <= SNAP_DISTANCE.millis())
    }

    fn zoom_by_wheel(&self, hand: HandAt) {
        let [_, notches_down] = hand.by;
        let change = if notches_down < 0.0 { -ZOOM_STEP } else { ZOOM_STEP };
        self.zoom.update(|zoom| *zoom = (*zoom + change).clamp(1.0, MOST_ZOOM));
    }

    fn keep_or_drop_track(&self, track: Track, is_kept: bool) {
        self.heard_tracks.update(|heard_tracks| {
            heard_tracks.retain(|&heard| heard != track);
            if is_kept {
                heard_tracks.push(track);
            }
        });
    }

    async fn save(&self) -> Result {
        let job = jobs::start("Saving the trimmed clip");
        let trimmed_clip = media::compose(format!("{} (trimmed)", self.clip.title))
            .game(&self.clip.game)
            .part(self.clip.id, self.start.get(), self.end.get())
            .tracks(&self.heard_tracks.get())
            .progress(&job)
            .make()
            .await?;
        app::tell_and_open("The new clip is ready", Target::Clip { clip: trimmed_clip, at: None });
        sheet::close();
        Ok(())
    }
}

/// Where a time is in a drawing as wide as the clip is long.
fn place_of(time: Span) -> f32 {
    time.millis() as f32
}

/// The shade over the pictures of what is cut away.
fn cut_away(area: Area, from: f32, to: f32) -> Area {
    let height = STRIP_HEIGHT - 2.0 * ROOM_FOR_PLAYHEAD;
    area.rect([from, ROOM_FOR_PLAYHEAD], [to - from, height]).fill(Color::Rgba(0, 0, 0, 150))
}

/// A thick line from the top of the strip to its foot.
fn trim_handle(area: Area, place: f32) -> Area {
    let round_end = HANDLE_WIDTH / 2.0;
    area.path(path([place, round_end]).line([place, STRIP_HEIGHT - round_end]))
        .edge(HANDLE_WIDTH, Tone::Accent)
        .round_ends()
        .found_within(HANDLE_WIDTH)
        .cursor(Cursor::SizeAcross)
}

fn track_name(track: Track) -> &'static str {
    match track {
        Track::Game => "Game",
        Track::Others => "Other apps",
        Track::Microphone => "Microphone",
        Track::Newer => "Another track",
    }
}

/// `0:12.40`
fn precise_time(time: Span) -> String {
    format!("{time}.{:02}", time.millis() % 1000 / 10)
}

#[cfg(test)]
mod tests {
    use backspin::contract::op::Part;
    use backspin::contract::view::{On, Value};
    use backspin::test::{Shown, TestApp, clip};

    use super::*;
    use crate::Workbench;

    /// Thirty seconds with an ace at twenty.
    fn old_mill() -> Clip {
        let ace = Moment { kind: "ace".into(), at: secs(20), ..Moment::default() };
        let tracks = vec![Track::Game, Track::Microphone];
        Clip { title: "Old Mill".into(), moments: vec![ace], tracks, ..clip("cs2") }
    }

    fn drag(stage: &mut Shown<'_, Workbench>, handle: &str, time: Span) {
        let hand = HandAt { at: [place_of(time), 0.0], phase: Phase::End, ..HandAt::default() };
        stage.by_hand_at(handle, Drag, hand);
    }

    #[test]
    fn the_kept_part_becomes_a_new_clip() {
        let mut app = TestApp::<Workbench>::new();
        let old_mill = app.clip(old_mill());
        app.pick("Trim plan", [old_mill]);
        let mut stage = app.sheet();
        stage.player_at(millis(4_400)).click("Set start");
        stage.player_at(secs(25)).click("Set end");
        assert!(stage.sees("0:20.60"), "how long the kept part is");
        stage.does("Microphone", On::Change, Value::Bool(false));
        stage.click("Save as new clip");

        let videos = app.videos();
        assert_eq!(videos[0].parts, [Part { clip: old_mill, from: millis(4_400), to: secs(25) }]);
        assert_eq!(videos[0].tracks, Some(vec![Track::Game]));
        app.assert_no_failure();
    }

    #[test]
    fn a_handle_that_is_let_go_near_a_moment_jumps_there() {
        let mut app = TestApp::<Workbench>::new();
        let old_mill = app.clip(old_mill());
        app.pick("Trim plan", [old_mill]);
        let mut stage = app.sheet();
        drag(&mut stage, "Start of the kept part", millis(19_800));
        assert!(stage.sees("0:20.00"));
        drag(&mut stage, "Start of the kept part", secs(19));
        assert!(stage.sees("0:19.00"));
    }

    #[test]
    fn the_kept_part_repeats_and_the_player_waits_for_the_user() {
        let mut app = TestApp::<Workbench>::new();
        let old_mill = app.clip(old_mill());
        app.pick("Trim plan", [old_mill]);
        let mut stage = app.sheet();
        stage.passes(secs(10));
        assert_eq!(stage.player_time(), Span(0), "nobody pressed play");
        stage.player_at(secs(25)).click("Set end");
        stage.plays(secs(6));
        assert_eq!(stage.player_time(), secs(6), "from its end it goes on at its start");
    }
}
