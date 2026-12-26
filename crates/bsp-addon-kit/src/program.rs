//! The process frame of an add-on's program: one program per add-on and session, its log, its
//! control pipe and the answer to the app's first message.
//!
//! - **One instance** ([`Program::claim`]): the recorder starts a background add-on and the app
//!   starts one it cannot reach, so two starts are usual. The second program steps aside at
//!   once and quietly, before it opens the log the first one writes.
//! - **The log** goes to the logs folder under the add-on's own file name; no key, token or
//!   signed address is ever in it (the contract's No credential).
//! - **The control pipe** ([`serve`]) is `bsp-ipc`'s add-on server: JSON frames, the user-only
//!   descriptor, a thread per client. Each message goes to the add-on's handler with the
//!   client that sent it, and behind a client's last one that it left; a pipe that does not start
//!   leaves the add-on working without the app. Once it listens, an app that started this program
//!   and waits hears of it (`crate::platform::announce_served`).
//! - **`Hello`** is answered by [`welcome`] with the contract number and the manifest the
//!   program was built with, or refused.
//! - **The end** is the add-on's own: on `Shutdown`, when it is switched off, or when its
//!   manifest is gone. Dropping the [`Program`] lets go of the log and the marker last.

use std::io;
use std::sync::Arc;

use bsp_addon::manifest::Manifest;
use bsp_addon::message::{FromAddon, ToAddon};
use bsp_addon::{CONTRACT, speaks};
use bsp_i18n::{language, t};
use bsp_ipc::{AddonServer, ClientId, FromClient, SingleInstance};
use bsp_model::time::Clock;
use bsp_store::AppPaths;
use bsp_store::logging::{self, LogGuard};

/// An add-on's program while it runs (module doc).
pub struct Program {
    // Dropped in this order: the log, then the marker.
    log: Option<LogGuard>,
    _instance: SingleInstance,
}

impl Program {
    /// Claims the single-instance marker `instance` (`bsp_ipc::addon_instance`); `None` when
    /// another program of this add-on runs in the session.
    pub fn claim(instance: &str) -> io::Result<Option<Self>> {
        Ok(SingleInstance::acquire(instance)?.map(|marker| Self { log: None, _instance: marker }))
    }

    /// Opens the log `file` in the logs folder. Without a logs folder the program runs on
    /// without a log: there is nowhere to say why.
    pub fn open_log(&mut self, paths: &AppPaths, file: &str, clock: Arc<dyn Clock>) {
        self.log = logging::init(paths, file, clock).ok();
    }
}

/// Serves the control pipe `name` (`bsp_ipc::addon_pipe_name`), handing every message and every
/// leaving to `on` with the client it is from; `None` when the pipe did not start (module doc).
pub fn serve(
    name: &str,
    on: impl Fn(ClientId, FromClient<ToAddon>) + Send + Sync + 'static,
) -> Option<AddonServer> {
    match AddonServer::serve(name, on) {
        Ok(server) => {
            crate::platform::announce_served(name);
            Some(server)
        }
        Err(error) => {
            tracing::error!("the app cannot reach this add-on: its pipe did not start: {error}");
            None
        }
    }
}

/// The answer to `Hello` with the contract numbers `contracts`: the contract this build speaks
/// and `manifest`, or why not.
pub fn welcome(manifest: &Manifest, contracts: &[u32]) -> FromAddon {
    if contracts.contains(&CONTRACT) && speaks(CONTRACT) {
        FromAddon::Welcome { contract: CONTRACT, manifest: Box::new(manifest.clone()) }
    } else {
        FromAddon::Refused {
            reason: t!(
                "program.other_contract",
                addon = manifest.name_in(language().tag),
                contract = CONTRACT,
                offered = format!("{contracts:?}"),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use bsp_addon::manifest::{Hosts, Manifest};

    use super::*;

    fn manifest() -> Manifest {
        Manifest {
            id: "kit-test".to_owned(),
            name: "Kit test".to_owned(),
            description: String::new(),
            version: "1".to_owned(),
            author: String::new(),
            contract: CONTRACT,
            exe: None,
            background: false,
            hosts: Hosts::Nowhere,
            permissions: Vec::new(),
            own_window: false,
            views: Vec::new(),
            capabilities: Vec::new(),
            translations: std::collections::BTreeMap::new(),
        }
    }

    #[test]
    fn hello_is_answered_with_the_contract_or_refused() {
        let FromAddon::Welcome { contract, manifest: answered } =
            welcome(&manifest(), &[CONTRACT + 1, CONTRACT])
        else {
            panic!("the contract was offered");
        };
        assert_eq!((contract, answered.id.as_str()), (CONTRACT, "kit-test"));
        assert!(matches!(welcome(&manifest(), &[CONTRACT + 1]), FromAddon::Refused { .. }));
    }
}
