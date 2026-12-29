//! An add-on's control pipe and its messages: the app and the recorder send [`ToAddon`], the add-on
//! answers with [`FromAddon`], framed like the recorder's pipe ([`crate::frame`]). The messages are
//! the contract's own (`bsp_addon::message`); this module carries them. The add-on serves the pipe
//! with [`AddonServer`] on [`addon_pipe_name`]; the app connects with [`AddonClient`].
//!
//! **Names by the add-on's id.** Every add-on has its own control pipe,
//! `\\.\pipe\Backspin-Addon.<id>.<user>`, its own single-instance marker
//! ([`addon_instance`]) and, per open stream and track, its own data pipe
//! ([`addon_data_pipe_name`], framed by [`crate::data`]). The id is held to the contract's
//! spelling (`bsp_addon::is_id`), so it is a safe part of every name as it stands. Every name starts with the profile's
//! ([`bsp_model::profile::named`]).
//!
//! **No key on the wire.** No message has a field for a credential; `bsp-addon`'s tests walk
//! every message's field names to hold that.

use std::io;

use bsp_addon::message::{FromAddon, ToAddon};
use bsp_model::profile::named;

use crate::client::{PipeClient, PipeEvent};
use crate::platform;
use crate::protocol::Protocol;
use crate::server::PipeServer;

/// An add-on's server of its control pipe.
pub type AddonServer = PipeServer<AddonPipe>;
/// The app's connection to an add-on.
pub type AddonClient = PipeClient<AddonPipe>;
/// What the reader thread of a connection to an add-on reports.
pub type AddonEvent = PipeEvent<FromAddon>;

/// An add-on's control pipe: [`ToAddon`] in, [`FromAddon`] out.
#[derive(Clone, Copy, Debug)]
pub enum AddonPipe {}

impl Protocol for AddonPipe {
    type Command = ToAddon;
    type Notice = FromAddon;

    fn undecodable(reason: String) -> FromAddon {
        FromAddon::undecodable(reason)
    }
}

/// `\\.\pipe\Backspin-Addon.<id>.<user name>`: the control pipe of the add-on `id`, one per
/// user. Fails for an id the contract does not accept.
pub fn addon_pipe_name(id: &str) -> io::Result<String> {
    checked(id)?;
    Ok(format!(r"\\.\pipe\{}-Addon.{id}.{}", named(), platform::current_user_name()?))
}

/// `\\.\pipe\Backspin-AddonData.<id>.<stream>.<track>.<user name>`: the data pipe of one track
/// of open stream `stream` of the add-on `id`. Each track has its own, so a late block of sound
/// never holds back a block of picture.
pub fn addon_data_pipe_name(id: &str, stream: u32, track: u32) -> io::Result<String> {
    checked(id)?;
    let user = platform::current_user_name()?;
    Ok(format!(r"\\.\pipe\{}-AddonData.{id}.{stream}.{track}.{user}", named()))
}

/// The single-instance name of the add-on `id`'s program (`crate::SingleInstance::acquire`):
/// one per add-on and session.
pub fn addon_instance(id: &str) -> io::Result<String> {
    checked(id)?;
    Ok(format!("Addon.{id}"))
}

fn checked(id: &str) -> io::Result<()> {
    if bsp_addon::is_id(id) {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{id:?} is not an add-on id")))
    }
}

#[cfg(test)]
#[path = "addon_tests.rs"]
mod tests;
