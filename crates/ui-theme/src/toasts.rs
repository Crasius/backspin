//! The toasts' model: what stands, for how long, and what each offers;
//! `ui-widgets::feedback::toast` draws them in the free rect its caller passes (UL-14).
//!
//! - Only the user's own actions toast (UW-02); background events go to the activity log.
//! - An error takes a [`WaysOut`], which cannot be empty (UW-01): Retry, Open folder, Copy path or
//!   the setup step. Errors stay until the user dismisses them or takes a way out.
//! - An action that reaches past egui (Open folder asks the shell) is built where that reach lives,
//!   with [`ToastAction::fallible`]: this crate makes no system call, so
//!   `ui_base::platform::open_folder_action` is the app's Open folder.
//! - The same text replaces the toast that shows it instead of stacking a copy, and at most
//!   [`MAX_VISIBLE`] stand at once; a newer one pushes out the oldest.
//! - A toast says what happened in the words of that moment. [`Words`] from a message without
//!   values (a text, an action's label) follow the language instead, also while the toast stands.
//! - Time is the input time (`ctx.input(|i| i.time)`), so tests drive it without a clock.

use std::collections::VecDeque;
use std::io;

use bsp_i18n::{Text, text};
use bsp_model::ids::ClipId;

use crate::theme::icons::{self, Icon};

/// How long a plain toast stands; our own number.
pub const SHOW_FOR: f64 = 5.0;
/// How long one with an action (Undo) stands: long enough to reach the button.
pub const SHOW_WITH_ACTIONS_FOR: f64 = 10.0;
/// How long a toast stays after the pointer left it.
pub const HOLD_AFTER_HOVER: f64 = 2.0;
/// Toasts standing at once (UW-02).
pub const MAX_VISIBLE: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Info,
    Success,
    Warning,
    Error,
}

/// What a toast or its action says: a message that follows the language, or finished words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Words {
    Message(Text),
    Said(String),
}

impl Words {
    fn get(&self) -> &str {
        match self {
            Self::Message(text) => text.get(),
            Self::Said(words) => words,
        }
    }
}

impl From<Text> for Words {
    fn from(text: Text) -> Self {
        Self::Message(text)
    }
}

impl From<String> for Words {
    fn from(words: String) -> Self {
        Self::Said(words)
    }
}

impl From<&str> for Words {
    fn from(words: &str) -> Self {
        Self::Said(words.to_owned())
    }
}

/// One action a toast offers.
pub struct ToastAction {
    icon: Icon,
    label: Words,
    run: Run,
}

/// What an action built by the caller runs.
type Runs = Box<dyn FnOnce(&egui::Context) -> io::Result<()>>;

enum Run {
    Context(Runs),
    Copy(String),
    Retry(egui::Id),
}

#[derive(Clone, Copy, Default)]
struct RetryAsked;

impl ToastAction {
    pub fn new(
        icon: Icon,
        label: impl Into<Words>,
        run: impl FnOnce(&egui::Context) + 'static,
    ) -> Self {
        Self::fallible(icon, label, move |ctx| {
            run(ctx);
            Ok(())
        })
    }

    /// An action that can fail (the folder to open is gone): the toast's widget shows the
    /// reason in a toast of its own.
    pub fn fallible(
        icon: Icon,
        label: impl Into<Words>,
        run: impl FnOnce(&egui::Context) -> io::Result<()> + 'static,
    ) -> Self {
        Self { icon, label: label.into(), run: Run::Context(Box::new(run)) }
    }

    /// Asks the view behind `id` to try again; it finds the request with [`take_retry`] and
    /// retries with the input it holds now (UW-06).
    pub fn retry(id: egui::Id) -> Self {
        Self {
            icon: icons::ARROW_CLOCKWISE,
            label: text!("toast.retry").into(),
            run: Run::Retry(id),
        }
    }

    /// Copies `text` to the clipboard under `label` ("Copy path", "Copy details").
    pub fn copy(label: impl Into<Words>, text: impl Into<String>) -> Self {
        Self { icon: icons::COPY, label: label.into(), run: Run::Copy(text.into()) }
    }

    pub fn icon(&self) -> Icon {
        self.icon
    }

    pub fn label(&self) -> &str {
        self.label.get()
    }

    /// Runs the action; only a [`fallible`](Self::fallible) one can fail, with its own reason.
    pub fn run(self, ctx: &egui::Context) -> io::Result<()> {
        match self.run {
            Run::Context(run) => run(ctx)?,
            Run::Copy(text) => ctx.copy_text(text),
            Run::Retry(id) => ctx.data_mut(|data| {
                data.insert_temp(id, RetryAsked);
            }),
        }
        Ok(())
    }
}

