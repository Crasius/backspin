//! The words of the full-screen player's feedback pill: what a key did, said once at the bottom
//! centre instead of bringing the chrome back. The stage makes a pill's words once, when the key
//! fires, never per frame (UR-02).
//!
//! - **Seek**: "+5 s" or "−5 s" (a true minus), with the time it landed on.
//! - **A frame step**: "Frame +1" or "Frame −1", with the time to the millisecond.
//! - **The speed**: "Speed 1.5×".
//! - **The listening volume**: its bar and "60 %"; the mute says "Muted" or "Sound on".
//! - **A moment**: its plate, "Moment 2 of 3" and where it plays from ("from 0:57"); moments at
//!   one time are one moment here, as they share one plate on the strip.
//! - **The favourite**: "Added to Favourites" or "Removed from Favourites".
//! - **Trim**: "Trim saved".

use bsp_model::time::TimeSpan;

use super::timecode;

/// What a key did, for its pill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Said {
    /// Shift+Left or Shift+Right: by this many seconds, to `at`.
    Seek { seconds: i64, at: TimeSpan },
    /// "," or ".": by this many frames, to `at`.
    Step { frames: i64, at: TimeSpan },
    /// "<" or ">": the speed now, in percent.
    Speed(u16),
    /// Up or Down: the listening volume now, 0 to 1.
    Volume(f32),
    /// M: muted now or not.
    Mute(bool),
    /// J or L: the moment at place `index` (from 0) of `count`, played from `from`.
    Moment { index: usize, count: usize, from: TimeSpan },
    /// F: a favourite now or not.
    Favourite(bool),
}

/// What stands before a pill's words.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lead {
    /// One of the player's drawings ([`Glyph`] names which; the stage picks the icon).
    Glyph(Glyph),
    /// The speaker and a bar filled to this share.
    Volume(f32),
    /// The plate of the moments at this place among the clip's groups (`moments`, Groups).
    Plate(usize),
}

/// The drawings a pill leads with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Back,
    Forward,
    FrameBack,
    FrameOn,
    Speed,
    Muted,
    Sound,
    Favourite,
    Unfavourite,
}

/// A pill's lead, its words and their second part.
#[derive(Clone, Debug, PartialEq)]
pub struct Pill {
    pub lead: Lead,
    pub words: String,
    pub aside: Option<String>,
}

/// The pill of `said` (module doc).
pub fn pill(said: Said) -> Pill {
    let glyph = |glyph, words: &str| Pill {
        lead: Lead::Glyph(glyph),
        words: words.to_owned(),
        aside: None,
    };
    match said {
        Said::Seek { seconds, at } => Pill {
            lead: Lead::Glyph(if seconds < 0 { Glyph::Back } else { Glyph::Forward }),
            words: format!("{} s", signed(seconds)),
            aside: Some(timecode::clock(at)),
        },
        Said::Step { frames, at } => Pill {
            lead: Lead::Glyph(if frames < 0 { Glyph::FrameBack } else { Glyph::FrameOn }),
            words: format!("Frame {}", signed(frames)),
            aside: Some(timecode::millis(at)),
        },
        Said::Speed(percent) => glyph(Glyph::Speed, &format!("Speed {}", speed(percent))),
        Said::Volume(volume) => {
            let shown = volume.clamp(0.0, 1.0);
            Pill { lead: Lead::Volume(shown), words: percent(shown), aside: None }
        }
        Said::Mute(true) => glyph(Glyph::Muted, "Muted"),
        Said::Mute(false) => glyph(Glyph::Sound, "Sound on"),
        Said::Moment { index, count, from } => Pill {
            lead: Lead::Plate(index),
            words: format!("Moment {} of {count}", index + 1),
            aside: Some(format!("from {}", timecode::clock(from))),
        },
        Said::Favourite(true) => glyph(Glyph::Favourite, "Added to Favourites"),
        Said::Favourite(false) => glyph(Glyph::Unfavourite, "Removed from Favourites"),
    }
}

/// `value` with its sign: "+5", "−5" (a true minus, U+2212).
fn signed(value: i64) -> String {
    if value < 0 { format!("\u{2212}{}", value.unsigned_abs()) } else { format!("+{value}") }
}

/// A speed in percent as the segmented control writes it: "0.25×", "1×", "1.5×".
pub fn speed(percent: u16) -> String {
    let whole = percent / 100;
    let part = percent % 100;
    if part == 0 {
        format!("{whole}\u{d7}")
    } else if part.is_multiple_of(10) {
        format!("{whole}.{}\u{d7}", part / 10)
    } else {
        format!("{whole}.{part:02}\u{d7}")
    }
}

/// A volume as "60 %", the space unbreakable.
fn percent(volume: f32) -> String {
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 100")]
    let whole = (volume * 100.0).round() as u8;
    format!("{whole}\u{a0}%")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(millis: i64) -> TimeSpan {
        TimeSpan::from_millis(millis)
    }

    #[test]
    fn a_seek_and_a_frame_step_say_how_far_and_where_they_landed() {
        let on = pill(Said::Seek { seconds: 5, at: s(62_400) });
        assert_eq!((on.words.as_str(), on.aside.as_deref()), ("+5 s", Some("1:02")));
        assert_eq!(on.lead, Lead::Glyph(Glyph::Forward));
        let back = pill(Said::Seek { seconds: -5, at: s(52_000) });
        assert_eq!(back.words, "\u{2212}5 s", "a true minus");
        assert_eq!(back.lead, Lead::Glyph(Glyph::Back));
        let frame = pill(Said::Step { frames: 1, at: s(57_008) });
        assert_eq!((frame.words.as_str(), frame.aside.as_deref()), ("Frame +1", Some("0:57.008")));
        assert_eq!(pill(Said::Step { frames: -1, at: s(57_000) }).words, "Frame \u{2212}1");
    }

    #[test]
    fn the_speed_and_the_volume_say_their_value() {
        assert_eq!(pill(Said::Speed(150)).words, "Speed 1.5\u{d7}");
        assert_eq!(pill(Said::Speed(100)).words, "Speed 1\u{d7}");
        assert_eq!(pill(Said::Speed(25)).words, "Speed 0.25\u{d7}");
        let volume = pill(Said::Volume(0.6));
        assert_eq!((volume.words.as_str(), volume.lead), ("60\u{a0}%", Lead::Volume(0.6)));
        assert_eq!(pill(Said::Mute(true)).words, "Muted");
        assert_eq!(pill(Said::Mute(false)).words, "Sound on");
    }

    #[test]
    fn a_moment_says_its_place_and_where_it_plays_from() {
        let moment = pill(Said::Moment { index: 1, count: 3, from: s(57_380) });
        assert_eq!(moment.words, "Moment 2 of 3");
        assert_eq!(moment.aside.as_deref(), Some("from 0:57"));
        assert_eq!(moment.lead, Lead::Plate(1), "the group's plate");
    }

    #[test]
    fn the_favourite_and_trim_say_what_changed() {
        assert_eq!(pill(Said::Favourite(true)).words, "Added to Favourites");
        assert_eq!(pill(Said::Favourite(false)).words, "Removed from Favourites");
    }
}
