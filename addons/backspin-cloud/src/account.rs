//! The account: the sign-in and the way out, what the service said last, and when it is asked again.
//!
//! - **The account is read** (its plan and its space, and the links with it) when Backspin starts,
//!   when the page opens, when the pointer comes back to the page after a trip to the account's own,
//!   when a clip's menu opens and the last word is older than [`MENU`], every [`ROUND`], and
//!   [`SOONEST`] after a read that failed, or as much later as the service asks. No read waits for a
//!   game: only the uploads that start by themselves do. What asks while one is on its way gets one of
//!   its own after it.
//! - **The space alone is read** after what takes or frees some, at once and then every [`APART`]
//!   while more follows: thousands of files that go one after another share those reads, because the
//!   service takes few calls of an account at the same time.
//! - **The last word is kept** ([`Seen`]): the page shows the plan at once and a clip can be shared
//!   before any answer. The service still answers each upload and link by the plan as it is. It
//!   names the user's address, so it goes with the sign-in; whose the copies are stays
//!   ([`Known::account`]).
//! - **No room.** A clip that did not fit says so on the page until a read shows room for it.
//! - **Clips the service deleted** when a plan ended: once their time is over, their copies leave the
//!   clips. Until the list was read, each read of the account asks for it again.
//! - **A sign-out** shows at once, whatever the service still answers. A sign-in asked for
//!   meanwhile begins after it.

use std::convert::Infallible;

use backspin::prelude::*;
use backspin::storage;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::service::{self, Account, Room, Status, Unread, token};
use crate::{Cloud, links};

/// The normal round of the account (our own).
const ROUND: Span = mins(15);
/// How old its last word may be when a menu asks, and the shortest wait after a read that failed
/// (our own).
const MENU: Span = mins(1);
const SOONEST: Span = mins(1);
/// How far apart the space is read while files come and go (our own).
const APART: Span = secs(5);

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

/// What nobody keeps: how the sign-in goes, and what the page has to say.
#[derive(Clone, Debug, Default)]
pub struct Visit {
    /// The sign-in is open in the browser.
    pub in_browser: bool,
    /// The user signed out, and the service has not answered yet; whether they want in again.
    pub leaves: Option<bool>,
    /// What the last sign-in or sign-out came to, when it is worth a word.
    pub note: Option<Note>,
    /// Why the last read failed.
    pub trouble: String,
    /// The user went to the account's page and may come back with another plan.
    pub is_away: bool,
    /// The clips only in the cloud, while the page asks whether to sign out.
    pub leaving: Option<u32>,
    pub shortage: Option<Shortage>,
    /// The user asked for the missing clips and they are not all here yet; and that they came is
    /// theirs to read until the page opens anew.
    pub is_searching: bool,
    pub has_added: bool,
    /// A read is on its way, and another one was asked for since.
    is_reading: bool,
    is_read_due: bool,
    /// The same for the space alone.
    is_measuring: bool,
    is_measure_due: bool,
    /// The reads that failed so far: the next one waits for the last of them.
    failed: u32,
    /// No round reads before this: the last read failed.
    rests_until: Option<Time>,
    read_at: Option<Time>,
    /// The plan's end since which the copies were compared with the service's list.
    rechecked: Option<PlanEnd>,
    is_rechecking: bool,
}

