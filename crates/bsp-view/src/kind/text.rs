//! Words of the add-on, and the count of the wall's clips, which the app says.

use std::borrow::Cow;
use std::sync::LazyLock;

use backspin_contract::link::Cause;
use backspin_contract::view::{Form, Kind, Look, Node, Run, Says, TextStyle, Tone, Value};

use super::{Here, Nature, Widget};
use crate::geometry::Rect;
use crate::id::Id;
use crate::look::{self, LEAST_WORDS};
use crate::plain::Parts;
use crate::stage::{Arrows, Color, Is, Measured, Paint, Piece, Reach, Role, Said, Stage, Words};
use crate::view::View;

/// Each stands in a line of words as wide as it is.
const NATURE: Nature = Nature { is_exact: true, ..Nature::BLOCK };

pub(crate) struct Text<'a> {
    pub words: &'a str,
    pub style: TextStyle,
    /// Pieces with a look of their own; then `words` is empty.
    pub runs: &'a [Run],
}

impl<'a> Text<'a> {
    const fn plain(words: &'a str, style: TextStyle) -> Self {
        Self { words, style, runs: &[] }
    }

    fn measure<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        node: &Node,
        width: f32,
    ) -> Measured {
        let pieces = self.pieces(view, node);
        let words = self.words(view, node, &pieces);
        view.stage.measure(on, &words, width)
    }

    fn words<'d, 'w, S: Stage<'d>>(
        &self,
        view: &View<'d, S>,
        node: &Node,
        pieces: &'w [Piece<'w>],
    ) -> Words<'w>
    where
        'a: 'w,
    {
        let given = (view.given.set, view.given.ink);
        Words { pieces, ..look::words(self.words, self.style, &node.look, given) }
    }

    /// The pieces as they read in this frame.
    fn pieces<'d, S: Stage<'d>>(&self, view: &View<'d, S>, node: &Node) -> Vec<Piece<'a>> {
        if self.runs.is_empty() {
            return Vec::new();
        }
        let rest = self.words(view, node, &[]).color;
        let piece = |run: &'a Run| {
            let color = match run.ink {
                Some(own) => Color::Own(view.rgba(own)),
                None if run.is_link() => Color::Tone(Tone::Accent),
                None => rest,
            };
            let (text, widest) = said(view, node, run);
            Piece {
                text,
                icon: run.icon.as_ref(),
                color,
                fill: run.fill.map(|own| view.rgba(own)),
                set: run.letters,
                line: run.line,
                widest,
            }
        };
        self.runs.iter().map(piece).collect()
    }
}

/// What a piece says now, and the widest it comes to while its number runs.
fn said<'a, 'd, S: Stage<'d>>(
    view: &View<'d, S>,
    node: &Node,
    run: &'a Run,
) -> (Cow<'a, str>, String) {
    let Some(Says { number, form }) = &run.says else {
        return (Cow::Borrowed(&run.text), String::new());
    };
    let say = |own: f32| {
        let number = match form {
            Form::Number(digits) => view.stage.number(own.into(), *digits),
            Form::Time(digits) => time(own.into(), *digits, view.stage.point()),
            Form::OneOf(all) => {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a place"
                )]
                let at = own.round().max(0.0) as usize;
                all.get(at.min(all.len().saturating_sub(1))).cloned().unwrap_or_default()
            }
        };
        run.text.replacen("{}", &number, 1)
    };
    let looks = |now: f32| {
        let (digits, is_whole) = match form {
            Form::Number(digits) => (*digits, false),
            Form::Time(digits) => (*digits, *digits == 0),
            Form::OneOf(_) => (0, false),
        };
        // A few more would be finer than an amount is.
        let parts = 10_f32.powi(i32::from(digits.min(4)));
        // What is rounded changes in the middle between two.
        let least = if is_whole { 0.0 } else { 0.5 };
        let step = (now * parts + least).floor() - least;
        [step / parts, (step + 1.0) / parts]
    };
    let at = view.alive.find(node);
    let ask = |at| view.alive.ask(at, view.given.width, |eyes| number.now_as(eyes, looks));
    let now = at.map_or(number.at, ask);
    // It keeps the room of the longest, so nothing beside it moves while it runs.
    let ends = number.follows.as_deref().into_iter().flat_map(|own| own.along.iter());
    let mut all: Vec<String> = match form {
        Form::OneOf(all) => all.iter().map(|own| run.text.replacen("{}", own, 1)).collect(),
        Form::Number(_) | Form::Time(_) => ends.map(|[_, own]| say(*own)).collect(),
    };
    all.push(say(now));
    let widest = all.iter().max_by_key(|own| own.chars().count()).cloned().unwrap_or_default();
    (Cow::Owned(say(now)), widest)
}

