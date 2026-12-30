//! The desk's part for public links (`super`, The files of public links): the threads that make
//! their files, delete those no link plays any more and say which clips they are of.

use std::sync::{Arc, Mutex, PoisonError};

use backspin_contract::answer;
use backspin_contract::op::FaultKind;
use backspin_contract::storage::Quality;
use bsp_cloud::CloudCopy;
use bsp_model::ids::ClipId;
use bsp_model::time::TimeSpan;
use bsp_store::library::{self, ClipEntry};

use super::super::links::{Maker, Steps};
use super::super::{Answer, Asked, fault};
use super::{Mail, PlaceDesk, give};
use crate::copies::hands::{Hands, Told};
use crate::copies::{Desk as _, sends};

/// How long after a file of a link stayed it is tried again by itself (our own).
const CLEAR_AGAIN: TimeSpan = TimeSpan::from_secs(900);

#[expect(clippy::multiple_inherent_impl, reason = "the desk's part for public links")]
impl PlaceDesk {
    /// Makes the files of a link to `clip` for `asker`, who hears of them.
    pub(super) fn publish(&mut self, clip: ClipId, quality: Quality, asker: Asked) {
        let Asked { told, stop, answer } = asker;
        let Some(site) = self.links.site.clone() else {
            return answer(Err(fault(FaultKind::Busy, "The storage starts")));
        };
        self.links.making.retain(|own| own.strong_count() > 0);
        self.links.making.push(Arc::downgrade(&stop));
        let (way, account, post) = (self.way.clone(), self.target_id(), self.post.clone());
        let files = Arc::clone(&self.links.files);
        let (exporter, film_strip) = (Arc::clone(&self.links.exporter), self.links.film_strip);
        let layers = Arc::clone(&self.links.layers);
        // In a box both ends can reach: a thread that does not start leaves it with the answer.
        let answer = Arc::new(Mutex::new(Some(answer)));
        let reply = Arc::clone(&answer);
        let work = move || {
            if let Err(error) = crate::threads::lower_thread_priority() {
                tracing::debug!("A link's thread keeps normal priority: {error}");
            }
            // A courtesy to a game that runs now, as for a clip that comes back.
            site.facts.threads.place_current();
            let steps = Arc::new(Steps::new(told));
            let hears = Arc::clone(&steps);
            let told: Told = Arc::new(move |done, total| hears.on(done, total));
            let send = |clip, hears| sends::send(&post, (clip, hears), &stop);
            let hands = Hands { site: &site, send: &send, stop: &stop, told: &told };
            let maker = Maker {
                way: &way,
                paths: &site.paths,
                exporter: exporter.as_ref(),
                film_strip,
                layers: &layers,
                files: &files,
                account: &account,
                hands: &hands,
                steps: &steps,
            };
            let made = maker.make(clip, quality);
            // What a failure left is due now.
            post.own(Mail::LinksChanged);
            let made = made.map(|published| answer::PUBLISHED.write(&published));
            give(&reply, made.map_err(|why| fault(FaultKind::Failed, why.said())));
        };
        match std::thread::Builder::new().name("storage-link".to_owned()).spawn(work) {
            Ok(thread) => {
                let mut threads = self.links.threads.lock().unwrap_or_else(PoisonError::into_inner);
                threads.retain(|own| !own.is_finished());
                threads.push(thread);
            }
            Err(error) => give(&answer, Err(fault(FaultKind::Failed, error.to_string()))),
        }
    }

    /// Deletes the files no link plays any more, once the place is open. Those that stayed are tried
    /// again after [`CLEAR_AGAIN`], or with the next ones.
    pub(super) fn clear_links(&mut self) {
        let account = self.target_id();
        let is_early = self.links.again.is_some_and(|again| self.clock.now() < again);
        if self.links.is_clearing || is_early || self.closed().is_some() {
            return;
        }
        self.links.again = None;
        if !self.links.files.has_due(&account) {
            return;
        }
        let Ok(target) = self.way.target() else { return };
        let (files, post) = (Arc::clone(&self.links.files), self.post.clone());
        let alive = self.way.alive.clone();
        let clear = move || {
            files.clear(&account, target.as_ref());
            post.own(Mail::LinksCleared);
            drop(alive);
        };
        match std::thread::Builder::new().name("storage-links".to_owned()).spawn(clear) {
            Ok(_runs) => self.links.is_clearing = true,
            Err(error) => {
                tracing::warn!("The files of links that ended stay for now: {error}");
                self.links.again = Some(self.clock.now() + CLEAR_AGAIN);
            }
        }
    }

    /// A round of [`Self::clear_links`] ended.
    pub(super) fn cleared_links(&mut self) {
        self.links.is_clearing = false;
        // Those that became due meanwhile wait with the ones that stayed, but for `is_more_due`.
        let is_more = std::mem::take(&mut self.links.is_more_due);
        if !is_more && self.links.files.has_due(&self.target_id()) {
            self.links.again = Some(self.clock.now() + CLEAR_AGAIN);
        }
    }

    /// Files of links became due: they go now, with those that stayed.
    pub(super) fn links_are_due(&mut self) {
        self.links.again = None;
        self.links.is_more_due = self.links.is_clearing;
    }

    /// The clips of this library whose copies `objects` are, for `answer`.
    pub(super) fn clips_of(&self, objects: Vec<String>, answer: Answer) {
        let (id, account) = (self.way.id.clone(), self.target_id());
        let Some(site) = self.links.site.clone() else {
            return answer(Err(fault(FaultKind::Busy, "The storage starts")));
        };
        let answer = Arc::new(Mutex::new(Some(answer)));
        let reply = Arc::clone(&answer);
        let work = move || {
            let scan = library::scan(site.library.now());
            let own = |entry: &ClipEntry| {
                let copy = CloudCopy::on_addon(&entry.sidecar, id.as_str(), &account)?;
                let clip = backspin_contract::clip::ClipId(entry.id.as_u128());
                objects.contains(&copy.object).then_some((copy.object, clip))
            };
            let all = scan.entries.iter().chain(&scan.remote_only);
            let found: Vec<_> = all.filter_map(own).collect();
            give(&reply, Ok(answer::CLIPS_OF.write(&found)));
        };
        let spawned = std::thread::Builder::new().name("storage-links".to_owned()).spawn(work);
        if let Err(error) = spawned {
            give(&answer, Err(fault(FaultKind::Failed, error.to_string())));
        }
    }
}
