//! The app and the user: say something, ask something, open something, wait.

use backspin_contract::answer;
use backspin_contract::clip::{ClipId, Span, Time};
use backspin_contract::message::GameRun;
use backspin_contract::op::{Answer, Op, Question, Target};
use backspin_contract::view::{Shows, Tone};

use crate::error::Result;
use crate::run;

/// A quiet line at the edge of the window: something is done.
pub fn tell(text: impl Into<String>) {
    run::order(line(text, Tone::Good, None));
}

/// A quiet line that only says something: nothing was made or changed.
pub fn note(text: impl Into<String>) {
    run::order(line(text, Tone::Neutral, None));
}

/// The same for something that did not come about, such as a name that is taken.
pub fn tell_warning(text: impl Into<String>) {
    run::order(line(text, Tone::Warning, None));
}

/// Says that something failed, with a button to `opens` and, when it `can_retry`, one to try it
/// again: whether the user wants that.
///
/// ```ignore
/// while let Err(error) = send(&clip).await {
///     if !app::tell_failed(error.text(), None, true).await { break }
/// }
/// ```
pub async fn tell_failed(text: impl Into<String>, opens: Option<Target>, can_retry: bool) -> bool {
    let mut line = line(text, Tone::Bad, opens);
    if let Op::Tell { asks_again, .. } = &mut line {
        *asks_again = can_retry;
    }
    if can_retry {
        return run::work(line, answer::AGAIN).await.unwrap_or(false);
    }
    run::order(line);
    false
}

fn line(text: impl Into<String>, tone: Tone, opens: Option<Target>) -> Op {
    Op::Tell { text: text.into(), tone, opens, asks_again: false }
}

/// A quiet line that opens something when it is clicked: a clip that was just made, a page.
pub fn tell_and_open(text: impl Into<String>, opens: Target) {
    run::order(line(text, Tone::Good, Some(opens)));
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

/// Opens the panel with a clip's details beside the wall. A field of the add-on's own part there
/// takes the keyboard when its view says so ([`focused`](crate::view::View::focused)).
pub fn open_details(clip: ClipId) {
    open(Target::Details(clip));
}

/// Opens a clip in the player at a time.
pub fn open_clip_at(clip: ClipId, at: Span) {
    run::order(Op::Open(Target::Clip { clip, at: Some(at) }));
}

/// Shows these clips on the wall under a title.
pub fn open_wall(title: impl Into<String>, clips: impl IntoIterator<Item = ClipId>) {
    let (title, clips) = (title.into(), clips.into_iter().collect());
    open(Target::Wall(Shows { title, clips, clears_filter: true, ..Shows::default() }));
}

/// Opens an address in the browser.
pub fn open_url(url: impl Into<String>) {
    run::order(Op::Open(Target::Url(url.into())));
}

/// Puts words on the clipboard.
pub fn copy(text: impl Into<String>) {
    run::order(Op::Copy(text.into()));
}

/// Lets the user pick the folder a [`storage`](crate::storage) keeps its clips in; `None` when they close
/// the dialog. An add-on writes no files of its own into one.
pub async fn pick_folder(title: impl Into<String>) -> Result<Option<String>> {
    run::work(Op::PickFolder { title: title.into() }, answer::FOLDER).await
}

/// Goes on after a while.
pub async fn sleep(span: Span) -> Result {
    run::work_only(Op::Sleep(span)).await
}

/// What time it is. A view that asks is drawn again on a new day, not with every second.
pub fn now() -> Time {
    match run::ask(Question::Now) {
        Answer::Now(now) => now,
        _ => Time::default(),
    }
}

/// The game that runs, by its id; the one in front when several do.
pub fn running_game() -> Option<String> {
    running_games().into_iter().next().map(|run| run.game)
}

/// Every game that runs, the one in front first.
pub fn running_games() -> Vec<GameRun> {
    match run::ask(Question::Running) {
        Answer::Running(runs) => runs.into_iter().filter(|run| run.ended.0 == 0).collect(),
        _ => Vec::new(),
    }
}

/// Whether another add-on, by its id, works here in a version this one was made for. `setup` names it
/// with [`needs`](crate::setup::Setup::needs) or [`goes_with`](crate::setup::Setup::goes_with). A view
/// that asks is drawn again when that changes.
///
/// ```ignore
/// row((self.notes(), app::has("organise").then(|| button("Collect").on_click(Self::collect))))
/// ```
pub fn has(addon: &str) -> bool {
    if !run::names(addon) {
        let says = "is not known here: write `app.goes_with(\"..\", \"1.0\", \"to ..\")` into `setup`, so \
                    the user learns what it is good for";
        run::warn_once(addon, says);
        return false;
    }
    matches!(run::ask(Question::Has(addon.to_owned())), Answer::Has(true))
}

/// The run of `game`, while it runs.
pub fn run_of(game: &str) -> Option<GameRun> {
    running_games().into_iter().find(|run| run.game == game)
}
