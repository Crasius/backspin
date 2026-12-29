//! The page. One page, little text:
//!
//! - **Signed out**: one row with "Get started". While the browser is open, one line and "Open
//!   again".
//! - **Signed in without a plan**: "Open account page" and the account.
//! - **Running**: what the uploads do; the used space as a line and a bar, with the one thing that is
//!   wrong under it, if one is; the account. At the right the rules, while the plan includes links
//!   what a link plays, and the network.
//! - **The plan ended**: until when the clips play.
//! - **Clips this library does not have**, under the space: how far they are while they come, else
//!   how many there are and "Add to library". Nothing when none is missing.

use backspin::prelude::*;
use backspin::storage::{self, Line, Quality, StorageState};
use kit_storage::{COLUMN_MIN, Page, Place, Words, network, rules, uploads};

use crate::Cloud;
use crate::account::{Shortage, Stand, Visit};

/// A gigabyte as plans count it.
const GB: u64 = 1_000_000_000;
/// What a link plays, in the order of the list.
pub const QUALITIES: [Quality; 4] =
    [Quality::Original, Quality::High, Quality::Balanced, Quality::Small];

impl Place for Cloud {
    fn page(&self) -> &Page {
        &self.page
    }

    fn words() -> Words {
        Words {
            uploads: t!("uploads.title"),
            switch: t!("uploads.switch"),
            stored: t!("uploads.stored"),
            // Signed out, the page has no such card.
            no_place: "",
            is_copy: false,
            what: t!("rules.what"),
            age: t!("rules.age"),
            after: t!("rules.after"),
            kept: t!("rules.kept"),
            remove_explained: t!("rules.remove_explained"),
            question: t!("rules.question"),
            confirm: t!("rules.confirm"),
            tested: t!("speed.line").to_owned(),
            typed: t!("speed.typed", free = Line::FREE),
            to: t!("speed.to"),
            at: t!("speed.at"),
        }
    }
}

impl Cloud {
    pub(crate) fn settings_page(&self) -> View {
        let own = storage::state();
        let (known, visit) = (self.known.get(), self.visit.get());
        let stand = Stand::of(&known, &visit);
        let is_running = matches!(stand, Stand::Running { .. });
        let stopped = visit.shortage.map(|_| t!("uploads.no_space"));
        let left = [
            is_running.then(|| uploads::card(self, &own, stopped)),
            Some(section(t!("account.title"), card(self.account(&stand, &visit, &own)))),
        ];
        let can_share = known.of_user().is_some_and(|seen| seen.account.can_share());
        let right = is_running.then(|| {
            let mut cards = rules::cards(self, true);
            cards.extend(can_share.then(|| self.what_links_play()));
            cards.extend(network::cards(self, &own));
            column(cards)
        });
        columns(COLUMN_MIN, column(left), right).on_arrive(Self::arrived)
    }

    /// The card of where the user stands.
    fn account(&self, stand: &Stand, visit: &Visit, own: &StorageState) -> Vec<View> {
        let mut rows = match stand {
            Stand::Out => {
                let start = button(t!("account.start")).primary().on_click(Self::sign_in);
                vec![setting(t!("addon.name"), start).hint(t!("account.invited")).one_line()]
            }
            Stand::Browser => {
                let again = button(t!("account.open_again")).on_click(Self::open_again);
                vec![message(t!("account.in_browser")).tone(Tone::Accent).fix(again)]
            }
            Stand::Unread if visit.trouble.is_empty() => vec![message(t!("account.unread"))],
            Stand::Unread => Vec::new(),
            Stand::NoPlan => {
                let open = account_page(button(t!("account.open_page")).primary());
                vec![setting(t!("account.plan"), open).hint(t!("account.no_plan")).one_line()]
            }
            Stand::Ended(until) => {
                let open = account_page(button(t!("account.open_page")));
                vec![message(ended(*until)).tone(Tone::Warning).fix(open)]
            }
            Stand::Running { payment_failed, used, limit } => {
                space((*used, *limit), visit.shortage, *payment_failed)
            }
        };
        rows.extend(missing(visit, own));
        rows.extend(visit.note.iter().map(|note| message(note.text()).tone(Tone::Warning)));
        if !visit.trouble.is_empty() {
            let words = t!("account.no_answer", trouble = &visit.trouble);
            rows.push(message(words).tone(Tone::Warning));
        }
        if !matches!(stand, Stand::Out | Stand::Browser) {
            rows.extend(self.who(visit));
        }
        rows
    }

