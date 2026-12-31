//! What [`crate::clips::every`] holds: all clips, read once and then only where they changed.
//!
//! **Bound**: each clip once, from the first call on; nothing in an add-on that never asks.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use backspin_contract::clip::{Clip, ClipId};

use super::clips::{find, get};
use crate::run::{self, Source};

/// So many changed clips are read one by one; more are all of them again.
const MOST: usize = 64;

#[derive(Default)]
struct Every {
    clips: RefCell<Option<Rc<Vec<Clip>>>>,
    changed: RefCell<BTreeSet<ClipId>>,
}

/// These are different now, all of them when it names none.
pub(crate) fn changed(clips: &[ClipId]) {
    let Some(own) = run::injected::<Every>() else { return };
    let mut changed = own.changed.borrow_mut();
    changed.extend(clips);
    if clips.is_empty() || changed.len() > MOST {
        changed.clear();
        own.clips.take();
    }
}

pub(super) fn now() -> Rc<Vec<Clip>> {
    let own = run::injected::<Every>().unwrap_or_else(|| {
        let own = Rc::new(Every::default());
        run::keep_instance(Rc::clone(&own));
        own
    });
    run::reads(Source::Clips);
    let mut held = own.clips.borrow_mut();
    let clips = held.get_or_insert_with(|| Rc::new(find().all()));
    for id in own.changed.take() {
        let all = Rc::make_mut(clips);
        all.retain(|clip| clip.id != id);
        if let Some(clip) = get(id) {
            let at = all.partition_point(|own| (own.created, own.id) > (clip.created, clip.id));
            all.insert(at, clip);
        }
    }
    Rc::clone(clips)
}
