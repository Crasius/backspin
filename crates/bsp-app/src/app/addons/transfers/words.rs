//! The words and lines of the two cards (`super`): plain functions of plain facts.

use std::borrow::Cow;

use bsp_i18n::t;
use ui_library::logic::upload;
use ui_widgets::feedback::job_card::{Act, Lines, Mark};

use super::batch::{Sum, Way};
use crate::app::addons::moving::view::{lasts, time_left, without_unit};
use crate::app::addons::ui::places::size;

/// How a batch stands, for its card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    Running(Running),
    Ended(Ended),
}

/// A batch on its way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    sum: Sum,
    /// "1.2 of 18.4 GB".
    amount: String,
    /// "6 %".
    percent: String,
}

impl Running {
    pub fn new(sum: Sum) -> Self {
        let (moved, all) = (size(sum.moved), size(sum.bytes));
        let amount = t!("moves.bytes", done = without_unit(&moved, &all), all);
        Self { amount, percent: upload::percent(sum.fraction()), sum }
    }
}

/// A batch that came to its end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    pub sum: Sum,
    /// In seconds.
    pub took: u64,
    /// Clips there is something to say of: the title, the sentence, whether the clip failed.
    pub notes: Vec<(String, String, bool)>,
    /// How many there are beside those.
    pub more: usize,
    pub can_retry: bool,
}

/// What a screen reader hears as the card's name.
pub fn name(way: Way) -> &'static str {
    match way {
        Way::Up => t!("transfers.uploads"),
        Way::Back => t!("transfers.downloads"),
    }
}

/// The card's lines for `standing`.
pub fn card(standing: &Standing) -> Lines<'_> {
    match standing {
        Standing::Running(own) => running(own),
        Standing::Ended(ended) => ended_lines(ended),
    }
}

const fn titled<'a>(title: String) -> Lines<'a> {
    Lines {
        mark: None,
        title: Cow::Owned(title),
        chevron: None,
        close: Act::Close,
        what: None,
        bar: None,
        meta: None,
        rows: Vec::new(),
        notes: Vec::new(),
        ways: Vec::new(),
    }
}

/// "Uploading: 3 of 40 clips", then "1.2 of 18.4 GB" and "6 %" over the bar, "31.0 MB/s" and
/// "about 9 min left" under it, whose line stands also before the speed is known.
fn running(own: &Running) -> Lines<'_> {
    let sum = &own.sum;
    let (done, of) = (sum.done, sum.clips);
    let title = match sum.way {
        Way::Up => t!("transfers.uploading", done, of),
        Way::Back => t!("transfers.bringing", done, of),
    };
    let under = match &sum.waits {
        Some(why) => (Cow::Borrowed(why.as_str()), Cow::Borrowed("")),
        None => (
            Cow::Owned(sum.rate.map_or_default(upload::rate)),
            Cow::Owned(sum.left().map_or_default(time_left)),
        ),
    };
    Lines {
        mark: sum.waits.as_ref().map(|_| Mark::Paused),
        close: Act::CancelAll,
        what: Some((&own.amount, &own.percent)),
        bar: Some((sum.fraction(), sum.waits.is_some())),
        meta: Some(under),
        ..titled(title)
    }
}

fn ended_lines(ended: &Ended) -> Lines<'_> {
    let Sum { way, clips: of, done, moved, .. } = ended.sum;
    let all = done == of;
    let title = match way {
        Way::Up => t!("transfers.uploaded", all, done, of),
        Way::Back => t!("transfers.brought", all, done, of),
    };
    let mark_of = |failed| if failed { Mark::Error } else { Mark::Warning };
    let notes = ended.notes.iter().map(|(title, why, failed)| {
        (Some(mark_of(*failed)), Cow::Owned(format!("{title}: {why}")))
    });
    let more = (ended.more > 0)
        .then(|| (Some(Mark::Warning), Cow::Owned(t!("transfers.more", count = ended.more))));
    let mark = match () {
        () if !ended.notes.is_empty() => Some(Mark::Warning),
        () if all => Some(Mark::Done),
        // The user stopped the rest.
        () => None,
    };
    let took = (done > 0)
        .then(|| Cow::Owned(t!("moves.took", size = size(moved), time = lasts(ended.took))));
    Lines {
        mark,
        meta: took.map(|took| (took, Cow::Borrowed(""))),
        notes: notes.chain(more).collect(),
        ways: if ended.can_retry { vec![Act::TryAgain] } else { Vec::new() },
        ..titled(title)
    }
}
