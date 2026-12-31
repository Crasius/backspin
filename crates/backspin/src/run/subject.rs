//! What a view is about, kept as the host tells it: clips that come ahead of a long list, and
//! those of it that are different by now (`ToAddon::Ahead`, `ToAddon::Update`).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use backspin_contract::clip::{Clip, ClipId};
use backspin_contract::place::Subject;

fn clips_of(subject: &mut Subject) -> Option<&mut Vec<Clip>> {
    match subject {
        Subject::Clips(clips) | Subject::Library { clips, .. } => Some(clips),
        Subject::Whether(about) => clips_of(about),
        _ => None,
    }
}

/// Whether both are the same thing, however much of it changed.
pub(crate) fn is_about_the_same(before: &Subject, now: &Subject) -> bool {
    match (before, now) {
        (Subject::Clip(before), Subject::Clip(now)) => before.id == now.id,
        (Subject::Clips(before), Subject::Clips(now)) => {
            before.iter().map(|clip| clip.id).eq(now.iter().map(|clip| clip.id))
        }
        (Subject::Wall(_), Subject::Wall(_)) => true,
        (Subject::Whether(before), Subject::Whether(now)) => is_about_the_same(before, now),
        _ => before == now,
    }
}

/// `subject` as far as [`is_about_the_same`] needs it, for whoever keeps it.
pub(crate) fn only_which(subject: &Rc<Subject>) -> Rc<Subject> {
    let which = |clip: &Clip| Clip { id: clip.id, ..Clip::default() };
    match &**subject {
        Subject::Clip(clip) => Rc::new(Subject::Clip(Box::new(which(clip)))),
        Subject::Clips(clips) => Rc::new(Subject::Clips(clips.iter().map(which).collect())),
        _ => Rc::clone(subject),
    }
}

/// Whether the user went from one clip to another.
pub(crate) fn is_another_clip(before: &Subject, now: &Subject) -> bool {
    matches!((before, now), (Subject::Clip(before), Subject::Clip(now)) if before.id != now.id)
}

/// Puts the clips that came ahead before those of the subject.
pub(crate) fn join(ahead: Vec<Clip>, subject: &mut Subject) {
    if let Some(clips) = clips_of(subject) {
        let last = std::mem::replace(clips, ahead);
        clips.extend(last);
    }
}

/// Puts `new` in the place of the clips of their ids, one the subject does not have where its time
/// puts it, and takes out those of `gone`.
pub(crate) fn update(subject: &mut Subject, new: Vec<Clip>, gone: &[ClipId]) {
    let Some(clips) = clips_of(subject) else { return };
    if !gone.is_empty() {
        let gone: BTreeSet<&ClipId> = gone.iter().collect();
        clips.retain(|clip| !gone.contains(&clip.id));
    }
    let mut new: BTreeMap<ClipId, Clip> = new.into_iter().map(|clip| (clip.id, clip)).collect();
    for own in clips.iter_mut() {
        if new.is_empty() {
            return;
        }
        if new.get(&own.id).is_some_and(|clip| clip.created == own.created)
            && let Some(clip) = new.remove(&own.id)
        {
            *own = clip;
        }
    }
    // What is left is new, or stands at another time by now.
    clips.retain(|own| !new.contains_key(&own.id));
    for clip in new.into_values() {
        let place = |own: &Clip| Reverse((own.created, own.id));
        let at = clips.partition_point(|own| place(own) < place(&clip));
        clips.insert(at, clip);
    }
}

#[cfg(test)]
mod tests {
    use backspin_contract::clip::Time;

    use super::*;

    fn clip(id: u128, title: &str) -> Clip {
        let created = Time(i64::try_from(id).unwrap_or_default());
        Clip { id: ClipId(id), created, title: title.to_owned(), ..Clip::default() }
    }

    #[test]
    fn a_change_leaves_a_list_as_if_it_had_come_whole() {
        let mut subject = Subject::Clips(vec![clip(5, "a"), clip(3, "b")]);
        join(vec![clip(9, "c"), clip(7, "d")], &mut subject);

        let later = Clip { created: Time(8), ..clip(5, "a") };
        let new = vec![clip(3, "other"), clip(6, "new"), clip(10, "newest"), later];
        update(&mut subject, new, &[ClipId(7)]);

        let Subject::Clips(clips) = subject else { return };
        let now: Vec<_> = clips.iter().map(|own| (own.id.0, own.title.as_str())).collect();
        assert_eq!(now, [(10, "newest"), (9, "c"), (5, "a"), (6, "new"), (3, "other")]);
    }
}
