//! The account: the sign-in and the way out, what the service said last, and when it is asked again.
//!
//! - **The account is read** (its plan and its space, and the links with it) when Backspin starts,
//!   when the page opens, when the pointer comes back to the page after a trip to the account's own,
//!   when a clip's menu opens and the last word is older than [`FRESH`], every [`ROUND`], and
//!   [`SOONEST_RETRY`] after a read that failed, or as much later as the service asks. No read waits for a
//!   game: only the uploads that start by themselves do. What asks while one is on its way gets one of
//!   its own after it.
//! - **The space alone is read** after what takes or frees some, at once and then every [`SPACE_PAUSE`]
//!   while more follows: thousands of files that go one after another share those reads, because the
//!   service takes few calls of an account at the same time.
//! - **The last word is kept** ([`Seen`]): the page shows the plan at once and a clip can be shared
//!   before any answer. The service still answers each upload and link by the plan as it is. It
//!   names the user's address, so it goes with the sign-in; whose the copies are stays
//!   ([`Known::account`]).
//! - **No room.** A clip that did not fit says so on the page until a read shows room for it.
//! - **Clips the service deleted** when a plan ended: once their time is over, their copies leave the
//!   clips. Until the list was read, each read of the account asks for it again.
//! - **A sign-out** shows at once, and nothing is kept of what the service still answers. A sign-in
//!   asked for meanwhile begins after it.

use std::convert::Infallible;

use backspin::prelude::*;
use backspin::storage;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::service::{self, Account, Room, Status, Unread, token};
use crate::{Cloud, links};

/// The normal round of the account (our own).
const ROUND: Span = mins(15);
/// How old its last word may be when a menu asks (our own).
const FRESH: Span = mins(1);
/// The shortest wait after a read that failed (our own).
const SOONEST_RETRY: Span = mins(1);
/// How far apart the space is read while files come and go (our own).
const SPACE_PAUSE: Span = secs(5);

/// What is kept of the account.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Known {
    /// The name the copies of the account are known by ([`name_of`]); empty before the first
    /// sign-in. It stays after a sign-out, because the clips do.
    pub account: String,
    pub seen: Option<Seen>,
}

/// What the service said last.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    pub account: Account,
    pub storage: Room,
}

/// What is forgotten when Backspin closes: how the sign-in goes, how the reads go, and what the page
/// has to say.
#[derive(Clone, Debug, Default)]
pub struct AccountState {
    /// The sign-in is open in the browser.
    pub is_in_browser: bool,
    /// The user signed out, and the service has not answered yet.
    pub is_signing_out: bool,
    /// They asked for a sign-in meanwhile.
    signs_in_again: bool,
    /// What the last sign-in or sign-out came to, when it is worth a word.
    pub note: Option<Note>,
    /// The page asks whether to sign out, because so many clips are only in the cloud.
    pub sign_out_question: Option<u32>,
    /// The user went to the account's page and may come back with another plan.
    pub is_on_account_page: bool,

    pub shortage: Option<Shortage>,
    /// The user asked for the missing clips and they are not all here yet.
    pub is_adding_clips: bool,
    /// They came, which is theirs to read until the page opens anew.
    pub has_added_clips: bool,

    /// Why the last read of the account failed.
    pub trouble: String,
    /// A read is on its way, and another one was asked for since.
    is_reading: bool,
    is_read_due: bool,
    /// The same for the space alone.
    is_reading_space: bool,
    is_space_due: bool,
    /// The reads that failed so far: the next one waits for the last of them.
    failed_reads: u32,
    /// No round reads before this: the last read failed.
    retry_at: Option<Time>,
    read_at: Option<Time>,
    /// The plan's end since which the copies were compared with the service's list.
    rechecked: Option<PlanEnd>,
    is_rechecking: bool,
}

/// That a plan ended, and when its clips are deleted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PlanEnd {
    deleted_at: Option<Time>,
}

/// A word on a sign-in, in the language the app speaks when it is read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    Cancelled,
    /// The service ended the sign-in.
    Ended,
    /// Why it failed.
    Failed(String),
}

impl Note {
    pub fn text(&self) -> &str {
        match self {
            Self::Cancelled => t!("note.cancelled"),
            Self::Ended => t!("note.ended"),
            Self::Failed(why) => why,
        }
    }
}

/// A clip that did not fit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortage {
    /// The bytes it needs, as the service counts them.
    needed_bytes: u64,
    /// Only uploads that never finished hold the space it needs.
    pub is_held: bool,
}

