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
use backspin::storage::{self, Bringing, Line, Quality, StorageState};
use backspin::words::decimal;
use kit_storage::{
    AfterUploadCard, COLUMN_MIN, HoursCard, NetworkCard, RulesCard, UploadsCard, Words,
};

use crate::account::{AccountState, Shortage, Stand, UsedSpace};
use crate::{Cloud, Sharing};

/// A gigabyte as plans count it.
const GB: u64 = 1_000_000_000;
/// What a link plays, in the order of the list.
pub const QUALITIES: [Quality; 4] =
    [Quality::Original, Quality::High, Quality::Balanced, Quality::Small];

impl Cloud {
    pub(crate) fn settings_page(&self) -> View {
        let (known, state) = (self.known.get(), self.state.get());
        let stand = Stand::of(&known, &state);
        let is_running = matches!(stand, Stand::Running { .. });
        let can_share = known.of_user().is_some_and(|seen| seen.account.can_share());

        let stopped = state.shortage.map(|_| t!("uploads.no_space"));
        let left = column((
            is_running.then(|| UploadsCard::new(words()).stopped(stopped)),
            section(t!("account.title"), card(self.account_rows(&stand, &state))),
        ));
        let right = is_running.then(|| {
            column((
                RulesCard::new(&self.chosen, words()),
                AfterUploadCard::new(&self.chosen, words()),
                can_share.then(|| LinksCard::new(&self.sharing)),
                NetworkCard::new(&self.chosen, words()),
                HoursCard::new(&self.chosen),
            ))
        });
        columns(COLUMN_MIN, left, right).on_arrive(Self::page_opened).on_return(Self::came_back)
    }

    /// The rows of where the user stands.
    fn account_rows(&self, stand: &Stand, state: &AccountState) -> Vec<View> {
        let mut rows = stand_rows(stand, state);
        rows.extend(missing_clips_rows(state, &storage::state()));
        if let Some(note) = &state.note {
            rows.push(message(note.text()).tone(Tone::Warning));
        }
        if !state.trouble.is_empty() {
            let words = t!("account.no_answer", trouble = &state.trouble);
            rows.push(message(words).tone(Tone::Warning));
        }
        if !matches!(stand, Stand::SignedOut | Stand::InBrowser) {
            rows.extend(match state.sign_out_question {
                Some(clips_only_there) => sign_out_question_rows(clips_only_there),
                None => vec![self.signed_in_row()],
            });
        }
        rows
    }

    /// Who is signed in, the way to the account's page, and out.
    fn signed_in_row(&self) -> View {
        let email = self.known.read(|known| Some(known.of_user()?.account.email.clone()));
        let label =
            if email.is_some() { t!("account.signed_in_as") } else { t!("account.signed_in") };
        let buttons = row((
            email.is_some().then(|| account_page_button(t!("account.open"))),
            button(t!("account.sign_out")).on_click(Self::sign_out),
        ));
        setting(label, buttons).hint(email.unwrap_or_default()).one_line()
    }
}

fn words() -> Words {
    Words {
        uploads_title: t!("uploads.title"),
        uploads_switch: t!("uploads.switch"),
        stored_clips: t!("uploads.stored"),
        // Signed out, the page has no such card.
        no_place_yet: "",
        is_copy: false,
        rules_title: t!("rules.what"),
        age_label: t!("rules.age"),
        after_upload_title: t!("rules.after"),
        keep_explained: t!("rules.kept"),
        remove_explained: t!("rules.remove_explained"),
        remove_question: t!("rules.question"),
        remove_confirm: t!("rules.confirm"),
        tested_speed_hint: t!("speed.line").to_owned(),
        typed_speed_hint: t!("speed.typed", free = Line::FREE),
        to_place: t!("speed.to"),
        at_place: t!("speed.at"),
    }
}