/// That a plan ended, and when its clips are deleted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PlanEnd(Option<Time>);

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
    needs: u64,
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
    /// Changes what is known for now, and what `change` found there.
    fn visit<R>(&self, change: impl FnOnce(&mut Visit) -> R) -> R {
        let Ok(found) = self.visit.try_update(|visit| Ok::<_, Infallible>(change(visit)));
        found
    }

    /// Reads the account now, in the background.
    pub(crate) fn look(&self) {
        if !token().is_set() || self.visit.read(|visit| visit.leaves.is_some()) {
            return;
        }
        let is_first = self.visit(|visit| {
            visit.is_read_due = true;
            !std::mem::replace(&mut visit.is_reading, true)
        });
        if is_first {
            spawn(self.clone().read());
        }
    }

    /// Reads as long as somebody asks for another read.
    async fn read(self) -> Result {
        while self.visit(|visit| std::mem::take(&mut visit.is_read_due)) {
            let read = self.read_once().await;
            if !token().is_set() || self.visit.read(|visit| visit.leaves.is_some()) {
                break;
            }
            // The end of a sign-in is said by who ends it.
            let Err(Unread { why, wait }) = read else {
                self.visit.update(|visit| {
                    visit.trouble.clear();
                    visit.rests_until = None;
                });
                continue;
            };
            self.visit.update(|visit| why.text().clone_into(&mut visit.trouble));
            spawn(self.clone().read_again(wait.unwrap_or(SOONEST).max(SOONEST)));
        }
        self.visit.update(|visit| visit.is_reading = false);
        Ok(())
    }

    /// Reads once more after a read that failed, unless another one did since.
    async fn read_again(self, wait: Span) -> Result {
        let failed = self.visit(|visit| {
            visit.failed += 1;
            visit.rests_until = Some(app::now() + wait);
            visit.failed
        });
        app::sleep(wait).await?;
        if self.visit.read(|visit| visit.failed == failed && !visit.trouble.is_empty()) {
            self.look();
        }
        Ok(())
    }

    async fn read_once(&self) -> Result<(), Unread> {
        let asked_at = app::now();
        let account = service::account().await?;
        if account.can_share() || self.links.read(|own| own.has_any(&name_of(&account.email))) {
            // The links come with it; that they do not is no reason to know nothing.
            if let Err(error) = links::refresh(self.links.clone(), name_of(&account.email)).await {
                warn(format!("The links were not listed: {error}"));
            }
        }
        let storage = service::room().await?;
        self.take(account, storage);
        self.visit.update(|visit| visit.read_at = Some(asked_at));
        self.compare();
        Ok(())
    }

    fn take(&self, account: Account, storage: Room) {
        let is_other_plan = self.known.read(|known| {
            known.seen.as_ref().is_some_and(|seen| seen.account.plan != account.plan)
        });
        let room = storage.limit_bytes.unwrap_or(0).saturating_sub(storage.used_bytes);
        self.visit.update(|visit| {
            visit.is_away &= !is_other_plan;
            visit.shortage.take_if(|own| own.needs <= room);
        });
        let known =
            Known { account: name_of(&account.email), seen: Some(Seen { account, storage }) };
        if self.known.read(|own| *own != known) {
            self.known.set(known);
        }
    }

    /// Has the copies looked at whose clip the service deleted (module doc).
    fn compare(&self) {
        let ended = self.known.read(|known| {
            let seen = known.of_user()?;
            seen.account.running().is_none().then(|| seen.storage.deleted_at())
        });
        let Some(at) = ended else {
            return self.visit.update(|visit| visit.rechecked = None);
        };
        let is_done =
            self.visit.read(|visit| visit.is_rechecking || visit.rechecked == Some(PlanEnd(at)));
        if is_done || at.is_some_and(|at| app::now() < at) {
            return;
        }
        self.visit.update(|visit| visit.is_rechecking = true);
        let visit = self.visit.clone();
        spawn(async move {
            let compared = storage::recheck().await;
            visit.update(|visit| {
                visit.is_rechecking = false;
                visit.rechecked = compared.is_ok().then_some(PlanEnd(at));
            });
            compared
        });
    }

    /// What lies there is another size now: the space is read again (module doc).
    pub(crate) fn has_changed(&self) {
        let is_first = self.visit(|visit| {
            visit.is_measure_due = true;
            !std::mem::replace(&mut visit.is_measuring, true)
        });
        if is_first {
            spawn(self.clone().measure());
        }
    }

    /// Reads the space as long as it changes.
    async fn measure(self) -> Result {
        while self.visit(|visit| std::mem::take(&mut visit.is_measure_due)) {
            let storage = service::room().await;
            let account = self.known.read(|known| Some(known.of_user()?.account.clone()));
            match (account, storage) {
                (Some(account), Ok(storage)) => self.take(account, storage),
                // The read of the account says what is wrong, and when to ask again.
                _ => self.look(),
            }
            app::sleep(APART).await?;
        }
        self.visit.update(|visit| visit.is_measuring = false);
        Ok(())
    }

    /// A clip's menu opens: it shows what is known, and the service is asked when that is old.
    pub(crate) fn menu_opened(&self) {
        let is_old = self.visit.read(|visit| {
            let is_old = |at: Time| app::now() - at >= MENU;
            visit.trouble.is_empty() && visit.read_at.is_some_and(is_old)
        });
        if is_old {
            self.look();
        }
    }

    /// Reads in rounds while Backspin runs (module doc).
    pub(crate) async fn rounds(self) -> Result {
        loop {
            if self.visit.read(|visit| visit.rests_until.is_none_or(|until| until <= app::now())) {
                self.look();
            }
            app::sleep(ROUND).await?;
        }
    }

    pub(crate) async fn sign_in(&self) {
        if self.visit(|visit| visit.leaves.as_mut().map(|own| *own = true)).is_some() {
            return;
        }
        self.visit.update(|visit| {
            visit.in_browser = true;
            visit.note = None;
        });
        let ended = token().sign_in(service::sign_in()).await;
        self.visit.update(|visit| visit.in_browser = false);
        match ended {
            Ok(()) => {
                self.visit.update(|visit| {
                    visit.trouble.clear();
                    // The browser goes on to the account's page when no plan runs.
                    visit.is_away = true;
                });
                // It may be another one: until it is read, no copy counts as this account's.
                self.known.set(Known::default());
                self.first_read().await;
            }
            Err(error) if error.is(FaultKind::Declined) => {
                self.visit.update(|visit| visit.note = Some(Note::Cancelled));
            }
            Err(error) => {
                self.visit.update(|visit| visit.note = Some(Note::Failed(error.text().to_owned())));
            }
        }
    }

    /// Reads the account while the browser waits, which goes on to its page when no plan runs.
    async fn first_read(&self) {
        let account = service::account().await;
        let page = account.as_ref().ok().filter(|own| own.running().is_none());
        let page = page.map(|own| own.page.clone()).filter(|page| service::is_own_page(page));
        token().lead_on(page);
        if let Ok(account) = account {
            // Its space comes with the read that follows.
            let storage = Room { limit_bytes: None, ..Room::default() };
            self.take(account, storage);
        }
        storage::show();
        self.look();
    }

    /// Opens the page of the sign-in once more.
    pub(crate) fn open_again(&self) {
        token().open_again();
    }

    /// Only a page of the service itself.
    pub(crate) fn open_account(&self) {
        let page = self.known.read(|known| Some(known.of_user()?.account.page.clone()));
        if let Some(page) = page.filter(|page| service::is_own_page(page)) {
            self.visit.update(|visit| visit.is_away = true);
            app::open_url(page);
        }
    }

    /// Signs out, after a question when clips are only in the cloud.
    pub(crate) async fn sign_out(&self) -> Result {
        match storage::only_there().await.unwrap_or_default() {
            0 => self.leave().await,
            only => {
                self.visit.update(|visit| visit.leaving = Some(only));
                Ok(())
            }
        }
    }

    pub(crate) fn stay(&self) {
        self.visit.update(|visit| visit.leaving = None);
    }

    /// Everything of the account goes from this PC's view of it; the clips and their copies stay.
    pub(crate) async fn leave(&self) -> Result {
        self.visit.set(Visit { leaves: Some(false), ..Visit::default() });
        self.known.update(|known| known.seen = None);
        let ended = token().sign_out().await;
        let wants_in = self.visit(|visit| visit.leaves.take()).unwrap_or(false);
        if wants_in {
            self.sign_in().await;
        }
        ended
    }

    /// The service ended the sign-in.
    pub(crate) fn has_ended(&self) {
        let is_known = self.known.read(|known| known.seen.is_some());
        let is_leaving = self.visit.read(|visit| visit.leaves.is_some() || visit.in_browser);
        if token().is_set() || !is_known || is_leaving {
            return;
        }
        self.known.update(|known| known.seen = None);
        self.visit.set(Visit { note: Some(Note::Ended), ..Visit::default() });
    }

    pub(crate) fn page_opened(&self) {
        self.page.opened();
        self.visit.update(|visit| visit.has_added = false);
        self.look();
    }

    /// The pointer is back on the page, maybe from the account's own in the browser.
    pub(crate) fn came_back(&self) {
        if self.visit.read(|visit| visit.is_away) {
            self.look();
        }
    }

    pub(crate) async fn add_clips(&self) {
        if self.visit(|visit| std::mem::replace(&mut visit.is_searching, true)) {
            return;
        }
        self.visit.update(|visit| visit.has_added = false);
        // What it came to stands on the page.
        let _on_the_page = storage::bring_back().await;
        self.visit.update(|visit| {
            visit.is_searching = false;
            visit.has_added = true;
        });
    }

    /// A file of `bytes` did not fit; `is_held` as in [`Shortage`].
    pub(crate) fn had_no_room(&self, bytes: u64, is_held: bool) {
        self.visit.update(|visit| {
            let needs = service::counted(bytes);
            // Room for the smallest lets them go on.
            let needs = visit.shortage.map_or(needs, |own| own.needs.min(needs));
            visit.shortage = Some(Shortage { needs, is_held });
        });
        self.look();
    }
}

/// Where the user stands with Backspin Cloud.
#[derive(Clone, Debug, PartialEq)]
pub enum Stand {
    Out,
    /// The sign-in is open in the browser.
    Browser,
    /// Signed in; the account has not been read yet.
    Unread,
    NoPlan,
    Running {
        payment_failed: bool,
        used: u64,
        limit: u64,
    },
    /// The plan ended. The clips are deleted then; `None` when none are left.
    Ended(Option<Time>),
}

impl Stand {
    pub fn of(known: &Known, visit: &Visit) -> Self {
        let is_in = token().is_set() && visit.leaves.is_none();
        match known.of_user() {
            _ if visit.in_browser => Self::Browser,
            _ if !is_in => Self::Out,
            None => Self::Unread,
            Some(Seen { account, storage }) => match &account.plan {
                None => Self::NoPlan,
                Some(plan) if plan.status == Status::Ended => Self::Ended(storage.deleted_at()),
                Some(plan) => Self::Running {
                    payment_failed: plan.status == Status::PaymentFailed,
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
