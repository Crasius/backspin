//! What a match says on the wall: over its clips, on a card, above it all.

use backspin::prelude::*;

use crate::known::{InMatch, Match};
use crate::{MatchGame, Matches, timeline};

impl<G: MatchGame> Matches<G> {
    /// Which match a clip belongs to.
    pub(crate) fn key(&self, clip: &Clip) -> Option<String> {
        clip.fact::<InMatch>().map(|own| own.of.id)
    }

    pub(crate) fn heading(&self, clips: &[&Clip]) -> Heading {
        let of = clips.first().and_then(|clip| self.of_clip(clip));
        let Some((of, _)) = of else { return Heading::default() };
        let line = match of.about() {
            about if about.is_empty() => of.kda.to_string(),
            about => format!("{} · {about}", of.kda),
        };
        let mut heading = Heading::new(&of.who.name)
            .picture(self.face(&of.who))
            .line(line)
            .alone(self.wide(&of))
            .menu(self.entries(&of));
        if let Some(result) = of.result() {
            heading = heading.chip(result, of.outcome.tone());
        }
        // Letters for an item say nothing: it waits for its picture.
        for item in &of.items {
            if let Some(picture) = self.picture(item) {
                heading = heading.small_picture(picture, &item.name);
            }
        }
        heading
    }

    /// The heading on a wall of this game alone, where there is room for the numbers.
    fn wide(&self, of: &Match) -> View {
        let items = of.items.iter().filter_map(|item| {
            Some(picture(self.picture(item)?).size(24.0).hint(&item.name))
        });
        row((
            picture(self.face(&of.who)).size(40.0).round().hint(&of.who.name),
            column((
                row((heading(&of.who.name).one_line(), result_chip(of))).gap(Space::Small),
                small(join([of.about(), app::when(of.started)])).muted().one_line(),
            ))
            .gap(Space::None),
            spacer(),
            row(items.collect::<Vec<_>>()).gap(Space::Tiny),
            heading(of.kda.to_string()).number().hint("Kills, deaths and assists"),
        ))
        .gap(Space::Medium)
        .hint(of.in_one_line())
        .on_open(Self::open.with(of.id.clone()))
    }

    fn entries(&self, of: &Match) -> [Entry; 2] {
        [
            entry("Show the match", Self::open.with(of.id.clone())).icon(Icon::TROPHY),
            entry("Copy the result", Self::copy.with(of.id.clone())).icon(Icon::COPY),
        ]
    }

    /// The entry of a clip whose match is known.
    pub(crate) fn clip_entries(&self, clips: &[Clip]) -> Vec<Entry> {
        let [clip] = clips else { return Vec::new() };
        self.of_clip(clip).map(|(of, _)| self.entries(&of).into()).unwrap_or_default()
    }

    /// A card says what happens in its clip, and in which match.
    pub(crate) fn card(&self, clip: &Clip) -> Option<CardFace> {
        let (of, kills) = self.of_clip(clip)?;
        let face = CardFace::line(of.in_one_line()).with_picture(self.face(&of.who));
        Some(match timeline::title(clip, &kills) {
            Some(title) => face.with_title(title),
            None => face,
        })
    }

    /// Above the wall: the match that runs or the last one, and how the day went.
    pub(crate) fn head(&self) -> View {
        let all = self.all();
        let Some(newest) = all.first() else { return View::default() };
        let playing = self.playing().is_some();
        let today = app::local(app::now()).days();
        let of_today: Vec<&Match> =
            all.iter().take_while(|of| app::local(of.started).days() == today).collect();
        let won = of_today.iter().filter(|of| of.outcome.won()).count();
        let lost = of_today.iter().filter(|of| of.outcome.lost()).count();
        let day = (won + lost > 1).then(|| small(format!("Today {won} won, {lost} lost")).muted());
        row((
            small(if playing { "Playing now" } else { "Last match" }).muted(),
            picture(self.face(&newest.who)).size(24.0).round().hint(&newest.who.name),
            label(format!("{} {}", newest.who.name, newest.kda)).one_line(),
            (!playing).then(|| result_chip(newest)),
            small(match playing {
                true => newest.about(),
                false => app::when(newest.started),
            })
            .muted(),
            spacer(),
            day,
            button("All matches").quiet().on_click(Self::open_page),
        ))
        .gap(Space::Small)
    }
}

/// How a match ended, as a small word in its tone.
pub(crate) fn result_chip(of: &Match) -> Option<View> {
    of.result().map(|result| chip(result).tone(of.outcome.tone()))
}

/// Parts of a quiet line, those with words.
pub(crate) fn join(parts: impl IntoIterator<Item = String>) -> String {
    let parts = parts.into_iter().filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join(" · ")
}
