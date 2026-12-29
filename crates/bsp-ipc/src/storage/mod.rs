//! A storage's pipes, between the app and the engine the add-on host runs for an add-on that keeps
//! clips elsewhere (`bsp_storage`): the control pipe with the messages of both sides, and per
//! stream a data pipe with the clip's bytes. Both sides are ours and ship together, so this is no
//! contract with anybody: an add-on says where its clips go in the contract's own words
//! (`backspin_contract::storage`) and never hears of these.
//!
//! - [`message`]: the control pipe's JSON messages: status, slots, actions on a clip, streams. The
//!   engine serves the pipe with [`StorageServer`] on [`storage_pipe_name`]; the app connects with
//!   [`StorageClient`].
//! - [`block`]: a data pipe: a request names a block of a track, the answer is a status and the
//!   block's bytes ([`storage_data_pipe_name`], framed by [`crate::data`]).
//!
//! **One number versions it** ([`VERSION`]), said by both in their first message: a window of the
//! version before an update meets a host of the one after it, and says so instead of guessing.
//!
//! **Names by the storage's id** (`bsp_model::addon::AddonId`), which is spelt so that it is a safe
//! part of a name. Each starts with the profile's ([`bsp_model::profile::named`]). The names are
//! older than the host: a program of version 0.7 that still runs holds the same marker
//! ([`storage_instance`]), so two never work on one journal.
//!
//! **No key on the wire.** No message has a field for a key, a token or a signed address; a test
//! walks every message's field names to hold that.
//!
//! **Ids and kinds cross as text and numbers** and become the app's own types at the border: a
//! clip's id is its 32 hex digits, a time is milliseconds since the Unix epoch, a size is bytes.

pub mod block;
pub mod message;
mod wire;

use std::io;

use bsp_model::addon::is_id;
use bsp_model::profile::named;

use self::message::{FromStorage, ToStorage};
use crate::client::{PipeClient, PipeEvent};
use crate::platform;
use crate::protocol::Protocol;
use crate::server::PipeServer;

/// The number of these messages. It rises when one changes incompatibly; the programs of version
/// 0.7 spoke 2.
pub const VERSION: u32 = 3;

/// A storage's server of its control pipe.
pub type StorageServer = PipeServer<StoragePipe>;
/// The app's connection to a storage.
pub type StorageClient = PipeClient<StoragePipe>;
/// What the reader thread of a connection to a storage reports.
pub type StorageEvent = PipeEvent<FromStorage>;

/// A storage's control pipe: [`ToStorage`] in, [`FromStorage`] out.
#[derive(Clone, Copy, Debug)]
pub enum StoragePipe {}

impl Protocol for StoragePipe {
    type Command = ToStorage;
    type Notice = FromStorage;

    fn undecodable(reason: String) -> FromStorage {
        FromStorage::undecodable(reason)
    }
}

/// `\\.\pipe\Backspin-Addon.<id>.<user name>`: the control pipe of the storage `id`, one per user.
/// Fails for a misspelt id.
pub fn storage_pipe_name(id: &str) -> io::Result<String> {
    checked(id)?;
    Ok(format!(r"\\.\pipe\{}-Addon.{id}.{}", named(), platform::current_user_name()?))
}

/// `\\.\pipe\Backspin-AddonData.<id>.<stream>.<track>.<user name>`: the data pipe of one track
/// of open stream `stream` of the storage `id`. Each track has its own, so a late block of sound
/// never holds back a block of picture.
pub fn storage_data_pipe_name(id: &str, stream: u32, track: u32) -> io::Result<String> {
    checked(id)?;
    let user = platform::current_user_name()?;
    Ok(format!(r"\\.\pipe\{}-AddonData.{id}.{stream}.{track}.{user}", named()))
}

/// The marker of whoever looks after the storage `id` (`crate::SingleInstance::acquire`): one per
/// storage and session.
pub fn storage_instance(id: &str) -> io::Result<String> {
    checked(id)?;
    Ok(format!("Addon.{id}"))
}

fn checked(id: &str) -> io::Result<()> {
    if is_id(id) {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{id:?} is not a storage's id")))
    }
}

#[cfg(test)]
mod tests;
