//! The add-on contract, version 2: everything that crosses between the base (`Backspin.exe`,
//! `Backspin Recorder.exe`) and an add-on's program. The crate is compiled into both sides, holds
//! data and its encoding only, depends on no workspace crate and forbids unsafe code, so either
//! side can change its compiler or its dependencies without the other noticing.
//!
//! - [`manifest`]: `addon.json`, what the base reads of an add-on before anything starts.
//! - [`message`]: the control pipe's JSON messages: session, status, slots, actions on a clip,
//!   views and streams.
//! - [`block`]: a stream's data pipe: a request names a block of a track, the answer is a
//!   status and the block's bytes.
//! - [`frame`]: the frame-in record of a view: the app's frame, the anchors, the input.
//! - [`paint`]: the paint list of a view: meshes per anchor, texture changes, what it asks.
//! - [`section`]: the layout of the shared section of a view and the two hand-overs across it.
//! - [`wire`]: little-endian fields in a byte slice, shared by the binary formats.
//!
//! **One number versions it** ([`CONTRACT`]). It rises only when a message or a format changes
//! incompatibly; an addition is an optional field. It is 2 since a menu's ask names every clip it
//! is about in one message (`message::action`, One ask per menu). The base checks it
//! twice: in the manifest before anything starts, and in the first message on the pipe
//! ([`message::ToAddon::Hello`]).
//!
//! **Ids and kinds cross as text and numbers** and become the base's own types at the border,
//! checked like any outside input: a clip's id is its 32 hex digits, a time is milliseconds
//! since the Unix epoch, a size is bytes.
//!
//! **No credential.** No message, manifest field or section record has a field for a key, a
//! token or a signed address. A key is typed into a masked field of the add-on's own view and
//! written by the add-on to Windows' Credential Manager.
//!
//! **A copy's entry in a sidecar** is the one part of a clip's sidecar the contract fixes. Its
//! one definition is `bsp_model::clip::ClipCopy`, because the base's typed sidecar holds it and
//! this crate links nothing; an add-on changes its own entry through
//! `bsp_store::library::patch_copy`.
//!
//! Every binary number is little-endian. Every reader treats its bytes as untrusted: a length
//! that leaves the slice, an unknown tag or a number out of its range is an error, never a
//! panic.

#![forbid(unsafe_code)]

pub mod block;
pub mod frame;
pub mod manifest;
pub mod message;
pub mod paint;
pub mod section;
pub mod wire;

/// The number of this contract.
pub const CONTRACT: u32 = 2;

/// The contract numbers this build speaks, the newest first.
pub const SPOKEN: &[u32] = &[CONTRACT];

/// Whether this build speaks contract `number`.
pub fn speaks(number: u32) -> bool {
    SPOKEN.contains(&number)
}

/// Characters an id keeps at most (our own bound: an id is part of a folder name, a pipe name
/// and a credential's name).
pub const MAX_ID_CHARS: usize = 64;

/// Whether `id` is spelt as an id of the contract: kebab-case, `a-z` and `0-9` in words joined
/// by single `-`, at most [`MAX_ID_CHARS`] characters. The ids of add-ons and of their views
/// are held to it, so each is a safe file, pipe and credential name as it stands.
pub fn is_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_CHARS
        && id.split('-').all(|word| {
            !word.is_empty()
                && word.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_kebab_case_and_nothing_else() {
        for id in ["cloud-s3", "share", "game-the-finals", "a1"] {
            assert!(is_id(id), "{id}");
        }
        let long = "x".repeat(MAX_ID_CHARS + 1);
        for id in ["", "Cloud", "cloud_s3", "-a", "a-", "a--b", "a b", "..", "a/b", "ü", &long] {
            assert!(!is_id(id), "{id:?}");
        }
        assert!(speaks(CONTRACT) && !speaks(CONTRACT + 1) && !speaks(0));
        assert!(!speaks(1), "contract 1 asked a menu one clip at a time");
    }
}