impl Known {
    /// The account that is signed in, as last read.
    pub fn of_user(&self) -> Option<&Seen> {
        self.seen.as_ref().filter(|_| token().is_set())
    }
}

/// The name the copies of this account are known by: 16 bytes of the address's SHA-256, so a file
/// beside a clip names no one.
pub fn name_of(email: &str) -> String {
    format!("account-{}", short_digest(email.trim().to_lowercase().as_bytes()))
}

pub fn short_digest(bytes: &[u8]) -> String {
    let mut first = [0; 16];
    first.copy_from_slice(&Sha256::digest(bytes)[..16]);
    format!("{:032x}", u128::from_be_bytes(first))
}

impl Cloud {
    /// Changes what is known for now, and returns what `change` found there.
    fn change_state<R>(&self, change: impl FnOnce(&mut AccountState) -> R) -> R {
        let Ok(found) = self.state.try_update(|state| Ok::<_, Infallible>(change(state)));
        found
    }

    pub(crate) fn is_signed_in(&self) -> bool {
        token().is_set() && !self.state.read(|state| state.is_signing_out)
    }

    /// Reads the account now, in the background.
    pub(crate) fn read_account(&self) {
        if !self.is_signed_in() {
            return;
        }
        let was_reading = self.change_state(|state| {
            state.is_read_due = true;
            std::mem::replace(&mut state.is_reading, true)
        });
        if !was_reading {
            spawn(self.clone().read_while_due());
        }
    }

    /// Reads as long as somebody asks for another read.
    async fn read_while_due(self) -> Result {
        while self.change_state(|state| std::mem::take(&mut state.is_read_due)) {
            let read = self.read_once().await;
            // The end of a sign-in is said by who ends it.
            if !self.is_signed_in() {
                break;
            }
            match read {
                Ok(()) => self.state.update(|state| {
                    state.trouble.clear();
                    state.retry_at = None;
                }),
                Err(Unread { why, wait }) => {
                    self.state.update(|state| why.text().clone_into(&mut state.trouble));
                    let wait = wait.unwrap_or(SOONEST_RETRY).max(SOONEST_RETRY);
                    spawn(self.clone().read_again_after(wait));
                }
            }
        }
        self.state.update(|state| state.is_reading = false);
        Ok(())
    }

    /// Reads once more after a read that failed, unless another one did since.
    async fn read_again_after(self, wait: Span) -> Result {
        let failed_reads = self.change_state(|state| {
            state.failed_reads += 1;
            state.retry_at = Some(app::now() + wait);
            state.failed_reads
        });
        app::sleep(wait).await?;
        let is_still_failed = self
            .state
            .read(|state| state.failed_reads == failed_reads && !state.trouble.is_empty());
        if is_still_failed {
            self.read_account();
        }
        Ok(())
    }

    async fn read_once(&self) -> Result<(), Unread> {
        let asked_at = app::now();
        let account = service::account().await?;
        let account_name = name_of(&account.email);
        if account.can_share() || self.links.read(|links| links.has_any(&account_name)) {
            // The links come with it; that they do not is no reason to know nothing.
            if let Err(error) = links::refresh(self.links.clone(), account_name).await {
                warn(format!("The links were not listed: {error}"));
            }
        }
        let storage = service::room().await?;
        self.keep(account, storage);
        self.state.update(|state| state.read_at = Some(asked_at));
        self.recheck_once_deleted();
        Ok(())
    }

    /// Keeps what the service said, unless the user signed out since it was asked.
    fn keep(&self, account: Account, storage: Room) {
        if !self.is_signed_in() {
            return;
        }
        let is_other_plan = self.known.read(|known| {
            known.seen.as_ref().is_some_and(|seen| seen.account.plan != account.plan)
        });
        let free_bytes = storage.limit_bytes.unwrap_or(0).saturating_sub(storage.used_bytes);
        self.state.update(|state| {
            if is_other_plan {
                state.is_on_account_page = false;
            }
            state.shortage.take_if(|shortage| shortage.needed_bytes <= free_bytes);
        });
        let known =
            Known { account: name_of(&account.email), seen: Some(Seen { account, storage }) };
        if self.known.read(|known_before| *known_before != known) {
            self.known.set(known);
        }
    }

