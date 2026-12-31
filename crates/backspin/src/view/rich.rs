//! Words with more than one look in the same lines: `text(("Won ", piece("14").strong(), " of 20"))`.
//!
//! Whatever shows words takes them: [`text`](super::text), [`heading`](super::heading) and the
//! others.

use std::borrow::Cow;

use backspin_contract::clip::Span;
use backspin_contract::drawing::Color;
use backspin_contract::view::{Form, Icon, Kind, Letters, Run, Says, TextStyle, WordLine};

use super::View;
use super::live::near;
use crate::action::{Action, Handler, parts};

/// A few words with a look of their own.
#[derive(Clone)]
pub struct Piece {
    run: Run,
    handler: Option<Handler>,
}

/// A few words with a look of their own: `piece("Ace").strong().ink(Tone::Good)`.
pub fn piece(words: impl Into<String>) -> Piece {
    Piece::of(Run { text: words.into(), ..Run::default() })
}

/// A time as words: `text(time_text(clip.length))` is `0:24`, and with `.decimals(2)` `0:24.15`, or
/// `0:24,15` where the user's language writes it so. The time of a player that plays:
/// [`Player::time_text`](super::Player::time_text).
pub fn time_text(time: Span) -> Piece {
    let says = Says { number: near(time.secs()).into(), form: Form::Time(0) };
    Piece::of(Run { text: "{}".to_owned(), says: Some(says), ..Run::default() })
}

impl Piece {
    pub(super) const fn of(run: Run) -> Self {
        Self { run, handler: None }
    }

    #[must_use]
    pub fn ink(mut self, color: impl Into<Color>) -> Self {
        self.run.ink = Some(color.into());
        self
    }

    /// Bolder.
    #[must_use]
    pub fn strong(mut self) -> Self {
        self.run.letters.weight = Some(600);
        self
    }

    #[must_use]
    pub fn letters(mut self, letters: Letters) -> Self {
        self.run.letters.lay(letters);
        self
    }

    /// Marked, as a place that was found.
    #[must_use]
    pub fn fill(mut self, fill: impl Into<Color>) -> Self {
        self.run.fill = Some(fill.into());
        self
    }

    /// Underlined.
    #[must_use]
    pub fn underlined(mut self) -> Self {
        self.run.line = Some(WordLine::Under);
        self
    }

    /// Struck through.
    #[must_use]
    pub fn struck(mut self) -> Self {
        self.run.line = Some(WordLine::Through);
        self
    }

    /// An icon before the words, as high as they are.
    #[must_use]
    pub fn icon(mut self, icon: Icon) -> Self {
        self.run.icon = Some(icon);
        self
    }

    #[must_use]
    pub fn hint(mut self, words: impl Into<String>) -> Self {
        self.run.hint = words.into();
        self
    }

    /// A link in the words.
    #[must_use]
    pub fn on_click<T: 'static, M: 'static>(mut self, reaction: impl Action<T, (), M>) -> Self {
        (self.handler, self.run.does) = parts(reaction);
        self
    }

    /// With so many digits behind the point, for a number or a time that is read in the app
    /// ([`Read::says`](super::Read::says)).
    #[must_use]
    pub fn decimals(self, digits: u8) -> Self {
        let is_time = matches!(self.form(), Some(Form::Time(_)));
        self.said_as(if is_time { Form::Time(digits) } else { Form::Number(digits) })
    }

    /// Seconds as `1:05`, and as `1:02:05` once there are hours; with `.decimals(2)` as `1:05.40`, or as
    /// `1:05,40` where the user's language writes it so.
    #[must_use]
    pub fn in_minutes(self) -> Self {
        let digits = if let Some(Form::Number(digits)) = self.form() { *digits } else { 0 };
        self.said_as(Form::Time(digits))
    }

    fn form(&self) -> Option<&Form> {
        self.run.says.as_ref().map(|says| &says.form)
    }

