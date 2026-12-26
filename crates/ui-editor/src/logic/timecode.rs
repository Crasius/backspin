//! Times as the stage writes them, cut, never rounded, so a time never reads past the frame on
//! screen:
//!
//! - **The clock** (`m:ss`, [`Form::Clock`]): the Viewer's "0:21 / 0:56", Trim's position, the
//!   moments and the preview popup.
//! - **Hundredths** (`m:ss.hh`, [`Form::Hundredths`]): Trim's Start, End and Length, the handle
//!   popup.
//! - **Tenths** (`m:ss.t`, [`tenths`]): the full-screen trim bar.
//! - **Milliseconds** (`m:ss.mmm`, [`millis`]): the full-screen pill of a frame step.
//!
//! Both are `m:ss` below an hour and `h:mm:ss` from an hour on ([`TimeSpan`]'s own form), in
//! tabular figures. [`TimeText`] rewrites its buffer only when the shown unit changes, so a frame
//! that draws a time allocates nothing (UR-02).

use std::fmt::Write as _;

use bsp_i18n::language;
use bsp_model::time::TimeSpan;

/// How a [`TimeText`] writes its time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// `m:ss`.
    Clock,
    /// `m:ss.hh`.
    Hundredths,
}

/// A time in its [`Form`], rewritten into the same buffer only when what it shows changes.
#[derive(Clone, Debug)]
pub struct TimeText {
    form: Form,
    shown: Option<i64>,
    text: String,
}

impl TimeText {
    pub const fn new(form: Form) -> Self {
        Self { form, shown: None, text: String::new() }
    }

    /// `span` in this text's form.
    pub fn of(&mut self, span: TimeSpan) -> &str {
        let millis = span.as_millis().max(0);
        let unit = match self.form {
            Form::Clock => millis / 1000,
            Form::Hundredths => millis / 10,
        };
        if self.shown != Some(unit) {
            self.text.clear();
            match self.form {
                Form::Clock => write_clock(&mut self.text, span),
                Form::Hundredths => write_hundredths(&mut self.text, span),
            }
            self.shown = Some(unit);
        }
        &self.text
    }
}

/// `span` as `m:ss`.
pub fn clock(span: TimeSpan) -> String {
    let mut text = String::new();
    write_clock(&mut text, span);
    text
}

/// `span` as `m:ss.hh`.
pub fn hundredths(span: TimeSpan) -> String {
    let mut text = String::new();
    write_hundredths(&mut text, span);
    text
}

/// `span` as `m:ss.t`: the full-screen trim bar's kept part, a glance rather than a frame.
pub fn tenths(span: TimeSpan) -> String {
    let tenths = span.as_millis().max(0) / 100;
    let whole = TimeSpan::from_secs(tenths / 10);
    format!("{whole}{}{}", language().decimal, tenths % 10)
}

/// `span` as `m:ss.mmm`: a frame step's pill (`feedback`), where hundredths would hide a frame of
/// a 240 fps clip.
pub fn millis(span: TimeSpan) -> String {
    let millis = span.as_millis().max(0);
    let whole = TimeSpan::from_secs(millis / 1000);
    format!("{whole}{}{:03}", language().decimal, millis % 1000)
}

fn write_clock(out: &mut String, span: TimeSpan) {
    let whole = TimeSpan::from_secs(span.as_millis().max(0) / 1000);
    // Writing into a String cannot fail.
    let _infallible = write!(out, "{whole}");
}

fn write_hundredths(out: &mut String, span: TimeSpan) {
    let hundredths = span.as_millis().max(0) / 10;
    let whole = TimeSpan::from_secs(hundredths / 100);
    // Writing into a String cannot fail.
    let _infallible = write!(out, "{whole}{}{:02}", language().decimal, hundredths % 100);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(millis: i64) -> TimeSpan {
        TimeSpan::from_millis(millis)
    }

    #[test]
    fn hundredths_are_cut_never_rounded_and_follow_the_hour() {
        assert_eq!(hundredths(ms(12_400)), "0:12.40");
        assert_eq!(hundredths(ms(41_099)), "0:41.09", "never the end before the end");
        assert_eq!(hundredths(ms(119_999)), "1:59.99");
        assert_eq!(hundredths(ms(3_725_300)), "1:02:05.30");
        assert_eq!(hundredths(ms(-300)), "0:00.00");
        let mut text = TimeText::new(Form::Hundredths);
        assert_eq!(text.of(ms(28_700)), "0:28.70");
        assert_eq!(text.of(ms(28_709)), "0:28.70");
        assert_eq!(text.of(ms(28_710)), "0:28.71");
    }

    #[test]
    fn milliseconds_follow_the_clock() {
        assert_eq!(millis(ms(57_008)), "0:57.008");
        assert_eq!(millis(ms(3_725_300)), "1:02:05.300");
        assert_eq!(millis(ms(-5)), "0:00.000");
        assert_eq!(tenths(ms(51_290)), "0:51.2", "cut, not rounded");
        assert_eq!(tenths(ms(62_000)), "1:02.0");
    }

    #[test]
    fn the_clock_cuts_to_the_second() {
        assert_eq!(clock(ms(21_300)), "0:21");
        assert_eq!(clock(ms(59_999)), "0:59");
        assert_eq!(clock(ms(-1)), "0:00");
        let mut text = TimeText::new(Form::Clock);
        assert_eq!(text.of(ms(56_000)), "0:56");
        assert_eq!(text.of(ms(3_600_000)), "1:00:00");
    }
}