    /// Who is signed in, the way to the account's page, and out.
    fn who(&self, visit: &Visit) -> Vec<View> {
        if let Some(only) = visit.leaving {
            let buttons = row((
                button(t!("account.stay")).on_click(Self::stay),
                button(t!("account.sign_out")).on_click(Self::leave),
            ));
            return vec![
                message(t!("account.leaving", only)).tone(Tone::Warning),
                setting(t!("account.sign_out_ask"), buttons).one_line(),
            ];
        }
        let email = self.known.read(|known| Some(known.of_user()?.account.email.clone()));
        let label =
            if email.is_some() { t!("account.signed_in_as") } else { t!("account.signed_in") };
        let buttons = row((
            email.is_some().then(|| account_page(button(t!("account.open")))),
            button(t!("account.sign_out")).on_click(Self::sign_out),
        ));
        vec![setting(label, buttons).hint(email.unwrap_or_default()).one_line()]
    }

    /// What a link plays.
    fn what_links_play(&self) -> View {
        let picked = self.sharing.read(|sharing| sharing.quality);
        let at = QUALITIES.iter().position(|quality| *quality == picked).unwrap_or(0);
        let list = select(QUALITIES.map(name_of), at).named(t!("link.quality")).on_change(
            |own: &Self, at: usize| {
                if let Some(quality) = QUALITIES.get(at) {
                    own.sharing.update(|sharing| sharing.quality = *quality);
                }
            },
        );
        let row = setting(t!("link.quality"), list).one_line();
        section(t!("link.title"), card((row, message(plays(picked)))))
    }

    /// The space, for the quick settings.
    pub(crate) fn room(&self) -> Option<View> {
        let (known, visit) = (self.known.get(), self.visit.get());
        let Stand::Running { used, limit, .. } = Stand::of(&known, &visit) else { return None };
        Some(column((progress(share(used, limit)), small(used_of((used, limit))).number())))
    }
}

/// `button`, which opens the account's page.
fn account_page(button: View) -> View {
    button.on_click(Cloud::open_account)
}

/// The clips in the cloud that this library does not have (module doc).
fn missing(visit: &Visit, own: &StorageState) -> Vec<View> {
    let add = |is_busy: bool| {
        let button = button(t!("restore.add")).icon(Icon::PLUS).busy(is_busy);
        let button = button.on_click(Cloud::add_clips);
        if is_busy { button.disabled("") } else { button }
    };
    let coming = own.bringing.filter(|far| far.total > 0);
    if coming.is_some() || visit.is_searching {
        let far = coming.map_or_else(
            || t!("restore.searching").to_owned(),
            |far| t!("restore.progress", done = far.done, total = far.total),
        );
        let part = coming.map(|own| share(own.done.into(), own.total.into()));
        let button = visit.is_searching.then(|| add(true));
        return vec![
            setting(t!("restore.title"), button).hint(&far).one_line(),
            progress(part).named(far),
        ];
    }
    let brought = own.brought.clone().unwrap_or_default();
    let mut rows = Vec::new();
    if visit.has_added && brought.because.is_empty() {
        rows.push(message(t!("restore.added", count = brought.clips)).tone(Tone::Good));
    }
    if own.missing > 0 {
        let title = t!("restore.missing", count = own.missing);
        rows.push(setting(title, add(false)).hint(t!("restore.missing_hint")).one_line());
        if !brought.because.is_empty() {
            let words = t!("restore.not_added", why = &brought.because);
            rows.push(message(words).tone(Tone::Warning));
        }
    }
    rows
}

/// The used space as a line and a bar, and what is wrong with it or the plan.
fn space(space: (u64, u64), shortage: Option<Shortage>, payment_failed: bool) -> Vec<View> {
    let words = used_of(space);
    let change = account_page(button(t!("space.change_plan")));
    let tone = match shortage {
        Some(own) if !own.is_held => Tone::Bad,
        _ if is_almost_full(space) => Tone::Warning,
        _ => Tone::Accent,
    };
    let mut rows = vec![
        setting(t!("space.title"), change).hint(&words).one_line(),
        level(share(space.0, space.1)).tone(tone).named(words),
    ];
    rows.extend(trouble(shortage, space, payment_failed));
    rows
}

