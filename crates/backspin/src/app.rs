//! The app and the user: say something, ask something, open something, wait.

use backspin_contract::clip::{ClipId, Local, Span, Time, mins};
use backspin_contract::op::{Answer, Op, Question, Target};
use backspin_contract::view::Shows;

use crate::error::Result;
use crate::run;

/// A quiet line at the edge of the window.
pub fn tell(text: impl Into<String>) {
    run::order(Op::Tell { text: text.into(), is_error: false, opens: None });
}

/// A quiet line that opens something when it is clicked: a clip that was just made, a page.
pub fn tell_and_open(text: impl Into<String>, opens: Target) {
    run::order(Op::Tell { text: text.into(), is_error: false, opens: Some(opens) });
}

/// Asks before something happens; the handler goes on only when the user says yes.
///
/// ```ignore
/// app::confirm("Send this clip to Discord?", "Everyone in the channel can see it.", "Send").await?;
/// ```
pub async fn confirm(
    title: impl Into<String>,
    text: impl Into<String>,
    yes: impl Into<String>,
) -> Result {
    let (title, text, yes) = (title.into(), text.into(), yes.into());
    run::work_only(Op::Confirm { title, text, yes, is_danger: false }).await
}

/// [`confirm`] for something that cannot be taken back.
pub async fn confirm_danger(
    title: impl Into<String>,
    text: impl Into<String>,
    yes: impl Into<String>,
) -> Result {
    let (title, text, yes) = (title.into(), text.into(), yes.into());
    run::work_only(Op::Confirm { title, text, yes, is_danger: true }).await
}

/// Opens anything the app or Windows can open.
pub fn open(target: Target) {
    run::order(Op::Open(target));
}

/// Opens a page of this add-on.
pub fn open_page(id: &str) {
    run::order(Op::Open(Target::Page(id.to_owned())));
}

/// Opens a clip in the player.
pub fn open_clip(clip: ClipId) {
    run::order(Op::Open(Target::Clip { clip, at: None }));
}

/// Opens a clip in the player at a time.
pub fn open_clip_at(clip: ClipId, at: Span) {
    run::order(Op::Open(Target::Clip { clip, at: Some(at) }));
}

/// Shows these clips on the wall under a title.
pub fn open_wall(title: impl Into<String>, clips: impl IntoIterator<Item = ClipId>) {
    let (title, clips) = (title.into(), clips.into_iter().collect());
    open(Target::Wall(Shows { title, clips, key: String::new() }));
}

/// Opens an address in the browser.
pub fn open_url(url: impl Into<String>) {
    run::order(Op::Open(Target::Url(url.into())));
}

/// Puts words on the clipboard.
pub fn copy(text: impl Into<String>) {
    run::order(Op::Copy(text.into()));
}

/// Lets the user pick a folder; `None` when they close the dialog.
pub async fn pick_folder(title: impl Into<String>) -> Result<Option<String>> {
    run::work(Op::PickFolder { title: title.into() }).await
}

/// Goes on after a while.
pub async fn sleep(span: Span) -> Result {
    run::work_only(Op::Sleep(span)).await
}

/// What time it is.
pub fn now() -> Time {
    match run::ask(Question::Now) {
        Answer::Now(now) => now,
        _ => Time::default(),
    }
}

/// A time as the clock on the user's wall shows it: its day, its hour.
pub fn local(time: Time) -> Local {
    match run::ask(Question::Offset(time)) {
        Answer::Offset(minutes) => Local::of(time, mins(minutes.into())),
        _ => Local::of(time, Span(0)),
    }
}

/// When something was, as people say it: `Today 21:40`, `Yesterday 21:40`, `12 Dec 21:40`, and
/// with its year when that is another one.
pub fn when(time: Time) -> String {
    let then = local(time);
    format!("{} {:02}:{:02}", day(time), then.hour, then.minute)
}

/// The day of a time, as people say it: `Today`, `Yesterday`, `12 Dec`, `12 Dec 2025`.
pub fn day(time: Time) -> String {
    const MONTHS: [&str; 12] =
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (then, today) = (local(time), local(now()));
    match today.days() - then.days() {
        0 => return "Today".to_owned(),
        1 => return "Yesterday".to_owned(),
        _ => {}
    }
    let month = MONTHS.get(usize::from(then.month).saturating_sub(1)).unwrap_or(&"");
    match then.year == today.year {
        true => format!("{} {month}", then.day),
        false => format!("{} {month} {}", then.day, then.year),
    }
}

/// The game that runs, by its id.
pub fn running_game() -> Option<String> {
    match run::ask(Question::Running) {
        Answer::Running(game) => game,
        _ => None,
    }
}