    /// Has the copies looked at whose clip the service deleted (module doc).
    fn recheck_once_deleted(&self) {
        let plan_end = self.known.read(|known| {
            let Seen { account, storage } = known.of_user()?;
            account.running().is_none().then(|| PlanEnd { deleted_at: storage.deleted_at() })
        });
        let Some(plan_end) = plan_end else {
            return self.state.update(|state| state.rechecked = None);
        };
        let is_deleted = plan_end.deleted_at.is_none_or(|deleted_at| deleted_at <= app::now());
        let is_done =
            self.state.read(|state| state.is_rechecking || state.rechecked == Some(plan_end));
        if is_deleted && !is_done {
            self.state.update(|state| state.is_rechecking = true);
            spawn(self.clone().recheck(plan_end));
        }
    }

    async fn recheck(self, plan_end: PlanEnd) -> Result {
        let result = storage::recheck().await;
        self.state.update(|state| {
            state.is_rechecking = false;
            state.rechecked = result.is_ok().then_some(plan_end);
        });
        result
    }

    /// Files came or went, so the space is read again (module doc).
    pub(crate) fn space_changed(&self) {
        let was_reading = self.change_state(|state| {
            state.is_space_due = true;
            std::mem::replace(&mut state.is_reading_space, true)
        });
        if !was_reading {
            spawn(self.clone().read_space_while_due());
        }
    }

    /// Reads the space as long as it changes.
    async fn read_space_while_due(self) -> Result {
        while self.change_state(|state| std::mem::take(&mut state.is_space_due)) {
            let storage = service::room().await;
            let account = self.known.read(|known| Some(known.of_user()?.account.clone()));
            match (account, storage) {
                (Some(account), Ok(storage)) => self.keep(account, storage),
                // The read of the account says what is wrong, and when to ask again.
                _ => self.read_account(),
            }
            app::sleep(SPACE_PAUSE).await?;
        }
        self.state.update(|state| state.is_reading_space = false);
        Ok(())
    }

    /// A clip's menu opens: it shows what is known, and the service is asked when that is old.
    pub(crate) fn menu_opened(&self, _: MenuAsked) {
        let is_old = self.state.read(|state| {
            let is_old = |read_at: Time| app::now() - read_at >= FRESH;
            state.trouble.is_empty() && state.read_at.is_some_and(is_old)
        });
        if is_old {
            self.read_account();
        }
    }

    /// Reads in rounds while Backspin runs (module doc).
    pub(crate) async fn read_in_rounds(self) -> Result {
        loop {
            let may_read =
                self.state.read(|state| state.retry_at.is_none_or(|at| at <= app::now()));
            if may_read {
                self.read_account();
            }
            app::sleep(ROUND).await?;
        }
    }

    pub(crate) async fn sign_in(&self) {
        let is_signing_out = self.change_state(|state| {
            state.signs_in_again = state.is_signing_out;
            state.is_signing_out
        });
        if is_signing_out {
            return;
        }
        self.state.update(|state| {
            state.is_in_browser = true;
            state.note = None;
        });
        let result = token().sign_in(service::sign_in()).await;
        self.state.update(|state| state.is_in_browser = false);
        match result {
            Ok(()) => {
                self.state.update(|state| {
                    state.trouble.clear();
                    // The browser goes on to the account's page when no plan runs.
                    state.is_on_account_page = true;
                });
                // It may be another one: until it is read, no copy counts as this account's.
                self.known.set(Known::default());
                self.first_read().await;
            }
            Err(error) => {
                let note = if error.is(FaultKind::Declined) {
                    Note::Cancelled
                } else {
                    Note::Failed(error.text().to_owned())
                };
                self.state.update(|state| state.note = Some(note));
            }
        }
    }

    /// Reads the account while the browser waits, which goes on to its page when no plan runs.
    async fn first_read(&self) {
        let account = service::account().await;
        let without_plan = account.as_ref().ok().filter(|account| account.running().is_none());
        let page = without_plan.map(|account| account.page.clone());
        token().lead_on(page.filter(|page| service::is_own_page(page)));
        if let Ok(account) = account {
            // Its space comes with the read that follows.
            let storage = Room { limit_bytes: None, ..Room::default() };
            self.keep(account, storage);
        }
        storage::show();
        self.read_account();
    }

    /// Opens the page of the sign-in once more.
    pub(crate) fn open_again(&self) {
        token().open_again();
    }

    /// Only a page of the service itself.
    pub(crate) fn open_account_page(&self) {
        let page = self.known.read(|known| Some(known.of_user()?.account.page.clone()));
        if let Some(page) = page.filter(|page| service::is_own_page(page)) {
            self.state.update(|state| state.is_on_account_page = true);
            app::open_url(page);
        }
    }

    /// Signs out, after a question when clips are only in the cloud.
    pub(crate) async fn sign_out(&self) -> Result {
        match storage::only_there().await.unwrap_or_default() {
            0 => self.sign_out_now().await,
            clips_only_there => {
                self.state.update(|state| state.sign_out_question = Some(clips_only_there));
                Ok(())
            }
        }
    }

