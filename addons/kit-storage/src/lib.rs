//! What the add-ons that keep clips elsewhere share: the page that says how it goes, and the words
//! for sizes and times on it. The copying itself is the app's (`backspin::storage`).
//!
//! ```ignore
//! app.settings_page("Copies", Self::page);
//!
//! fn page(&self) -> View {
//!     kit_storage::status::<Self>(t!("way"), false)
//! }
//! ```

use backspin::prelude::*;
use backspin::storage::{self, Check, Doing, Hours, StorageState, Upload};

/// How it goes with the clips on their way to a place, and what the user can do about it: hold
/// them, look at the place again, try again what failed, test the line of a place beyond it. `way`
/// is what the way there is called: "The way to the folder".
#[must_use]
pub fn status<T: 'static>(way: &str, has_line: bool) -> View {
    let own = storage::state();
    let (headline, tone) = headline(&own);
    column((
        card((
            row((heading(headline).tone(tone), spacer(), hold::<T>(own.is_paused))),
            (!own.because.is_empty()).then(|| text(&own.because).muted()),
            own.run.as_ref().map(going),
            row((
                own.stored.map(|clips| stat(clips, t!("stat.copied"))),
                own.waiting.map(|clips| stat(clips, t!("stat.waiting"))),
                own.speed.filter(|_| has_line).map(|most| stat(most, t!("stat.speed"))),
            )),
            own.failed.as_ref().map(|own| {
                row((
                    column((
                        text(t!("failed", count = own.clips)).tone(Tone::Bad),
                        small(&own.because),
                    )),
                    spacer(),
                    button(t!("act.try_again")).on_click(go_on::<T>),
                ))
            }),
        )),
        has_line.then(|| missing::<T>(&own)).flatten(),
        card(row((
            column((text(way), found(&own))),
            spacer(),
            has_line.then(|| button(t!("act.test_speed")).quiet().on_click(measure::<T>)),
            button(t!("act.check_again")).busy(own.check == Check::Running).on_click(look::<T>),
        ))),
    ))
}

/// The clips that lie there and are not in this library.
fn missing<T: 'static>(own: &StorageState) -> Option<View> {
    let words = match own.bringing {
        Some(way) if way.total == 0 => t!("lost.looking").to_owned(),
        Some(way) => t!("lost.bringing", done = way.done, total = way.total),
        None => match own.missing {
            0 => t!("lost.can").to_owned(),
            clips => t!("lost.there", count = clips),
        },
    };
    Some(card(row((
        column((text(words), small(t!("lost.stay")))),
        spacer(),
        button(t!("lost.bring")).busy(own.bringing.is_some()).on_click(bring_back::<T>),
    ))))
}

async fn bring_back<T>(_: &T) -> Result {
    let words = match storage::bring_back().await? {
        0 => t!("lost.none").to_owned(),
        clips => t!("lost.back", count = clips),
    };
    app::tell(words);
    Ok(())
}

fn hold<T: 'static>(is_paused: bool) -> View {
    if is_paused {
        button(t!("act.go_on")).primary().on_click(resume::<T>)
    } else {
        button(t!("act.pause")).quiet().on_click(pause::<T>)
    }
}

fn pause<T>(_: &T) {
    storage::pause(true);
}

fn resume<T>(_: &T) {
    storage::pause(false);
}

fn go_on<T>(_: &T) {
    storage::try_again();
}

fn measure<T>(_: &T) {
    storage::measure();
}

/// What it finds stands on the page, so nothing more is said about it.
async fn look<T>(_: &T) {
    let _on_the_page = storage::check().await;
}

fn headline(own: &StorageState) -> (String, Tone) {
    let words = match own.doing {
        _ if own.is_paused => t!("state.paused"),
        Doing::NotReady => return (t!("state.not_ready").to_owned(), Tone::Bad),
        Doing::Looking => t!("state.looking"),
        Doing::UpToDate => t!("state.up_to_date"),
        Doing::Uploading if own.going.is_empty() => t!("state.copying"),
        Doing::Uploading => {
            return (t!("state.copying_clips", count = own.going.len()), Tone::Accent);
        }
        Doing::Testing => t!("state.testing"),
        Doing::Waiting | Doing::Newer => t!("state.waiting"),
        Doing::Stopped => return (t!("state.stopped").to_owned(), Tone::Bad),
    };
    (words.to_owned(), Tone::default())
}

/// How far the clips on their way are.
fn going(run: &Upload) -> View {
    let mut words = vec![t!("going.of", sent = size(run.sent), total = size(run.total))];
    words.extend(run.rate.map(|rate| t!("going.rate", rate = rate / 1_000_000)));
    words.extend(run.left.map(left));
    column((progress(run.part), small(words.join(" \u{b7} ")).number()))
}

fn found(own: &StorageState) -> View {
    match &own.check {
        Check::None | Check::Newer => small(t!("found.nothing")),
        Check::Running => small(t!("found.running")),
        // The headline's reason says it already.
        Check::Failed(why) if *why == own.because => small(t!("found.fails")),
        Check::Failed(why) => small(why).tone(Tone::Bad),
        Check::Passed { can_delete, free } => {
            let mut words = vec![t!("found.works").to_owned()];
            words.extend(free.map(|free| t!("found.free", size = size(free))));
            if !can_delete {
                words.push(t!("found.no_delete").to_owned());
            }
            small(words.join(" \u{b7} "))
        }
    }
}

fn left(span: Span) -> String {
    match span.millis() / 60_000 {
        0 => t!("left.soon").to_owned(),
        minutes @ 1..60 => t!("left.minutes", count = minutes),
        minutes => t!("left.hours", count = (minutes + 30) / 60),
    }
}

/// `1.2 GB`, as the app says it.
#[must_use]
pub fn size(bytes: u64) -> String {
    match bytes {
        1_000_000_000.. => {
            #[expect(clippy::cast_precision_loss, reason = "tenths, far below 2^52")]
            let gigabytes = (bytes / 100_000_000) as f64 / 10.0;
            format!("{}\u{a0}GB", backspin::words::decimal(gigabytes, 1))
        }
        1_000_000.. => format!("{}\u{a0}MB", bytes / 1_000_000),
        _ => format!("{}\u{a0}KB", bytes.div_ceil(1000)),
    }
}

/// The hours of a day clips may go in, as `backspin::storage::Line::hours` takes them; the same
/// hour twice is the whole day.
#[must_use]
pub fn between(from: u32, to: u32) -> Option<Hours> {
    let minute = |hour: u32| u16::try_from(hour.min(23) * 60).unwrap_or_default();
    (from != to).then(|| Hours { from: minute(from), to: minute(to) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_as_the_app_says_them() {
        let said = [1_250_000_000, 999_999_999, 40_000_000, 1].map(size);
        assert_eq!(said, ["1.2\u{a0}GB", "999\u{a0}MB", "40\u{a0}MB", "1\u{a0}KB"]);
    }
}
