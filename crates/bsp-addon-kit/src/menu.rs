//! The answer to a clip menu's ask (`bsp_addon::message::action`, One ask per menu): the app
//! names every clip of the ask at once, the add-on judges them all on one thread and answers
//! with one offer per clip. [`answers`] cuts that answer into the `Actions` messages that carry
//! it, each well inside the pipe's frame (`bsp_ipc::frame`), so an ask of thousands of clips is
//! answered whole: one message as long as it fits, several under the ask's number beyond.
//!
//! An add-on finds the clips it is asked about with [`crate::library::entries`]: without a scan
//! for the clips its last library read listed, with one scan for the rest.

use bsp_addon::message::{ClipOffer, FromAddon};
use bsp_ipc::frame::{MAX_FRAME, encode};

/// The bytes of offers one `Actions` message holds at most (our own: half a frame, so the
/// message's own fields always fit beside them).
pub const ANSWER_BYTES: usize = MAX_FRAME / 2;

/// `offers`, the answer to ask `ask`, as the `Actions` messages that carry it in the order
/// given (module doc): as few as hold it within [`ANSWER_BYTES`] of offers each. An offer
/// larger than that goes alone. An ask of no clip is answered with one empty message.
pub fn answers(ask: u64, offers: Vec<ClipOffer>) -> Vec<FromAddon> {
    let mut messages = Vec::new();
    let (mut part, mut bytes) = (Vec::new(), 0_usize);
    for offer in offers {
        // An offer that does not encode fails the message it is in, which the add-on logs.
        let size = encode(&offer).map_or(usize::MAX, |frame| frame.len());
        if !part.is_empty() && bytes.saturating_add(size) > ANSWER_BYTES {
            messages.push(FromAddon::Actions { ask, offers: std::mem::take(&mut part) });
            bytes = 0;
        }
        bytes = bytes.saturating_add(size);
        part.push(offer);
    }
    if !part.is_empty() || messages.is_empty() {
        messages.push(FromAddon::Actions { ask, offers: part });
    }
    messages
}

#[cfg(test)]
mod tests {
    use bsp_addon::message::action::{Action, BRING_BACK, DELETE_REMOTE, Does};
    use bsp_addon::message::{ClipOffer, FromAddon};
    use bsp_ipc::frame::{MAX_FRAME, encode};

    use super::answers;

    /// A clip only on its copy, as the S3 add-on answers for it, with long words.
    fn offer(n: u32) -> ClipOffer {
        let entry = |id: &str| Action {
            id: id.to_owned(),
            label: format!("{id} {}", "words ".repeat(20)),
            icon: None,
            disabled: Some("Not while a game runs: do this once the game has ended.".to_owned()),
            does: Does::Runs,
        };
        ClipOffer {
            clip: format!("{n:032x}"),
            actions: vec![entry(BRING_BACK), entry(DELETE_REMOTE)],
        }
    }

    fn clips_of(messages: &[FromAddon]) -> Vec<String> {
        let mut clips = Vec::new();
        for message in messages {
            let FromAddon::Actions { ask, offers } = message else { panic!("{message:?}") };
            assert_eq!(*ask, 9);
            assert!(encode(message).is_ok_and(|frame| frame.len() <= MAX_FRAME), "fits a frame");
            clips.extend(offers.iter().map(|offer| offer.clip.clone()));
        }
        clips
    }

    /// A menu's ask of a hundred clips is answered in one message; one of 5000, whose answer would
    /// not fit one frame, in several under the ask's number, every clip once and in the order
    /// asked.
    #[test]
    fn an_answer_is_one_message_while_it_fits_and_parts_of_a_frame_beyond() {
        let hundred: Vec<ClipOffer> = (0..100).map(offer).collect();
        let one = answers(9, hundred.clone());
        assert_eq!(one.len(), 1, "a hundred clips: one message");
        assert_eq!(one[0], FromAddon::Actions { ask: 9, offers: hundred });

        let many: Vec<ClipOffer> = (0..5000).map(offer).collect();
        let whole = FromAddon::Actions { ask: 9, offers: many.clone() };
        assert!(encode(&whole).is_err(), "5000 clips' answer is larger than a frame");
        let parts = answers(9, many.clone());
        assert!(parts.len() > 1, "{} parts", parts.len());
        let asked: Vec<String> = many.into_iter().map(|offer| offer.clip).collect();
        assert_eq!(clips_of(&parts), asked);

        assert_eq!(answers(9, Vec::new()), [FromAddon::Actions { ask: 9, offers: Vec::new() }]);
    }
}
