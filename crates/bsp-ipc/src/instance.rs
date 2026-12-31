//! One recorder, one app, one host and one keeper per storage per user session (rule `desktop`,
//! Processes and rights); a storage's name is `crate::storage_instance`.

use std::io;

use bsp_model::profile::named;

use crate::platform::NamedMutex;

/// The instance name of `Backspin Recorder.exe`.
pub const RECORDER: &str = "Recorder";
/// The instance name of `Backspin.exe`.
pub const APP: &str = "App";

/// The instance name of `Backspin Host.exe`.
pub const HOST: &str = "Host";

/// Held for the life of the process that acquired it.
#[derive(Debug)]
pub struct SingleInstance {
    _mutex: NamedMutex,
}

impl SingleInstance {
    /// The marker for `name` ([`RECORDER`], [`APP`], [`crate::storage_instance`]) in this
    /// session's namespace (`Local\Backspin.<name>`, with the
    /// profile: `bsp_model::profile`); `None` when another process of this
    /// session holds it.
    pub fn acquire(name: &str) -> io::Result<Option<Self>> {
        let mutex = NamedMutex::create_new(&format!(r"Local\{}.{name}", named()))?;
        Ok(mutex.map(|mutex| Self { _mutex: mutex }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_acquire_fails_until_the_first_is_dropped() {
        let name = format!("test.instance.{}", std::process::id());
        let first = SingleInstance::acquire(&name).unwrap();
        assert!(first.is_some());
        assert!(SingleInstance::acquire(&name).unwrap().is_none());
        drop(first);
        assert!(SingleInstance::acquire(&name).unwrap().is_some());
    }
}
