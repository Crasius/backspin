//! What a match says on the wall: over its clips, on a card, above it all.

use backspin::prelude::*;

use crate::known::{InMatch, Match};
use crate::{MatchGame, Matches};

impl<G: MatchGame> Matches<G> {
    /// A word of a match in the user's language; one the game does not name stays as it is.
    pub(crate) fn said<'a>(&self, kept: &'a str) -> &'a str {
        let found = G::WORDS.iter().find(|word| word.in_english() == kept);
        found.map_or(kept, |word| word.get())
    }

    /// `Ranked Solo · 31 min`.
    pub(crate) fn about(&self, of: &Match) -> String {
        let minutes = of.length.millis() / 60_000;
        let length = if minutes > 0 { t!("length", minutes) } else { String::new() };
        join([self.said(&of.mode).to_owned(), length])
    }

    /// Which match a clip belongs to.
    pub(crate) fn key(&self, clip: &Clip) -> Option<String> {
        clip.fact::<InMatch>().map(|own| own.of.id)
    }

    pub(crate) fn heading(&self, clips: &[&Clip]) -> Heading {
        let of = clips.first().and_then(|clip| self.of_clip(clip));
        let Some(InMatch { of, .. }) = of else { return Heading::default() };
        let line = match self.about(&of) {
            about if about.is_empty() => of.kda.to_string(),
            about => format!("{} · {about}", of.kda),
        };
        let mut heading = Heading::new(&of.who.name)
            .picture(self.face(&of.who))
            .line(line)
            .single_game_view(self.wide(&of))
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
        let items = of
            .items
            .iter()
            .filter_map(|item| Some(picture(self.picture(item)?).size(24.0).hint(&item.name)));
        row((
            picture(self.face(&of.who)).size(40.0).round().hint(&of.who.name),
            column((
                row((heading(&of.who.name).one_line(), result_chip(of))).gap(Space::Small),
                small(join([self.about(of), of.started.when()])).muted().one_line(),
            ))
            .gap(Space::None),
            spacer(),
            row(items.collect::<Vec<_>>()).gap(Space::Tiny),
            heading(of.kda.to_string()).number().hint(t!("wall.kda")),
        ))
        .gap(Space::Medium)
        .hint(of.in_one_line())
        .on_open(Self::open.with(of.id.clone()))
    }

    fn entries(&self, of: &Match) -> [Entry; 2] {
        [
            entry(t!("wall.show"), Self::open.with(of.id.clone())).icon(Icon::TROPHY),
            entry(t!("wall.copy"), Self::copy.with(of.id.clone())).icon(Icon::COPY),
        ]
    }

    /// The entry of a clip whose match is known.
    pub(crate) fn clip_entries(&self, clips: &[Clip]) -> Vec<Entry> {
        let [clip] = clips else { return Vec::new() };
        self.of_clip(clip).map(|own| self.entries(&own.of).into()).unwrap_or_default()
    }

    /// A card says what happens in its clip, in which match, and how that stood then. Its last
    /// numbers stand in the heading.
    pub(crate) fn card(&self, clip: &Clip) -> Option<CardFace> {
        let InMatch { of, cut, kills } = self.of_clip(clip)?;
        let line = match cut {
            Some(cut) if (cut.kda, cut.rounds) == (of.kda, of.rounds) => of.in_one_line(),
            Some(cut) => {
                let then = format!("{} {}", of.who.name, cut.in_words());
                join([then, of.result().unwrap_or_default()])
            }
            None => join([of.who.name.clone(), of.result().unwrap_or_default()]),
        };
        let face = CardFace::line(line).with_picture(self.face(&of.who));
        Some(match self.title(clip, &kills) {
            Some(title) => face.with_title(title),
            None => face,
        })
    }

    /// Above the wall: the match that runs or the last one, and how the day went.
    pub(crate) fn head(&self) -> View {
        let all = self.all();
        let Some(newest) = all.first() else { return View::default() };
        let playing = self.playing().is_some();
        let today = app::now().day();
        let of_today: Vec<&Match> = all.iter().take_while(|of| of.started.day() == today).collect();
        let won = of_today.iter().filter(|of| of.outcome.won()).count();
        let lost = of_today.iter().filter(|of| of.outcome.lost()).count();
        let day = (won + lost > 1).then(|| small(t!("head.today", won, lost)).muted());
        row((
            small(if playing { t!("outcome.running") } else { t!("head.last") }).muted(),
            picture(self.face(&newest.who)).size(24.0).round().hint(&newest.who.name),
            label(format!("{} {}", newest.who.name, newest.kda)).one_line(),
            (!playing).then(|| result_chip(newest)),
            small(match playing {
                true => self.about(newest),
                false => newest.started.when(),
            })
            .muted(),
            spacer(),
            day,
            button(t!("head.all")).quiet().on_click(Self::open_page),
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