/// What is wrong with the space or the plan, and the button that helps; the first that holds.
fn trouble(shortage: Option<Shortage>, space: (u64, u64), payment_failed: bool) -> Option<View> {
    let more = || account_page(button(t!("space.more")));
    match shortage {
        Some(own) if own.is_held => Some(message(t!("space.held")).tone(Tone::Warning)),
        Some(_) => Some(message(t!("space.full")).tone(Tone::Bad).fix(more())),
        None if payment_failed => {
            let check = account_page(button(t!("payment.check")));
            Some(message(t!("payment.failed")).tone(Tone::Warning).fix(check))
        }
        None if is_almost_full(space) => {
            let words = t!("space.almost_full", used = used_of(space));
            Some(message(words).tone(Tone::Warning).fix(more()))
        }
        None => None,
    }
}

/// The used space ("120 GB of 250 GB used").
fn used_of((used, limit): (u64, u64)) -> String {
    t!("space.used", used = size(used), limit = size(limit))
}

#[expect(clippy::cast_precision_loss, reason = "a share of a bar of some hundred pixels")]
fn share(part: u64, whole: u64) -> f32 {
    (part as f32 / whole.max(1) as f32).clamp(0.0, 1.0)
}

/// Whether nine tenths of the space are used.
fn is_almost_full((used, limit): (u64, u64)) -> bool {
    u128::from(used) * 10 >= u128::from(limit) * 9
}

/// What an ended plan means for the clips.
fn ended(until: Option<Time>) -> String {
    match until {
        Some(until) if until <= app::now() => t!("ended.deleting").to_owned(),
        Some(until) => t!("ended.until", until = date(until)),
        None => t!("ended.none_left").to_owned(),
    }
}

/// A day and its clock time as the user's language writes them (`2027-01-18 12:00`).
fn date(at: Time) -> String {
    let (year, month, day) = at.day().date();
    let two = |part: u8| format!("{part:02}");
    t!("date", year = format!("{year:04}"), month = two(month), day = two(day), clock = at.clock())
}

/// A size as plans count it ("7.4 GB", "120 GB", "1 TB"). It is rounded down, so a storage that
/// still has room never reads as used up.
fn size(bytes: u64) -> String {
    let tenths = u32::try_from(bytes / (GB / 10)).unwrap_or(u32::MAX);
    let one = |tenths: u32| backspin::words::decimal(f64::from(tenths) / 10.0, 1);
    match tenths {
        0 => "0 GB".to_owned(),
        1..100 if !tenths.is_multiple_of(10) => format!("{} GB", one(tenths)),
        1..10_000 => format!("{} GB", tenths / 10),
        _ if tenths % 10_000 < 1_000 => format!("{} TB", tenths / 10_000),
        _ => format!("{} TB", one(tenths / 1_000)),
    }
}

/// `quality` in lists: the clip as recorded, or a smaller copy by one of the app's templates.
pub fn name_of(quality: Quality) -> &'static str {
    match quality {
        Quality::Original => t!("quality.original"),
        Quality::High => t!("quality.high"),
        Quality::Balanced => t!("quality.balanced"),
        Quality::Small => t!("quality.small"),
    }
}

/// What a link of `quality` plays.
fn plays(quality: Quality) -> &'static str {
    match quality {
        Quality::Original => t!("plays.original"),
        Quality::High => t!("plays.high"),
        Quality::Balanced => t!("plays.balanced"),
        Quality::Small => t!("plays.small"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_as_plans_name_them() {
        assert_eq!(used_of((120 * GB, 250 * GB)), "120 GB of 250 GB used");
        assert_eq!(used_of((0, 1000 * GB)), "0 GB of 1 TB used");
        assert_eq!(size(7_450_000_000), "7.4 GB");
        assert_eq!(size(1_500 * GB), "1.5 TB");
        assert_eq!(size(249_999_999_999), "249 GB", "never full before it is");
        assert!(is_almost_full((225 * GB, 250 * GB)) && !is_almost_full((224 * GB, 250 * GB)));
    }
}
