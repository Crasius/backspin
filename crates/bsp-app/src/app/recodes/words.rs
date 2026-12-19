//! What the re-encodes say: the one question before a batch, and the card's lines. Plain functions
//! of plain facts, so the tests read them without a window.
//!
//! **The question.** A re-encode replaces the original for good, here and in the cloud storage, so
//! it asks once per batch, as a delete does. Every re-encode loses a little of the picture; saying
//! so on each would be noise the user learns to click away. What the user cannot see from the
//! template's name is said once, in the same question: how many clips go below the picture or the
//! frame rate they were recorded at, with the first one's numbers. Clips that would not get smaller
//! are left as they are and said so, so a large selection can be taken as it is.

use std::borrow::Cow;

use bsp_model::settings::{Lowered, Template};
use bsp_model::units::ByteSize;
use ui_widgets::feedback::job_card::{Act, Lines, Mark};

/// At most this many failures are named on a batch's card (ours); the rest are counted.
const NAMED_FAILURES: usize = 3;

/// What the question is asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    pub count: usize,
    pub template: Template,
    /// What the template makes of the one clip ("AV1 · 1080p60 · 8 Mbps"); `None` on a batch.
    pub made: Option<String>,
    /// The clips' videos together.
    pub bytes: ByteSize,
    /// The clips with a copy in the cloud storage, which is replaced too.
    pub with_copies: usize,
    /// The clips that go below what they were recorded at, and the first one's numbers.
    pub lowered: usize,
    pub example: Lowered,
}

/// The question's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub title: String,
    pub lines: Vec<String>,
    pub yes: String,
}

/// The question for `asked` (module doc).
pub fn question(asked: &Asked) -> Question {
    let one = asked.count == 1;
    let (title, yes) = if one {
        ("Re-encode this clip?".to_owned(), "Re-encode".to_owned())
    } else {
        (format!("Re-encode {} clips?", asked.count), format!("Re-encode {} clips", asked.count))
    };
    let target = match (asked.template, &asked.made) {
        (Template::Recording, Some(made)) => format!("its game's recording settings ({made})"),
        (Template::Recording, None) => "each game's recording settings".to_owned(),
        (template, Some(made)) => format!("{} ({made})", template.name()),
        (template, None) => template.name().to_owned(),
    };
    let what = if one { "The clip" } else { "Each clip" };
    let cloud = match asked.with_copies {
        0 => "",
        1 if one => ", also its copy in the cloud storage",
        _ => ", also the copies in the cloud storage",
    };
    let mut lines = vec![format!(
        "{what} ({}{}) is encoded again at {target} and replaces the original{cloud}. This \
         can't be undone.",
        asked.bytes,
        if one { "" } else { " together" },
    )];
    if asked.lowered > 0 {
        lines.push(lowered_line(asked));
    }
    lines.push(if one {
        "If it would not get smaller, it stays as it is.".to_owned()
    } else {
        "Clips that would not get smaller stay as they are.".to_owned()
    });
    Question { title, lines, yes }
}

/// "3 of 30 clips go below what they were recorded at: 1440p to 1080p, 144 to 60 fps."
fn lowered_line(asked: &Asked) -> String {
    let mut sides = Vec::new();
    if let Some((was, now)) = asked.example.lines {
        sides.push(format!("{was}p to {now}p"));
    }
    if let Some((was, now)) = asked.example.fps {
        sides.push(format!("{was} to {now} fps"));
    }
    let numbers = sides.join(", ");
    if asked.count == 1 {
        format!("It goes below what it was recorded at: {numbers}.")
    } else if asked.lowered == 1 {
        format!("1 of {} clips goes below what it was recorded at: {numbers}.", asked.count)
    } else {
        format!(
            "{} of {} clips go below what they were recorded at, such as {numbers}.",
            asked.lowered, asked.count
        )
    }
}

/// The step a running clip is at, for the card.
#[derive(Clone, Debug, PartialEq)]
pub enum Doing {
    /// Its video comes from its copy; the share, once the add-on says.
    Getting(Option<f32>),
    Encoding(f32),
}

/// How a batch stands, for the card.
#[derive(Clone, Debug, PartialEq)]
pub enum Standing {
    Running {
        at: usize,
        of: usize,
        clip: String,
        template: &'static str,
        doing: Doing,
        /// The game in front, which the run waits for.
        waits_for: Option<String>,
    },
    /// Every clip ran; these uploads of re-encoded clips are not up yet.
    Uploading(usize),
    Ended(Ended),
}