/// True once after a Retry for `id` was taken; the view then retries with its current input.
pub fn take_retry(ctx: &egui::Context, id: egui::Id) -> bool {
    ctx.data_mut(|data| data.remove_temp::<RetryAsked>(id).is_some())
}

/// The ways out of an error: never empty, so an error toast always offers one (UW-01).
pub struct WaysOut(Vec<ToastAction>);

impl WaysOut {
    pub fn new(first: ToastAction) -> Self {
        Self(vec![first])
    }

    #[must_use]
    pub fn and(mut self, next: ToastAction) -> Self {
        self.0.push(next);
        self
    }

    #[must_use]
    pub fn and_some(self, next: Option<ToastAction>) -> Self {
        match next {
            Some(next) => self.and(next),
            None => self,
        }
    }
}

impl From<ToastAction> for WaysOut {
    fn from(action: ToastAction) -> Self {
        Self::new(action)
    }
}

/// One toast standing.
pub struct Toast {
    id: u64,
    severity: Severity,
    text: Words,
    actions: Vec<ToastAction>,
    clip: Option<ClipId>,
    shown_at: f64,
    /// Input time it leaves; `None` stands until dismissed.
    leaves_at: Option<f64>,
}

impl Toast {
    /// Stable while the toast stands, also across a replacement: the widget's id salt.
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn severity(&self) -> Severity {
        self.severity
    }

    pub fn text(&self) -> &str {
        self.text.get()
    }

    pub fn actions(&self) -> &[ToastAction] {
        &self.actions
    }

    /// The clip that was saved, on a note about one ([`Toasts::saved`]).
    pub fn clip(&self) -> Option<ClipId> {
        self.clip
    }

    /// Input time it appeared, for its entrance.
    pub fn shown_at(&self) -> f64 {
        self.shown_at
    }

    /// Input time it leaves; `None` stands until dismissed.
    pub fn leaves_at(&self) -> Option<f64> {
        self.leaves_at
    }
}

/// The toasts standing, oldest first.
#[derive(Default)]
pub struct Toasts {
    standing: VecDeque<Toast>,
    next_id: u64,
}

impl Toasts {
    pub fn info(&mut self, now: f64, text: impl Into<Words>) {
        self.show(now, Severity::Info, (text.into(), None), Vec::new());
    }

    /// A confirmation of the user's action, with an Undo when it has one or the way to what it made.
    pub fn success(&mut self, now: f64, text: impl Into<Words>, next: Option<ToastAction>) {
        self.show(now, Severity::Success, (text.into(), None), next.into_iter().collect());
    }

    /// The same for a new clip that was saved: whoever draws it can show more about that clip there.
    pub fn saved(
        &mut self,
        now: f64,
        text: impl Into<Words>,
        next: Option<ToastAction>,
        clip: ClipId,
    ) {
        let said = (text.into(), Some(clip));
        self.show(now, Severity::Success, said, next.into_iter().collect());
    }

    pub fn warning(&mut self, now: f64, text: impl Into<Words>, ways_out: Option<WaysOut>) {
        let actions = ways_out.map(|ways_out| ways_out.0).unwrap_or_default();
        self.show(now, Severity::Warning, (text.into(), None), actions);
    }

    /// An error in a plain sentence that names the reason (UW-03), with its ways out.
    pub fn error(&mut self, now: f64, text: impl Into<Words>, ways_out: WaysOut) {
        self.show(now, Severity::Error, (text.into(), None), ways_out.0);
    }

    fn show(
        &mut self,
        now: f64,
        severity: Severity,
        (text, clip): (Words, Option<ClipId>),
        actions: Vec<ToastAction>,
    ) {
        let leaves_at = match (severity, actions.is_empty()) {
            (Severity::Error, _) => None,
            (_, true) => Some(now + SHOW_FOR),
            (_, false) => Some(now + SHOW_WITH_ACTIONS_FOR),
        };
        if let Some(same) = self.standing.iter_mut().find(|toast| toast.text == text) {
            same.severity = severity;
            same.actions = actions;
            same.clip = clip;
            same.leaves_at = leaves_at;
            return;
        }
        if self.standing.len() >= MAX_VISIBLE {
            self.standing.pop_front();
        }
        self.next_id += 1;
        self.standing.push_back(Toast {
            id: self.next_id,
            severity,
            text,
            actions,
            clip,
            shown_at: now,
            leaves_at,
        });
    }

    /// The toasts standing, oldest first.
    pub fn standing(&self) -> impl ExactSizeIterator<Item = &Toast> {
        self.standing.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.standing.is_empty()
    }