    /// The one of these at the number's place, the first at 0: the names of a chart's points.
    #[must_use]
    pub fn one_of(self, words: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.said_as(Form::OneOf(words.into_iter().map(Into::into).collect()))
    }

    fn said_as(mut self, form: Form) -> Self {
        if let Some(says) = &mut self.run.says {
            says.form = form;
        }
        self
    }
}

/// Anything that is one piece of words.
pub trait IntoPiece {
    #[doc(hidden)]
    fn into_piece(self) -> Piece;
}

impl IntoPiece for Piece {
    fn into_piece(self) -> Piece {
        self
    }
}

macro_rules! plain {
    ($($own:ty)*) => {$(
        impl IntoPiece for $own {
            fn into_piece(self) -> Piece {
                piece(self)
            }
        }

        impl Words for $own {
            fn into_words(self) -> Vec<Piece> {
                vec![piece(self)]
            }
        }
    )*};
}

plain!(&str String &String Cow<'_, str> char);

/// Whole numbers read as the user writes them: `12,480`. One with a fraction says how many digits
/// it has: `words::decimal(own, 1)`.
macro_rules! numbers {
    ($($own:ty)*) => {$(
        impl IntoPiece for $own {
            fn into_piece(self) -> Piece {
                piece(crate::words::integer(i64::try_from(self).unwrap_or(i64::MAX)))
            }
        }

        impl Words for $own {
            fn into_words(self) -> Vec<Piece> {
                vec![self.into_piece()]
            }
        }
    )*};
}

numbers!(u8 u16 u32 u64 usize i16 i32 i64);

/// What a text is made of: words, a [`piece`], or a tuple or a list of both.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not made of words",
    label = "no words",
    note = "a text takes a `&str`, a `String`, a whole number, a `piece(..)`, and a tuple, an array or a `Vec` of them; a number with a fraction goes in as `words::decimal(own, 1)`"
)]
pub trait Words {
    #[doc(hidden)]
    fn into_words(self) -> Vec<Piece>;
}

impl Words for Piece {
    fn into_words(self) -> Vec<Piece> {
        vec![self]
    }
}

impl<P: IntoPiece> Words for Vec<P> {
    fn into_words(self) -> Vec<Piece> {
        self.into_iter().map(IntoPiece::into_piece).collect()
    }
}

impl<P: IntoPiece, const N: usize> Words for [P; N] {
    fn into_words(self) -> Vec<Piece> {
        self.into_iter().map(IntoPiece::into_piece).collect()
    }
}

macro_rules! tuples {
    ($($name:ident)+) => {
        impl<$($name: IntoPiece),+> Words for ($($name,)+) {
            fn into_words(self) -> Vec<Piece> {
                #[expect(non_snake_case, reason = "each is named after its type")]
                let ($($name,)+) = self;
                vec![$($name.into_piece()),+]
            }
        }
    };
}

tuples!(A);

tuples!(A B);

tuples!(A B C);

tuples!(A B C D);

tuples!(A B C D E);

tuples!(A B C D E F);

tuples!(A B C D E F G);

tuples!(A B C D E F G H);

/// The words as a view: plain ones travel as a plain text.
#[track_caller]
pub(super) fn styled(words: impl Words, style: TextStyle) -> View {
    let mut pieces = words.into_words();
    let is_plain = |own: &Piece| {
        own.handler.is_none() && Run { text: String::new(), ..own.run.clone() } == Run::default()
    };
    if let [own] = pieces.as_mut_slice()
        && is_plain(own)
    {
        return View::of(Kind::text(std::mem::take(&mut own.run.text), style));
    }
    let mut view = View::of(Kind::Nothing);
    let runs = pieces.into_iter().map(|Piece { mut run, handler }| {
        run.action = handler.map(|own| view.keep(own));
        run
    });
    let runs = runs.collect();
    *view.kind_mut() = Kind::Text { text: String::new(), style, runs };
    view
}
