//! The user name and password the user may give a share: one entry in Windows' Credential Manager
//! in the user's store ([`crate::KeyStore::owner`]) under the target's id, `Backspin/cloud/share`,
//! its blob `<user>\n<password>`. Neither half may hold a line break, so the blob splits back at
//! the first one. The password lives in a [`Secret`], which has no `Debug` and clears itself on
//! drop; [`ShareLogin`] writes its own `Debug` with the user name alone.

use std::fmt;
use std::io;

use crate::KeyStore;
use crate::TargetId;
use crate::secret::Secret;

/// A user name and password for a share (module doc).
pub struct ShareLogin {
    user: String,
    password: Secret,
}

impl fmt::Debug for ShareLogin {
    /// The user name only: a password never reaches a log line.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShareLogin").field("user", &self.user).finish_non_exhaustive()
    }
}

impl ShareLogin {
    /// The pair, or `None` when the user name is empty or a half holds a line break. An empty
    /// password is a password: some servers take one.
    pub fn new(user: &str, password: String) -> Option<Self> {
        let user = user.trim().to_owned();
        let usable = !user.is_empty() && !user.contains(['\n', '\r']) && !password.contains('\n');
        let login = Self { user, password: Secret::new(password) };
        usable.then_some(login)
    }

    /// The user name, `DOMAIN\user`, `user@domain` or a name of the server's own.
    pub fn user(&self) -> &str {
        &self.user
    }

    /// The password, for the one call that connects the share. Never format it.
    pub(crate) fn password(&self) -> &str {
        self.password.expose()
    }

    /// Stores the pair as the login of `target` under `keys`, in place of the one before.
    pub fn store(&self, keys: &KeyStore, target: &TargetId) -> io::Result<()> {
        let blob = Secret::new(format!("{}\n{}", self.user, self.password()));
        keys.store_secret(target.as_str(), &blob)
    }

    /// The login of `target` under `keys`; `None` when none is stored or the entry is not one
    /// of ours.
    pub fn load(keys: &KeyStore, target: &TargetId) -> io::Result<Option<Self>> {
        let Some(blob) = keys.load_secret(target.as_str())? else { return Ok(None) };
        let parsed = blob
            .expose()
            .split_once('\n')
            .and_then(|(user, password)| Self::new(user, password.to_owned()));
        Ok(parsed)
    }

    /// Removes the login of `target`; none stored is fine.
    pub fn forget(keys: &KeyStore, target: &TargetId) -> io::Result<()> {
        keys.forget_secret(target.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_round_trips_through_the_store_and_never_formats_its_password() {
        let keys = KeyStore::for_tests(&format!("BackspinTest/share-{}", std::process::id()));
        let target = TargetId::new("share").unwrap();
        ShareLogin::forget(&keys, &target).unwrap();
        assert!(ShareLogin::load(&keys, &target).unwrap().is_none(), "nothing stored yet");
        let login = ShareLogin::new(" NAS\\clips ", "p@ss word".to_owned()).unwrap();
        assert_eq!(format!("{login:?}"), r#"ShareLogin { user: "NAS\\clips", .. }"#);
        login.store(&keys, &target).unwrap();
        let read = ShareLogin::load(&keys, &target).unwrap().expect("the login that was stored");
        assert_eq!((read.user(), read.password()), ("NAS\\clips", "p@ss word"));
        ShareLogin::forget(&keys, &target).unwrap();
        assert!(ShareLogin::load(&keys, &target).unwrap().is_none(), "removed");
        assert!(ShareLogin::new("  ", "x".to_owned()).is_none(), "no user name");
        assert!(ShareLogin::new("a\nb", "x".to_owned()).is_none(), "a line break");
        assert!(ShareLogin::new("a", String::new()).is_some(), "an empty password");
    }
}