/// What the user can do where they stand.
fn stand_rows(stand: &Stand, state: &AccountState) -> Vec<View> {
    match *stand {
        Stand::SignedOut => {
            let start_button = button(t!("account.start")).primary().on_click(Cloud::sign_in);
            vec![setting(t!("addon.name"), start_button).hint(t!("account.start_hint")).one_line()]
        }
        Stand::InBrowser => {
            let again_button = button(t!("account.open_again")).on_click(Cloud::open_again);
            vec![message(t!("account.in_browser")).tone(Tone::Accent).fix(again_button)]
        }
        Stand::Unread if state.trouble.is_empty() => vec![message(t!("account.unread"))],
        Stand::Unread => Vec::new(),
        Stand::NoPlan => {
            let open_button = account_page_button(t!("account.open_page")).primary();
            vec![setting(t!("account.plan"), open_button).hint(t!("account.no_plan")).one_line()]
        }
        Stand::Ended { deleted_at } => {
            let open_button = account_page_button(t!("account.open_page"));
            vec![message(plan_ended_words(deleted_at)).tone(Tone::Warning).fix(open_button)]
        }
        Stand::Running { has_payment_failed, space } => {
            let mut rows = space_rows(space, state.shortage);
            rows.extend(what_is_wrong(space, state.shortage, has_payment_failed));
            rows
        }
    }
}

fn account_page_button(label: &str) -> View {
    button(label).on_click(Cloud::open_account_page)
}

fn sign_out_question_rows(clips_only_there: u32) -> Vec<View> {
    let buttons = row((
        button(t!("account.stay")).on_click(Cloud::stay_signed_in),
        button(t!("account.sign_out")).on_click(Cloud::sign_out_now),
    ));
    vec![
        message(t!("account.leaving", only = clips_only_there)).tone(Tone::Warning),
        setting(t!("account.sign_out_ask"), buttons).one_line(),
    ]
}

/// The clips in the cloud that this library does not have (module doc).
fn missing_clips_rows(state: &AccountState, storage_state: &StorageState) -> Vec<View> {
    let bringing = storage_state.bringing.filter(|bringing| bringing.total > 0);
    if bringing.is_some() || state.is_adding_clips {
        return coming_clips_rows(bringing, state.is_adding_clips);
    }
    let brought = storage_state.brought.clone().unwrap_or_default();
    let mut rows = Vec::new();
    if state.has_added_clips && brought.because.is_empty() {
        rows.push(message(t!("restore.added", count = brought.clips)).tone(Tone::Good));
    }
    if storage_state.missing > 0 {
        let title = t!("restore.missing", count = storage_state.missing);
        rows.push(setting(title, add_clips_button()).hint(t!("restore.missing_hint")).one_line());
        if !brought.because.is_empty() {
            let words = t!("restore.not_added", why = &brought.because);
            rows.push(message(words).tone(Tone::Warning));
        }
    }
    rows
}

/// How far the clips are on their way into the library; `None` while they are still looked for.
fn coming_clips_rows(bringing: Option<Bringing>, was_asked_here: bool) -> Vec<View> {
    let words = match bringing {
        Some(Bringing { done, total }) => t!("restore.progress", done, total),
        None => t!("restore.searching").to_owned(),
    };
    let part = bringing.map(|bringing| share(bringing.done.into(), bringing.total.into()));
    let busy_button = was_asked_here.then(|| add_clips_button().busy(true).disabled(""));
    vec![
        setting(t!("restore.title"), busy_button).hint(&words).one_line(),
        progress(part).named(words),
    ]
}

fn add_clips_button() -> View {
    button(t!("restore.add")).icon(Icon::PLUS).on_click(Cloud::add_clips)
}

/// The used space as a line and a bar.
fn space_rows(space: UsedSpace, shortage: Option<Shortage>) -> Vec<View> {
    let words = used_words(space);
    let tone = match shortage {
        Some(shortage) if !shortage.is_held => Tone::Bad,
        _ if space.is_almost_full() => Tone::Warning,
        _ => Tone::Accent,
    };
    let change_button = account_page_button(t!("space.change_plan"));
    vec![
        setting(t!("space.title"), change_button).hint(&words).one_line(),
        level(share(space.used, space.limit)).tone(tone).named(words),
    ]
}

/// What is wrong with the space or the plan, and the button that helps; the first that holds.
fn what_is_wrong(
    space: UsedSpace,
    shortage: Option<Shortage>,
    has_payment_failed: bool,
) -> Option<View> {
    let more_space_button = || account_page_button(t!("space.more"));
    match shortage {
        Some(shortage) if shortage.is_held => Some(message(t!("space.held")).tone(Tone::Warning)),
        Some(_) => Some(message(t!("space.full")).tone(Tone::Bad).fix(more_space_button())),
        None if has_payment_failed => {
            let check_button = account_page_button(t!("payment.check"));
            Some(message(t!("payment.failed")).tone(Tone::Warning).fix(check_button))
        }
        None if space.is_almost_full() => {
            let words = t!("space.almost_full", used = used_words(space));
            Some(message(words).tone(Tone::Warning).fix(more_space_button()))
        }
        None => None,
    }
}