/// Seconds as `1:05`, with hours `1:02:05`, and with two digits after a `point` `1:05.40`.
pub fn time(seconds: f64, digits: u8, point: char) -> String {
    let parts = 10_u64.pow(u32::from(digits.min(3)));
    #[expect(clippy::cast_precision_loss, reason = "at most a thousand")]
    let exact = seconds.max(0.0) * parts as f64;
    // A second is over when it is; its parts are the nearest, as the picture's own time is no round one.
    let exact = if parts == 1 { exact } else { exact.round() };
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "whole parts")]
    let exact = exact as u64;
    let (all, rest) = (exact / parts, exact % parts);
    let (hours, minutes, seconds) = (all / 3600, all / 60 % 60, all % 60);
    let digits = usize::from(digits.min(3));
    let rest = if parts > 1 { format!("{point}{rest:0digits$}") } else { String::new() };
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}{rest}")
    } else {
        format!("{minutes}:{seconds:02}{rest}")
    }
}

impl Widget for Text<'_> {
    fn nature(&self, _: &Node) -> Nature {
        NATURE
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, _): (&'d Node, Id),
        _: bool,
    ) -> f32 {
        self.measure(view, on, node, f32::INFINITY).size.x
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
    ) -> f32 {
        view.wide(on, node, id).min(LEAST_WORDS)
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, _): (&'d Node, Id),
        width: f32,
    ) -> f32 {
        self.measure(view, on, node, width).size.y
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let is_heading =
            matches!(self.style, TextStyle::Title | TextStyle::Lead | TextStyle::Heading);
        let role = if is_heading { Role::Heading } else { Role::Words };
        let said = here.owner.map_or(Said::As(role), |owner| Said::By(owner.id));
        let pieces = self.pieces(view, here.node);
        let words = self.words(view, here.node, &pieces);
        let is_centred = view.is_centred;
        view.stage.paint(on, Paint::Words { words, rect: here.rect, is_centred, said });
        let Kind::Text { runs, .. } = &here.node.kind else { return };
        if runs.iter().any(|own| own.is_link() || !own.hint.is_empty()) {
            let places = view.stage.pieces(on, &words, here.rect, is_centred);
            links(view, on, (here.id, runs), &places);
        }
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        let (text, runs) = (self.words.to_owned(), self.runs.iter().map(still).collect());
        Some((Kind::Text { text, style: self.style, runs }, Vec::new()))
    }
}

/// Lets the hand and the keyboard at the pieces that are links or have a tooltip.
fn links<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &mut S::Floor,
    (id, runs): (Id, &'d [Run]),
    places: &[(usize, Rect)],
) {
    static LOOK: LazyLock<Look> = LazyLock::new(Look::default);
    let mut before = None;
    for (line, (at, rect)) in places.iter().enumerate() {
        let Some(run) = runs.get(*at) else { continue };
        if !run.is_link() && run.hint.is_empty() {
            continue;
        }
        let reach = Reach {
            look: &LOOK,
            on: &[],
            hint: &run.hint,
            id: id.with(("link", line)),
            rect: view.seen_at(*rect),
            is_clickable: run.is_link(),
            is_selected: false,
            is_under: true,
            // One that goes on in the next line is one link for the keyboard.
            is_stop: run.is_link() && before != Some(*at),
            takes_wheel: false,
            arrows: Arrows::default(),
            is: Is::Link,
            name: Cow::Borrowed(&run.text),
        };
        before = Some(*at);
        if run.is_link() {
            view.linked(on, *rect);
        }
        let touch = view.stage.touch(on, &reach);
        if touch.is_clicked {
            let said = view.does(&run.does);
            if let Some(action) = run.action {
                view.stage.send(action, said.unwrap_or(Value::None), Cause::User);
            }
        }
    }
}