/// A batch that ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ended {
    pub replaced: usize,
    pub of: usize,
    /// What the replaced clips gave back.
    pub saved: ByteSize,
    /// "1:02:13".
    pub took: String,
    /// The clips that stayed because they would not get smaller.
    pub kept: usize,
    /// Each failed clip's title and sentence.
    pub failures: Vec<(String, String)>,
    pub cancelled: usize,
}

/// The card's lines for `standing`.
pub fn card(standing: &Standing) -> Lines<'_> {
    let titled = |title: Cow<'static, str>| Lines {
        mark: None,
        title,
        chevron: None,
        close: Act::Close,
        what: None,
        bar: None,
        meta: None,
        rows: Vec::new(),
        notes: Vec::new(),
        ways: Vec::new(),
    };
    match standing {
        Standing::Running { at, of, clip, template, doing, waits_for } => {
            let fraction = match doing {
                Doing::Getting(part) => part.unwrap_or(0.0),
                Doing::Encoding(part) => *part,
            };
            if let Some(game) = waits_for {
                return Lines {
                    mark: Some(Mark::Paused),
                    close: Act::CancelAll,
                    what: Some((clip.as_str(), template)),
                    bar: Some((fraction, true)),
                    meta: Some((
                        Cow::Owned(format!("Goes on when {game} is not in front")),
                        Cow::Owned(percent(fraction)),
                    )),
                    ..titled(Cow::Borrowed("Waits while you play"))
                };
            }
            let title = if *of > 1 {
                Cow::Owned(format!("Re-encoding {at} of {of}"))
            } else {
                Cow::Borrowed("Re-encoding")
            };
            let step = match doing {
                Doing::Getting(_) => "Getting the clip from its copy",
                Doing::Encoding(_) => "Encoding",
            };
            Lines {
                close: Act::CancelAll,
                what: Some((clip.as_str(), template)),
                bar: Some((fraction, false)),
                meta: Some((Cow::Borrowed(step), Cow::Owned(percent(fraction)))),
                ..titled(title)
            }
        }
        Standing::Uploading(count) => Lines {
            meta: Some((
                Cow::Owned(if *count == 1 {
                    "1 clip goes up to its cloud storage".to_owned()
                } else {
                    format!("{count} clips go up to their cloud storage")
                }),
                Cow::Borrowed(""),
            )),
            ..titled(Cow::Borrowed("Uploading the re-encoded clips"))
        },
        Standing::Ended(ended) => ended_lines(ended, titled),
    }
}

fn ended_lines<'a>(ended: &'a Ended, titled: impl Fn(Cow<'static, str>) -> Lines<'a>) -> Lines<'a> {
    let title = match (ended.replaced, ended.of) {
        (1, 1) => Cow::Borrowed("Clip re-encoded"),
        (0, 1) => Cow::Borrowed("Clip not re-encoded"),
        (replaced, of) if replaced == of => Cow::Owned(format!("{of} clips re-encoded")),
        (replaced, of) => Cow::Owned(format!("{replaced} of {of} clips re-encoded")),
    };
    let mut notes: Vec<(Option<Mark>, Cow<'a, str>)> = Vec::new();
    if ended.kept > 0 {
        let said = if ended.kept == 1 && ended.of == 1 {
            "It stayed as it was: it would not get smaller.".to_owned()
        } else if ended.kept == 1 {
            "1 clip stayed as it was: it would not get smaller.".to_owned()
        } else {
            format!("{} clips stayed as they were: they would not get smaller.", ended.kept)
        };
        notes.push((None, Cow::Owned(said)));
    }
    if ended.cancelled > 0 {
        notes.push((None, Cow::Owned(format!("{} cancelled.", clips(ended.cancelled)))));
    }
    for (clip, sentence) in ended.failures.iter().take(NAMED_FAILURES) {
        notes.push((Some(Mark::Error), Cow::Owned(format!("{clip}: {sentence}"))));
    }
    let more = ended.failures.len().saturating_sub(NAMED_FAILURES);
    if more > 0 {
        notes.push((Some(Mark::Error), Cow::Owned(format!("{} more failed.", clips(more)))));
    }
    let mark = if ended.failures.is_empty() { Mark::Done } else { Mark::Warning };
    Lines {
        mark: Some(mark),
        meta: (ended.replaced > 0).then(|| {
            (
                Cow::Owned(format!("{} freed", ended.saved)),
                Cow::Owned(format!("took {}", ended.took)),
            )
        }),
        notes,
        ..titled(title)
    }
}

fn clips(count: usize) -> String {
    if count == 1 { "1 clip".to_owned() } else { format!("{count} clips") }
}

