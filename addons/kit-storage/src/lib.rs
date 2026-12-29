//! What the add-ons that keep clips elsewhere share: the page that says how it goes, and the words
//! for sizes and times on it. The copying itself is the app's (`backspin::storage`).
//!
//! ```ignore
//! app.settings_page("Copies", Self::page);
//!
//! fn page(&self) -> View {
//!     kit_storage::status::<Self>("the folder", false)
//! }
//! ```

use backspin::prelude::*;
use backspin::storage::{self, Check, Doing, Hours, StorageState, Upload};

/// How it goes with the clips on their way to `place`, and what the user can do about it: hold
/// them, look at the place again, try again what failed, test the line of a place beyond it.
#[must_use]
pub fn status<T: 'static>(place: &str, has_line: bool) -> View {
    let own = storage::state();
    let (headline, tone) = headline(&own);
    column((
        card((
            row((heading(headline).tone(tone), spacer(), hold::<T>(own.is_paused))),
            (!own.because.is_empty()).then(|| text(&own.because).muted()),
            own.run.as_ref().map(going),
            row((
                own.stored.map(|clips| stat(clips, "copied")),
                own.waiting.map(|clips| stat(clips, "waiting")),
                own.speed.filter(|_| has_line).map(|most| stat(most, "Mbit/s upload")),
            )),
            own.failed.as_ref().map(|own| {
                row((
                    column((
                        text(format!("{} did not go", count(own.clips))).tone(Tone::Bad),
                        small(&own.because),
                    )),
                    spacer(),
                    button("Try again").on_click(go_on::<T>),
                ))
            }),
        )),
        has_line.then(|| missing::<T>(&own, place)).flatten(),
        card(row((
            column((text(format!("The way to {place}")), found(&own))),
            spacer(),
            has_line.then(|| button("Test the speed").quiet().on_click(measure::<T>)),
            button("Check again").busy(own.check == Check::Running).on_click(look::<T>),
        ))),
    ))
}

/// The clips that lie at `place` and are not in this library.
fn missing<T: 'static>(own: &StorageState, place: &str) -> Option<View> {
    let words = match own.bringing {
        Some(way) if way.total == 0 => format!("Looking which clips lie in {place}"),
        Some(way) => format!("Bringing back {} of {}", way.done, way.total),
        None => match own.missing {
            0 => format!("Clips that only lie in {place} can come back into your library"),
            clips => format!("{} in {place} not in your library", are(clips)),
        },
    };
    Some(card(row((
        column((text(words), small("Their videos stay there and play from there"))),
        spacer(),
        button("Bring them back").busy(own.bringing.is_some()).on_click(bring_back::<T>),
    ))))
}

fn are(clips: u32) -> String {
    match clips {
        1 => "1 clip is".to_owned(),
        clips => format!("{clips} clips are"),
    }
}

async fn bring_back<T>(_: &T) -> Result {
    let words = match storage::bring_back().await? {
        0 => "Your library has them all".to_owned(),
        clips => format!("{} in your library again", are(clips)),
    };
    app::tell(words);
    Ok(())
}

fn hold<T: 'static>(is_paused: bool) -> View {
    if is_paused {
        button("Go on").primary().on_click(resume::<T>)
    } else {
        button("Pause").quiet().on_click(pause::<T>)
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
        _ if own.is_paused => "Paused",
        Doing::NotReady => return ("Not ready".to_owned(), Tone::Bad),
        Doing::Looking => "Looking at your clips",
        Doing::UpToDate => "Up to date",
        Doing::Uploading if own.going.is_empty() => "Copying",
        Doing::Uploading => {
            let clips = u32::try_from(own.going.len()).unwrap_or(u32::MAX);
            return (format!("Copying {}", count(clips)), Tone::Accent);
        }
        Doing::Testing => "Testing how fast your line is",
        Doing::Waiting => "Waiting",
        Doing::Stopped => return ("Stopped".to_owned(), Tone::Bad),
    };
    (words.to_owned(), Tone::default())
}

/// How far the clips on their way are.
fn going(run: &Upload) -> View {
    let mut words = vec![format!("{} of {}", size(run.sent), size(run.total))];
    words.extend(run.rate.map(|rate| format!("{} Mbit/s", rate / 1_000_000)));
    words.extend(run.left.map(left));
    column((progress(run.part), small(words.join(" \u{b7} ")).number()))
}

fn found(own: &StorageState) -> View {
    match &own.check {
        Check::None => small("Not looked at yet"),
        Check::Running => small("Writes a small file there and reads it back"),
        // The headline's reason says it already.
        Check::Failed(why) if *why == own.because => small("It does not work"),
        Check::Failed(why) => small(why).tone(Tone::Bad),
        Check::Passed { can_delete, free } => {
            let mut words = vec!["It works".to_owned()];
            words.extend(free.map(|free| format!("{} free", size(free))));
            if !can_delete {
                words.push("files there cannot be deleted".to_owned());
            }
            small(words.join(" \u{b7} "))
        }
    }
}

fn count(clips: u32) -> String {
    match clips {
        1 => "1 clip".to_owned(),
        clips => format!("{clips} clips"),
    }
}

fn left(span: Span) -> String {
    match span.millis() / 60_000 {
        0 => "less than a minute left".to_owned(),
        minutes @ 1..60 => format!("{minutes} min left"),
        minutes => format!("{} h left", (minutes + 30) / 60),
    }
}

/// `1.2 GB`, as the app says it.
#[must_use]
pub fn size(bytes: u64) -> String {
    match bytes {
        1_000_000_000.. => {
            let tenths = bytes / 100_000_000;
            format!("{}.{}\u{a0}GB", tenths / 10, tenths % 10)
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