pub(crate) struct ShownCount;

impl ShownCount {
    const STYLE: TextStyle = TextStyle::Body;
}

impl Widget for ShownCount {
    fn nature(&self, _: &Node) -> Nature {
        NATURE
    }

    fn wide<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
        is_exact: bool,
    ) -> f32 {
        let text = view.stage.shown_count();
        Text::plain(&text, Self::STYLE).wide(view, on, at, is_exact)
    }

    fn least<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        (node, id): (&'d Node, Id),
    ) -> f32 {
        view.wide(on, node, id).min(LEAST_WORDS)
    }

    fn high<'d, S: Stage<'d>>(
        &self,
        view: &mut View<'d, S>,
        on: &S::Floor,
        at: (&'d Node, Id),
        width: f32,
    ) -> f32 {
        let text = view.stage.shown_count();
        Text::plain(&text, Self::STYLE).high(view, on, at, width)
    }

    fn draw<'d, S: Stage<'d>>(&self, view: &mut View<'d, S>, on: &mut S::Floor, here: Here<'d>) {
        let text = view.stage.shown_count();
        Text::plain(&text, Self::STYLE).draw(view, on, here);
    }

    fn plain(&self, _: &mut Look, _: Parts<'_>) -> Option<(Kind, Vec<Node>)> {
        // No wall stands beside a picture.
        None
    }
}

/// A piece in a picture, which nobody clicks.
fn still(run: &Run) -> Run {
    Run { action: None, does: Vec::new(), ..run.clone() }
}

/// The size of a text's letters and how far below its top its line is written, when it is one line:
/// what the texts of a row are put on one line by. `None` for what is no text.
pub(crate) fn line<'d, S: Stage<'d>>(
    view: &mut View<'d, S>,
    on: &S::Floor,
    node: &Node,
    width: f32,
) -> Option<(TextStyle, f32)> {
    let style = style(node)?;
    let own = if let Kind::Text { text, runs, .. } = &node.kind {
        Text { words: text, style, runs }.measure(view, on, node, width)
    } else {
        let text = view.stage.shown_count();
        Text::plain(&text, style).measure(view, on, node, width)
    };
    (own.lines == 1).then_some((style, own.baseline))
}

/// The style of a node that is a text.
pub(crate) const fn style(node: &Node) -> Option<TextStyle> {
    match &node.kind {
        Kind::Text { style, .. } => Some(*style),
        Kind::ShownCount => Some(ShownCount::STYLE),
        _ => None,
    }
}

/// From the smallest letters to the largest.
pub(crate) const fn rank(style: TextStyle) -> u8 {
    match style {
        TextStyle::Small => 0,
        TextStyle::Body => 1,
        TextStyle::Label => 2,
        TextStyle::Heading => 3,
        TextStyle::Lead => 4,
        TextStyle::Title => 5,
        TextStyle::Display => 6,
    }
}

#[cfg(test)]
mod tests {
    use super::time;

    #[test]
    fn a_time_has_hours_only_when_there_are_some() {
        let whole = [0.0, 65.9, 3725.0, -4.0].map(|seconds| time(seconds, 0, '.'));
        assert_eq!(whole, ["0:00", "1:05", "1:02:05", "0:00"]);
    }

    #[test]
    fn the_parts_of_a_second_are_the_nearest_ones() {
        // What a look follows has the precision of an `f32`: 24.15 is a little less there.
        let near = [24.15_f32, 59.999, 3600.5].map(|seconds| time(seconds.into(), 2, '.'));
        assert_eq!(near, ["0:24.15", "1:00.00", "1:00:00.50"]);
        assert_eq!(time(12.0, 2, ','), "0:12,00");
    }
}
