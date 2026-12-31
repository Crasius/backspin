//! Which clips leave this PC by themselves, and what happens to the video once its copy is proven:
//!
//! - **What goes** ([`RulesCard`]; the add-on names it): the age a clip reaches before it goes (a
//!   count of days, weeks or months) and the kinds: auto clips, the user's own clips and edits, long
//!   recordings. A line under them says that the recorded input goes along with a clip.
//! - **After the copy** ([`AfterUploadCard`]; the add-on names it): keep the video on this PC (the
//!   default) or remove it once the copy is proven. Picking Remove first says what it does, with the
//!   add-on's confirmation and "Keep" under it; only the confirmation sets it.

use backspin::prelude::*;
use backspin::storage::{Age, AgeUnit};

use crate::{Chosen, Words};

/// The age a count may say; each unit has its own most ([`AgeUnit::most`]).
const AGE: std::ops::RangeInclusive<f64> = 1.0..=3650.0;

/// The places of "Keep on this PC" and "Remove from this PC" in their list.
const KEEP: usize = 0;
const REMOVE: usize = 1;

/// Which clips go, and at what age (module doc).
#[component]
pub struct RulesCard {
    chosen: Binding<Chosen>,
    words: Words,
}

impl Component for RulesCard {
    fn view(&self) -> View {
        let rules = self.chosen.read(|chosen| chosen.rules.clone());
        let auto_clips = switch(rules.auto_clips).on_change(Self::send_auto_clips);
        let own_clips = switch(rules.own_clips).on_change(Self::send_own_clips);
        let recordings = switch(rules.recordings).on_change(Self::send_recordings);
        let rows = (
            setting(self.words.age_label, age_controls(rules.after)).one_line(),
            setting(t!("rules.auto_clips"), auto_clips).one_line(),
            setting(t!("rules.own_clips"), own_clips).one_line(),
            setting(t!("rules.recordings"), recordings).one_line(),
            message(t!("rules.input_too")),
        );
        section(self.words.rules_title, card(rows))
    }
}

impl RulesCard {
    fn send_auto_clips(&self, is_on: bool) {
        self.chosen.update(|chosen| chosen.rules.auto_clips = is_on);
    }

    fn send_own_clips(&self, is_on: bool) {
        self.chosen.update(|chosen| chosen.rules.own_clips = is_on);
    }

    fn send_recordings(&self, is_on: bool) {
        self.chosen.update(|chosen| chosen.rules.recordings = is_on);
    }

    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "within `AGE`")]
    fn set_age_count(&self, count: f64) {
        self.chosen.update(|chosen| {
            let age = &mut chosen.rules.after;
            age.count = (count as u32).clamp(1, age.unit.most());
        });
    }

    fn pick_age_unit(&self, choice: usize) {
        self.chosen.update(|chosen| {
            let age = &mut chosen.rules.after;
            age.unit = AgeUnit::ALL.get(choice).copied().unwrap_or_default();
            age.count = age.count.min(age.unit.most());
        });
    }
}

fn age_controls(age: Age) -> View {
    let units = [t!("age.days"), t!("age.weeks"), t!("age.months")];
    let chosen_unit = AgeUnit::ALL.iter().position(|unit| *unit == age.unit);
    row((
        number(&f64::from(age.count), AGE)
            .named(t!("rules.age"))
            .signs(t!("rules.younger"), t!("rules.older"))
            .on_change(RulesCard::set_age_count),
        select(units, chosen_unit).named(t!("rules.unit")).on_change(RulesCard::pick_age_unit),
    ))
}

/// What happens to the video on this PC once its copy is proven (module doc).
#[component]
pub struct AfterUploadCard {
    chosen: Binding<Chosen>,
    words: Words,
    /// The user picked "Remove" and reads what it does.
    is_asking: State<bool>,
}

impl Component for AfterUploadCard {
    fn view(&self) -> View {
        let words = &self.words;
        let is_asking = self.is_asking.get();
        let removes_videos = self.chosen.read(|chosen| chosen.rules.frees_space);

        let choices = [t!("rules.keep"), t!("rules.remove")];
        let choice = if removes_videos || is_asking { REMOVE } else { KEEP };
        let video_list =
            select(choices, choice).named(t!("rules.video")).on_change(Self::pick_keep_or_remove);

        let explanation = if removes_videos {
            vec![message(words.remove_explained)]
        } else if is_asking {
            remove_question(words)
        } else {
            vec![message(words.keep_explained)]
        };
        let video_row = setting(t!("rules.video"), video_list).one_line();
        section(words.after_upload_title, card((video_row, explanation)))
    }
}

impl AfterUploadCard {
    fn pick_keep_or_remove(&self, choice: usize) {
        self.is_asking.set(choice == REMOVE);
        if choice == KEEP {
            self.chosen.update(|chosen| chosen.rules.frees_space = false);
        }
    }

    fn close_question(&self) {
        self.is_asking.set(false);
    }

    fn confirm_remove(&self) {
        self.is_asking.set(false);
        self.chosen.update(|chosen| chosen.rules.frees_space = true);
    }
}

fn remove_question(words: &Words) -> Vec<View> {
    let answers = row((
        button(t!("rules.keep_after_all")).on_click(AfterUploadCard::close_question),
        button(words.remove_confirm).danger().on_click(AfterUploadCard::confirm_remove),
    ));
    vec![
        message(words.remove_explained).tone(Tone::Warning),
        setting(words.remove_question, answers).one_line(),
    ]
}