    /// Drops the toasts whose time is up; returns the seconds until the next one leaves, for one
    /// `request_repaint_after` instead of a repaint every frame.
    pub fn tick(&mut self, now: f64) -> Option<f64> {
        self.standing.retain(|toast| toast.leaves_at.is_none_or(|leaves_at| leaves_at > now));
        self.standing
            .iter()
            .filter_map(|toast| toast.leaves_at)
            .map(|leaves_at| leaves_at - now)
            .min_by(f64::total_cmp)
    }

    /// The pointer rests on toast `id`: it stays at least [`HOLD_AFTER_HOVER`] longer.
    pub fn hold(&mut self, id: u64, now: f64) {
        if let Some(toast) = self.standing.iter_mut().find(|toast| toast.id == id)
            && let Some(leaves_at) = &mut toast.leaves_at
        {
            *leaves_at = leaves_at.max(now + HOLD_AFTER_HOVER);
        }
    }

    pub fn dismiss(&mut self, id: u64) {
        self.standing.retain(|toast| toast.id != id);
    }

    /// The user took action `index` of toast `id`: the toast leaves and hands the action over to
    /// run.
    pub fn take_action(&mut self, id: u64, index: usize) -> Option<ToastAction> {
        let at = self.standing.iter().position(|toast| toast.id == id)?;
        let mut toast = self.standing.remove(at)?;
        (index < toast.actions.len()).then(|| toast.actions.swap_remove(index))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        HOLD_AFTER_HOVER, MAX_VISIBLE, SHOW_FOR, ToastAction, Toasts, WaysOut, icons, take_retry,
    };

    fn texts(toasts: &Toasts) -> Vec<&str> {
        toasts.standing().map(super::Toast::text).collect()
    }

    #[test]
    fn the_same_text_replaces_and_at_most_two_stand() {
        let mut toasts = Toasts::default();
        toasts.info(0.0, "Clip saved.");
        let first = toasts.standing().next().map(super::Toast::id);
        toasts.info(1.0, "Clip saved.");
        assert_eq!(texts(&toasts), ["Clip saved."], "replaced, not stacked");
        assert_eq!(toasts.standing().next().map(super::Toast::id), first, "same widget");
        assert_eq!(toasts.tick(1.0), Some(SHOW_FOR), "the replacement restarted its time");
        toasts.info(2.0, "Recording started.");
        toasts.info(3.0, "Bookmark added.");
        assert_eq!(toasts.standing().len(), MAX_VISIBLE);
        assert_eq!(texts(&toasts), ["Recording started.", "Bookmark added."], "oldest left");
    }

    #[test]
    fn plain_toasts_leave_and_hovered_ones_wait() {
        let mut toasts = Toasts::default();
        toasts.info(0.0, "Clip saved.");
        let id = toasts.standing().next().map_or(0, super::Toast::id);
        toasts.hold(id, SHOW_FOR - 0.5);
        assert_eq!(toasts.tick(SHOW_FOR), Some(HOLD_AFTER_HOVER - 0.5), "held past its time");
        assert_eq!(toasts.tick(SHOW_FOR + HOLD_AFTER_HOVER), None);
        assert!(toasts.is_empty());
    }

    #[test]
    fn errors_stand_until_a_way_out_is_taken() {
        let ctx = egui::Context::default();
        let view = egui::Id::unique("library scan");
        let mut toasts = Toasts::default();
        let ways_out = WaysOut::new(ToastAction::retry(view))
            .and_some(Some(ToastAction::copy("Copy path", "D:\\Clips")));
        toasts.error(0.0, "The clip folder D:\\Clips is locked by another program.", ways_out);
        assert_eq!(toasts.tick(3600.0), None, "an error has no deadline");
        let id = toasts.standing().next().map_or(0, super::Toast::id);
        let retry = toasts.take_action(id, 0).expect("Retry is the first way out");
        retry.run(&ctx).expect("a retry always runs");
        assert!(toasts.is_empty(), "taking a way out closes the toast");
        assert!(take_retry(&ctx, view), "the view sees the retry once");
        assert!(!take_retry(&ctx, view));
    }

    /// Open folder is built where the shell call lives; its reason must still reach the widget that
    /// shows it.
    #[test]
    fn a_fallible_action_hands_its_reason_back() {
        let ctx = egui::Context::default();
        let gone = ToastAction::fallible(icons::FOLDER_OPEN, "Open folder", |_| {
            Err(std::io::Error::new(std::io::ErrorKind::NotFound, "the folder is gone"))
        });
        let error = gone.run(&ctx).expect_err("the folder is gone");
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    }
}