/// What a link plays unless the user picks another quality.
#[component]
struct LinksCard {
    sharing: Binding<Sharing>,
}

impl Component for LinksCard {
    fn view(&self) -> View {
        let picked = self.sharing.read(|sharing| sharing.quality);
        let index = QUALITIES.iter().position(|quality| *quality == picked).unwrap_or(0);
        let quality_list = select(QUALITIES.map(quality_name), index)
            .named(t!("link.quality"))
            .on_change(Self::pick_quality);
        let quality_row = setting(t!("link.quality"), quality_list).one_line();
        section(t!("link.title"), card((quality_row, message(what_plays(picked)))))
    }
}

impl LinksCard {
    fn pick_quality(&self, index: usize) {
        if let Some(quality) = QUALITIES.get(index) {
            self.sharing.update(|sharing| sharing.quality = *quality);
        }
    }
}

/// The used space ("120 GB of 250 GB used").
fn used_words(space: UsedSpace) -> String {
    t!("space.used", used = size(space.used), limit = size(space.limit))
}

#[expect(clippy::cast_precision_loss, reason = "a share of a bar of some hundred pixels")]
fn share(part: u64, whole: u64) -> f32 {
    (part as f32 / whole.max(1) as f32).clamp(0.0, 1.0)
}

/// What an ended plan means for the clips.
fn plan_ended_words(deleted_at: Option<Time>) -> String {
    match deleted_at {
        Some(deleted_at) if deleted_at <= app::now() => t!("ended.deleting").to_owned(),
        Some(deleted_at) => t!("ended.until", until = day_and_time(deleted_at)),
        None => t!("ended.none_left").to_owned(),
    }
}

/// A day and its clock time as the user's language writes them (`2027-01-18 12:00`).
fn day_and_time(time: Time) -> String {
    let (year, month, day) = time.day().date();
    let (year, month, day) = (format!("{year:04}"), format!("{month:02}"), format!("{day:02}"));
    t!("date", year, month, day, clock = time.clock())
}

/// A size as plans count it ("7.4 GB", "120 GB", "1 TB"). It is rounded down, so a storage that
/// still has room never reads as used up.
fn size(bytes: u64) -> String {
    let tenths = u32::try_from(bytes / (GB / 10)).unwrap_or(u32::MAX);
    let with_decimal = |tenths: u32| decimal(f64::from(tenths) / 10.0, 1);
    match tenths {
        0 => "0 GB".to_owned(),
        1..100 if !tenths.is_multiple_of(10) => format!("{} GB", with_decimal(tenths)),
        1..10_000 => format!("{} GB", tenths / 10),
        _ if tenths % 10_000 < 1_000 => format!("{} TB", tenths / 10_000),
        _ => format!("{} TB", with_decimal(tenths / 1_000)),
    }
}

/// `quality` in lists: the clip as recorded, or a smaller copy by one of the app's templates.
pub fn quality_name(quality: Quality) -> &'static str {
    match quality {
        Quality::Original => t!("quality.original"),
        Quality::High => t!("quality.high"),
        Quality::Balanced => t!("quality.balanced"),
        Quality::Small => t!("quality.small"),
    }
}

/// What a link of `quality` plays.
fn what_plays(quality: Quality) -> &'static str {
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
        let space = |used: u64, limit: u64| UsedSpace { used: used * GB, limit: limit * GB };
        assert_eq!(used_words(space(120, 250)), "120 GB of 250 GB used");
        assert_eq!(used_words(space(0, 1000)), "0 GB of 1 TB used");
        assert_eq!(size(7_450_000_000), "7.4 GB");
        assert_eq!(size(1_500 * GB), "1.5 TB");
        assert_eq!(size(249_999_999_999), "249 GB", "never full before it is");
        assert!(space(225, 250).is_almost_full() && !space(224, 250).is_almost_full());
    }
}