/// "63 %": the whole percent done, never 100 before the end.
fn percent(fraction: f32) -> String {
    let whole = (fraction.clamp(0.0, 1.0) * 100.0).floor();
    format!("{whole:.0}\u{a0}%")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(count: usize) -> Asked {
        Asked {
            count,
            template: Template::Small,
            made: None,
            bytes: ByteSize::from_bytes(42_000_000_000),
            with_copies: 0,
            lowered: 0,
            example: Lowered::default(),
        }
    }

    /// One question per batch, not one per clip; a loss of picture or frame rate below the
    /// recording is said once in it, and only when it happens.
    #[test]
    fn a_batch_asks_once_and_names_a_lowered_picture_only_when_one_is() {
        let plain = question(&asked(30));
        assert_eq!(plain.title, "Re-encode 30 clips?");
        assert_eq!(plain.yes, "Re-encode 30 clips");
        assert_eq!(
            plain.lines,
            [
                "Each clip (42.0\u{a0}GB together) is encoded again at Small and replaces the \
                 original. This can't be undone.",
                "Clips that would not get smaller stay as they are.",
            ]
        );
        let lowered = Asked {
            lowered: 4,
            with_copies: 12,
            example: Lowered { lines: Some((1440, 1080)), fps: Some((144, 60)) },
            ..asked(30)
        };
        let words = question(&lowered);
        assert!(words.lines[0].ends_with(
            "replaces the original, also the copies in the cloud storage. This can't be undone."
        ));
        assert_eq!(
            words.lines[1],
            "4 of 30 clips go below what they were recorded at, such as 1440p to 1080p, 144 to \
             60 fps."
        );
    }

    #[test]
    fn one_clip_names_what_it_becomes() {
        let one = Asked {
            template: Template::Recording,
            made: Some("AV1 · 1440p60 · 40\u{a0}Mbps".to_owned()),
            with_copies: 1,
            lowered: 1,
            example: Lowered { lines: None, fps: Some((240, 60)) },
            bytes: ByteSize::from_bytes(3_100_000_000),
            ..asked(1)
        };
        let words = question(&one);
        assert_eq!(words.title, "Re-encode this clip?");
        assert_eq!(
            words.lines,
            [
                "The clip (3.1\u{a0}GB) is encoded again at its game's recording settings (AV1 \
                 · 1440p60 · 40\u{a0}Mbps) and replaces the original, also its copy in the \
                 cloud storage. This can't be undone.",
                "It goes below what it was recorded at: 240 to 60 fps.",
                "If it would not get smaller, it stays as it is.",
            ]
        );
        let single = Asked {
            lowered: 1,
            example: Lowered { lines: Some((1440, 1080)), fps: None },
            ..asked(2)
        };
        assert_eq!(
            question(&single).lines[1],
            "1 of 2 clips goes below what it was recorded at: 1440p to 1080p."
        );
    }

    #[test]
    fn the_card_waits_while_a_game_is_in_front_and_sums_up_a_batch() {
        let running = |waits_for: Option<&str>| Standing::Running {
            at: 2,
            of: 5,
            clip: "Ace on Mirage".to_owned(),
            template: "Small",
            doing: Doing::Encoding(0.634),
            waits_for: waits_for.map(str::to_owned),
        };
        let shown = running(None);
        let lines = card(&shown);
        assert_eq!(lines.title, "Re-encoding 2 of 5");
        assert_eq!(lines.meta.as_ref().map(|(_, right)| right.as_ref()), Some("63\u{a0}%"));
        assert_eq!(lines.close, Act::CancelAll);
        assert_eq!(card(&running(Some("THE FINALS"))).mark, Some(Mark::Paused));

        let ended = Standing::Ended(Ended {
            replaced: 27,
            of: 30,
            saved: ByteSize::from_bytes(12_400_000_000),
            took: "1:02:13".to_owned(),
            kept: 2,
            failures: vec![("Clutch".to_owned(), "The drive is full.".to_owned())],
            cancelled: 0,
        });
        let lines = card(&ended);
        assert_eq!(lines.title, "27 of 30 clips re-encoded");
        assert_eq!(lines.mark, Some(Mark::Warning));
        let notes: Vec<&str> = lines.notes.iter().map(|(_, words)| words.as_ref()).collect();
        assert_eq!(
            notes,
            [
                "2 clips stayed as they were: they would not get smaller.",
                "Clutch: The drive is full."
            ]
        );
        let meta = lines.meta.as_ref().map(|(left, right)| (left.as_ref(), right.as_ref()));
        assert_eq!(meta, Some(("12.4\u{a0}GB freed", "took 1:02:13")));
    }
}
