//! A word between two PCs about a copy that is about to go ([`Transfer::says_it_goes`],
//! [`Transfer::is_going`]).
//!
//! Two PCs may know the same clip at X and at Y. One moves it from X to Y, the other one back, and each
//! deletes the copy it leaves. Each asks the other place first, both hear that the copy is there, and
//! both copies go. So whoever deletes a copy on the word of one that was there already
//! 1. says so at the place it leaves: a small file beside the video, `<name>.leaving`;
//! 2. looks for such a word at the other place, and only then asks for the copy there;
//! 3. deletes, and takes its word back.
//!
//! Both write before they look, and a place shows what was written to it. So one of the two at least
//! finds the other's word and deletes nothing.
//!
//! A word says when it was written and by which PC. One that is older than [`FOR`] was left by a program
//! that ended; one that goes on writes a new one. A PC's own words stop nobody there: its programs have
//! a clip one at a time.
//! A target that names its objects by itself has no place for a word: there two PCs that ask in the same
//! moment stay possible. That is the time of one question.

use bsp_i18n::text;
use bsp_model::time::TimeSpan;

use super::small::{Place, Small};
use super::{Transfer, TransferError};
use crate::CloudCopy;
use crate::target::{Problem, Recorded, read_whole, there};

const LEAVING: &str = "leaving";
/// How long a word holds (our own): far longer than a delete takes, and the clocks of two PCs differ
/// by less.
const FOR: TimeSpan = TimeSpan::from_secs(86_400);
/// The longest there is: a time and a name.
const LONGEST: u64 = 100;

impl Transfer<'_> {
    /// Says beside `copy` that it is about to go (module doc), by this PC, which is called `name`; the
    /// word, for [`Self::takes_back`]. `None` where there is no place for one.
    pub fn says_it_goes(
        &self,
        copy: &CloudCopy,
        name: &str,
    ) -> Result<Option<Recorded>, TransferError> {
        let Some(object) = self.word_beside(copy) else { return Ok(None) };
        let mut backoff = self.backoff();
        // One of an earlier try, or of another PC that moves it the same way.
        let before =
            self.attempt_on_lane(&mut backoff, text!("call.ask"), || there(self.target, &object))?;
        if let Some(stat) = before {
            self.takes_back(&Recorded { object: object.clone(), stat })?;
        }
        let word = format!("{} {name}", self.pace.clock.wall_now().as_unix_millis());
        let sent = Small(self).bytes(word.into_bytes(), Place::Name(&object, None), false)?;
        Ok(Some(sent.own))
    }

    /// Whether another PC than the one called `name` says that `copy` is about to go.
    pub fn is_going(&self, copy: &CloudCopy, name: &str) -> Result<bool, TransferError> {
        let Some(object) = self.word_beside(copy) else { return Ok(false) };
        let mut backoff = self.backoff();
        let word = self.attempt_on_lane(&mut backoff, text!("call.ask"), || {
            read_whole(self.target, &object, LONGEST)
        })?;
        let word = word.and_then(|word| String::from_utf8(word).ok());
        let Some((when, who)) = word.as_deref().and_then(|word| word.split_once(' ')) else {
            return Ok(false);
        };
        let age = self.pace.clock.wall_now().as_unix_millis();
        let age = when.parse::<i64>().map_or(i64::MAX, |when| age.saturating_sub(when));
        Ok(who != name && age < FOR.as_millis())
    }

    /// Deletes a word that was said.
    pub fn takes_back(&self, word: &Recorded) -> Result<(), TransferError> {
        self.attempt_on_lane(&mut self.backoff(), text!("call.delete"), || {
            match self.target.delete(word) {
                Err(error) if matches!(error.problem, Problem::Missing | Problem::Replaced) => {
                    Ok(())
                }
                gone => gone,
            }
        })
    }

    fn word_beside(&self, copy: &CloudCopy) -> Option<String> {
        copy.sibling(LEAVING).filter(|_| !self.target.names_objects())
    }
}

#[cfg(test)]
#[path = "leaving_tests.rs"]
mod tests;