    pub(crate) fn stay_signed_in(&self) {
        self.state.update(|state| state.sign_out_question = None);
    }

    /// Everything of the account goes from this PC's view of it; the clips and their copies stay.
    pub(crate) async fn sign_out_now(&self) -> Result {
        self.state.set(AccountState { is_signing_out: true, ..AccountState::default() });
        self.known.update(|known| known.seen = None);
        let result = token().sign_out().await;
        let signs_in_again = self.change_state(|state| {
            state.is_signing_out = false;
            std::mem::take(&mut state.signs_in_again)
        });
        if signs_in_again {
            self.sign_in().await;
        }
        result
    }

    /// The token of the sign-in is among the settings: when it is gone and nobody here signed out,
    /// the service ended the sign-in.
    pub(crate) fn settings_changed(&self, _: SettingsChanged) {
        let is_known = self.known.read(|known| known.seen.is_some());
        let is_expected = self.state.read(|state| state.is_signing_out || state.is_in_browser);
        if token().is_set() || !is_known || is_expected {
            return;
        }
        self.known.update(|known| known.seen = None);
        self.state.set(AccountState { note: Some(Note::Ended), ..AccountState::default() });
    }

    pub(crate) fn page_opened(&self) {
        storage::show();
        self.state.update(|state| state.has_added_clips = false);
        self.read_account();
    }

    /// The pointer is back on the page, maybe from the account's own in the browser.
    pub(crate) fn came_back(&self) {
        if self.state.read(|state| state.is_on_account_page) {
            self.read_account();
        }
    }

    pub(crate) async fn add_clips(&self) {
        if self.change_state(|state| std::mem::replace(&mut state.is_adding_clips, true)) {
            return;
        }
        self.state.update(|state| state.has_added_clips = false);
        // What it came to stands on the page.
        let _on_the_page = storage::bring_back().await;
        self.state.update(|state| {
            state.is_adding_clips = false;
            state.has_added_clips = true;
        });
    }

    /// A file of `bytes` did not fit; `is_held` as in [`Shortage`].
    pub(crate) fn had_no_room(&self, bytes: u64, is_held: bool) {
        let needed_bytes = service::counted(bytes);
        self.state.update(|state| {
            // Room for the smallest lets them go on.
            let smallest = state
                .shortage
                .map_or(needed_bytes, |shortage| shortage.needed_bytes.min(needed_bytes));
            state.shortage = Some(Shortage { needed_bytes: smallest, is_held });
        });
        self.read_account();
    }
}

/// Where the user stands with Backspin Cloud.
#[derive(Clone, Debug, PartialEq)]
pub enum Stand {
    SignedOut,
    /// The sign-in is open in the browser.
    InBrowser,
    /// Signed in; the account has not been read yet.
    Unread,
    NoPlan,
    Running {
        has_payment_failed: bool,
        space: UsedSpace,
    },
    /// The plan ended. The clips are deleted then; `None` when none are left.
    Ended {
        deleted_at: Option<Time>,
    },
}

/// How much of the plan's space is used, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UsedSpace {
    pub used: u64,
    pub limit: u64,
}

impl UsedSpace {
    /// Whether nine tenths of it are used.
    pub fn is_almost_full(self) -> bool {
        u128::from(self.used) * 10 >= u128::from(self.limit) * 9
    }
}

impl Stand {
    pub fn of(known: &Known, state: &AccountState) -> Self {
        if state.is_in_browser {
            return Self::InBrowser;
        }
        if !token().is_set() || state.is_signing_out {
            return Self::SignedOut;
        }
        let Some(Seen { account, storage }) = known.of_user() else { return Self::Unread };
        match &account.plan {
            None => Self::NoPlan,
            Some(plan) if plan.status == Status::Ended => {
                Self::Ended { deleted_at: storage.deleted_at() }
            }
            Some(plan) => Self::Running {
                has_payment_failed: plan.status == Status::PaymentFailed,
                space: UsedSpace {
                    used: storage.used_bytes,
                    limit: storage.limit_bytes.unwrap_or(plan.gigabytes * 1_000_000_000),
                },
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_is_named_by_no_address_and_the_same_however_it_is_typed() {
        let id = name_of("Ada@Example.com ");
        assert_eq!(id, name_of("ada@example.com"));
        assert_ne!(id, name_of("ada@example.org"));
        assert!(!id.contains("ada"), "{id}");
    }
}
