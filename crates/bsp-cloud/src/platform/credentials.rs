//! A target's keys in Windows' Credential Manager (rule `desktop`, Network).
//!
//! One generic credential per target, named `Backspin/cloud/<target id>`, kept for this
//! user on this PC (`CRED_PERSIST_LOCAL_MACHINE`: it does not roam) \[docs: `CREDENTIALW`\].
//! Its blob is the pair of keys (`crate::secret`), its user name a fixed label, so the
//! Credential Manager's own window shows no key. The app's settings page writes it, the
//! uploader and the app read it, and it goes when the target is removed.
//!
//! Every program of the same user can read the store \[untested\]; it keeps the
//! keys out of files, backups and logs, not away from the user's other programs.
//!
//! A [`KeyStore`] names the root its credentials live under, so a test writes under a root of
//! its own and never meets the user's entries. A test of something else than the store takes one in
//! memory (`KeyStore::in_memory`): beside other programs that use Windows' store, which take no
//! turn with ours, 3 of about 1400 runs of an add-on started without the sign-in stored just
//! before \[measured\].
//!
//! **Secrets that are not a pair of keys.** One entry per name under the store's root
//! ([`KeyStore::store_secret`]), each one blob of text in a [`Secret`]: today the `share`
//! add-on's login, in the user's store ([`KeyStore::owner`]) under its target id, so
//! `Backspin/cloud/share`. The same rules hold: a fixed user label, local to this PC, no key in
//! an error.
//!
//! **One call at a time, in every program of ours.** Every call to the store takes the named
//! mutex [`LOCK_NAME`] first, which the app, the recorder and every add-on of this sign-in
//! share. Windows' store fails when calls overlap:
//! - Calls from several threads of one process: `CredWriteW` returns success, and the entry is not
//!   there, then or later \[measured: 32 threads storing and reading distinct names, 17 and 18 of
//!   3200 fresh entries gone, 15 and 17 of them still gone 300 ms later; with a lock in the process
//!   0 of 3200\].
//! - Calls from several processes, which a lock in each process does not cover. Three runs of the
//!   add-ons' tests side by side lost a key or a session one of them had just stored, so its add-on
//!   started without keys or signed out: 9 of 150 runs with a lock in each process, 7 of 150
//!   without any lock, 0 of 150 with the named mutex \[measured\]. The app writing a target's keys
//!   while an add-on reads or refreshes its own is the same overlap.
//!
//! The store is called a few times per sign-in or setting change, so the wait costs nothing a
//! person notices. The mutex lives in the sign-in's `Local\` namespace with the default security
//! of its creator; an instance started elevated would create it closed to the others, whose
//! calls then fail with access denied while it runs \[untested; every program of ours runs
//! `asInvoker`\].

use std::io;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_NOT_FOUND, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};
use windows::Win32::System::Threading::{
    CreateMutexW, INFINITE, ReleaseMutex, WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

use crate::TargetId;

use crate::secret::{MAX_BLOB, S3Keys, Secret};

/// The user name every credential carries: a label, never a key.
const USER_LABEL: &str = "Backspin";

/// The mutex held around every call to the store, by every program of ours in this sign-in
/// (module doc, One call at a time).
const LOCK_NAME: &str = r"Local\Backspin.credentials";

/// A call's turn at the store: the named mutex, held until drop.
#[must_use = "the turn ends when it is dropped"]
struct Turn(HANDLE);

/// Waits for the turn at the store, with no time limit: every holder is one call to Windows.
fn turn() -> io::Result<Turn> {
    #[cfg(test)]
    tests::TURNS.set(tests::TURNS.get() + 1);
    turn_within(INFINITE)?.ok_or_else(|| io::Error::from(io::ErrorKind::TimedOut))
}

/// The turn at the store once it is free within `millis`; `None` when another call holds it
/// that long. A holder that died mid-call (the wait reports the mutex abandoned) leaves nothing
/// to undo: each turn is one call to Windows.
fn turn_within(millis: u32) -> io::Result<Option<Turn>> {
    let name = wide(LOCK_NAME);
    // SAFETY: the name is NUL-terminated and outlives the call; default security, not owned yet.
    let mutex = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }
        .map_err(|error| to_io(&error))?;
    // SAFETY: `mutex` is a valid handle this function owns.
    let waited = unsafe { WaitForSingleObject(mutex, millis) };
    if waited == WAIT_OBJECT_0 || waited == WAIT_ABANDONED {
        return Ok(Some(Turn(mutex)));
    }
    let failed = (waited != WAIT_TIMEOUT).then(io::Error::last_os_error);
    // SAFETY: the handle is ours and closed once; the wait did not return the mutex, so
    // nothing is held.
    let _closed = unsafe { CloseHandle(mutex) };
    failed.map_or(Ok(None), Err)
}

impl Drop for Turn {
    fn drop(&mut self) {
        // SAFETY: this thread owns the mutex (the wait in `turn_within` returned it); it is
        // given back once.
        let _released = unsafe { ReleaseMutex(self.0) };
        // SAFETY: the handle is ours and closed once.
        let _closed = unsafe { CloseHandle(self.0) };
    }
}

/// Where targets' keys are kept (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyStore {
    root: String,
    #[cfg(any(test, feature = "test-support"))]
    memory: Option<memory::Entries>,
}

impl KeyStore {
    /// The store of the user's targets, of this profile (`bsp_model::profile`).
    pub fn owner() -> Self {
        Self {
            root: format!("{}/cloud", bsp_model::profile::named()),
            #[cfg(any(test, feature = "test-support"))]
            memory: None,
        }
    }

    /// The store of the secrets of the platform's add-on `id`, of this profile.
    pub fn of_addon(id: &str) -> Self {
        Self { root: format!("{}/addon/{id}", bsp_model::profile::named()), ..Self::owner() }
    }

    /// The store the storages kept their secrets in before they were add-ons: the user's
    /// ([`Self::owner`]), or in memory beside this one.
    #[must_use]
    pub fn before(&self) -> Self {
        Self {
            #[cfg(any(test, feature = "test-support"))]
            memory: self.memory.clone(),
            ..Self::owner()
        }
    }

    /// A store under a root of a test's own.
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_tests(root: &str) -> Self {
        Self { root: root.to_owned(), memory: None }
    }

    /// An empty store in this process's memory, shared by its clones (module doc).
    #[cfg(any(test, feature = "test-support"))]
    pub fn in_memory() -> Self {
        Self { root: "memory".to_owned(), memory: Some(memory::Entries::default()) }
    }

    fn write(&self, name: &str, blob: &Secret) -> io::Result<()> {
        let name = self.named(name);
        #[cfg(any(test, feature = "test-support"))]
        if let Some(memory) = &self.memory {
            memory.write(name, blob);
            return Ok(());
        }
        write(name, blob)
    }

    fn read<T>(&self, name: &str, parse: impl FnOnce(&[u8]) -> Option<T>) -> io::Result<Option<T>> {
        let name = self.named(name);
        #[cfg(any(test, feature = "test-support"))]
        if let Some(memory) = &self.memory {
            return Ok(memory.read(&name, parse));
        }
        read(&name, parse)
    }

    fn delete(&self, name: &str) -> io::Result<()> {
        let name = self.named(name);
        #[cfg(any(test, feature = "test-support"))]
        if let Some(memory) = &self.memory {
            memory.delete(&name);
            return Ok(());
        }
        delete(&name)
    }

    fn named(&self, name: &str) -> Vec<u16> {
        wide(&format!("{}/{name}", self.root))
    }

    /// Writes the keys of `target`, in place of the ones stored before.
    pub fn store(&self, target: &TargetId, keys: &S3Keys) -> io::Result<()> {
        self.write(target.as_str(), &keys.to_blob())
    }

    /// The keys of `target`; `None` when none are stored or the entry is not one of ours.
    pub fn load(&self, target: &TargetId) -> io::Result<Option<S3Keys>> {
        self.read(target.as_str(), S3Keys::from_blob)
    }

    /// Removes the keys of `target`; none stored is fine.
    pub fn forget(&self, target: &TargetId) -> io::Result<()> {
        self.delete(target.as_str())
    }

    /// Writes the secret `name` (`<root>/<name>`), in place of the one stored before. Fails for
    /// an empty secret or one longer than an entry holds.
    pub fn store_secret(&self, name: &str, secret: &Secret) -> io::Result<()> {
        let len = secret.expose().len();
        if len == 0 || len > MAX_BLOB {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "no secret of that size"));
        }
        self.write(name, secret)
    }

    /// The secret `name`; `None` when none is stored or it is not text.
    pub fn load_secret(&self, name: &str) -> io::Result<Option<Secret>> {
        self.read(name, |blob| {
            String::from_utf8(blob.to_vec()).ok().filter(|text| !text.is_empty()).map(Secret::new)
        })
    }

    /// Removes the secret `name`; none stored is fine.
    pub fn forget_secret(&self, name: &str) -> io::Result<()> {
        self.delete(name)
    }
}

/// The entries of [`KeyStore::in_memory`].
#[cfg(any(test, feature = "test-support"))]
mod memory {
    use std::collections::BTreeMap;
    use std::fmt;
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    use crate::secret::Secret;

    #[derive(Clone, Default)]
    pub(super) struct Entries(Arc<Mutex<BTreeMap<Vec<u16>, Secret>>>);

    impl Entries {
        fn held(&self) -> MutexGuard<'_, BTreeMap<Vec<u16>, Secret>> {
            self.0.lock().unwrap_or_else(PoisonError::into_inner)
        }

        pub(super) fn write(&self, name: Vec<u16>, blob: &Secret) {
            self.held().insert(name, Secret::new(blob.expose().to_owned()));
        }

        pub(super) fn read<T>(
            &self,
            name: &[u16],
            parse: impl FnOnce(&[u8]) -> Option<T>,
        ) -> Option<T> {
            self.held().get(name).and_then(|blob| parse(blob.expose().as_bytes()))
        }

        pub(super) fn delete(&self, name: &[u16]) {
            self.held().remove(name);
        }
    }

    /// Without the entries: they are secrets.
    impl fmt::Debug for Entries {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("Entries").finish_non_exhaustive()
        }
    }

    /// Two stores are one when they share their entries.
    impl PartialEq for Entries {
        fn eq(&self, other: &Self) -> bool {
            Arc::ptr_eq(&self.0, &other.0)
        }
    }

    impl Eq for Entries {}
}

/// Writes `blob` as the generic credential `name`.
fn write(mut name: Vec<u16>, blob: &Secret) -> io::Result<()> {
    let mut user = wide(USER_LABEL);
    let bytes = blob.expose().as_bytes();
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_mut_ptr()),
        CredentialBlobSize: u32::try_from(bytes.len()).map_err(io::Error::other)?,
        // The call only reads the blob; the field is `*mut` because the struct is also what a
        // read returns.
        CredentialBlob: bytes.as_ptr().cast_mut(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: PWSTR(user.as_mut_ptr()),
        ..CREDENTIALW::default()
    };
    let _turn = turn()?;
    // SAFETY: `credential` is a valid CREDENTIALW whose strings are NUL-terminated UTF-16
    // buffers and whose blob is `CredentialBlobSize` readable bytes; all of them outlive the
    // call, which copies what it stores.
    let written = unsafe { CredWriteW(&raw const credential, 0) };
    written.map_err(|error| to_io(&error))
}

/// The credential `name` made into `T` by `parse`; `None` when there is none or `parse` refuses
/// its blob.
fn read<T>(name: &[u16], parse: impl FnOnce(&[u8]) -> Option<T>) -> io::Result<Option<T>> {
    let _turn = turn()?;
    let mut held = Held(std::ptr::null_mut());
    // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the call; the call writes
    // one pointer to the valid local `held.0`, which `Held` frees with CredFree.
    let read =
        unsafe { CredReadW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None, &raw mut held.0) };
    match read {
        Ok(()) => Ok(held.blob().and_then(parse)),
        Err(error) if error.code() == ERROR_NOT_FOUND.to_hresult() => Ok(None),
        Err(error) => Err(to_io(&error)),
    }
}

/// Removes the credential `name`; none stored is fine.
fn delete(name: &[u16]) -> io::Result<()> {
    let _turn = turn()?;
    // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the call.
    let deleted = unsafe { CredDeleteW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None) };
    match deleted {
        Err(error) if error.code() != ERROR_NOT_FOUND.to_hresult() => Err(to_io(&error)),
        _ => Ok(()),
    }
}

/// A credential `CredReadW` returned, freed on drop.
struct Held(*mut CREDENTIALW);

impl Held {
    /// The credential's blob; `None` for an empty one.
    fn blob(&self) -> Option<&[u8]> {
        if self.0.is_null() {
            return None;
        }
        // SAFETY: a successful CredReadW set the pointer to a CREDENTIALW that stays valid and
        // unchanged until CredFree, which runs when `self` drops.
        let credential = unsafe { &*self.0 };
        let len = usize::try_from(credential.CredentialBlobSize).ok()?;
        if credential.CredentialBlob.is_null() || len == 0 {
            return None;
        }
        // SAFETY: the system allocated `CredentialBlobSize` bytes at `CredentialBlob` inside
        // the same buffer, valid for reads for as long as the credential is held; the slice
        // borrows `self`, so it cannot outlive the buffer.
        Some(unsafe { std::slice::from_raw_parts(credential.CredentialBlob, len) })
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the pointer came from a successful CredReadW and is freed exactly once.
            unsafe { CredFree(self.0.cast()) };
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// A Win32 error as an `io::Error` that keeps its code. The text is the system's, about the
/// call; it never holds a credential.
fn to_io(error: &windows::core::Error) -> io::Error {
    match windows::Win32::Foundation::WIN32_ERROR::from_error(error) {
        Some(code) => io::Error::from_raw_os_error(code.0.cast_signed()),
        None => io::Error::other(error.message()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A root no other test and no shipped code uses.
    fn store() -> KeyStore {
        KeyStore::for_tests(&format!("BackspinTest/cloud-{}", std::process::id()))
    }

    #[test]
    fn keys_are_written_read_replaced_and_removed_under_a_root_of_the_tests_own() {
        let store = store();
        let target = TargetId::new("unit-test").unwrap();
        store.forget(&target).unwrap();
        assert!(store.load(&target).unwrap().is_none(), "nothing stored yet");

        let keys =
            S3Keys::new("TESTKEYID0001".to_owned(), "test-secret/one+1=".to_owned()).unwrap();
        store.store(&target, &keys).unwrap();
        let read = store.load(&target).unwrap().expect("the keys that were stored");
        assert_eq!(
            (read.access_key_id(), read.secret_key()),
            ("TESTKEYID0001", "test-secret/one+1=")
        );

        let other = TargetId::new("unit-test-other").unwrap();
        assert!(store.load(&other).unwrap().is_none(), "one entry per target");

        let rotated =
            S3Keys::new("TESTKEYID0002".to_owned(), "test-secret-two".to_owned()).unwrap();
        store.store(&target, &rotated).unwrap();
        assert_eq!(store.load(&target).unwrap().unwrap().secret_key(), "test-secret-two");

        store.forget(&target).unwrap();
        assert!(store.load(&target).unwrap().is_none(), "removed with the target");
        store.forget(&target).unwrap();
    }

    /// Secrets by name (module doc, Secrets that are not a pair of keys): replaced, removed; an
    /// empty or oversized one is refused before Windows sees it.
    #[test]
    fn secrets_are_kept_by_name_under_a_root_of_the_tests_own() {
        // A root of this process: another worktree's run of this test must not share it.
        let store =
            KeyStore::for_tests(&format!("BackspinTest/addon-secrets-{}", std::process::id()));
        store.forget_secret("token").unwrap();
        assert!(store.load_secret("token").unwrap().is_none(), "nothing stored yet");
        store.store_secret("token", &Secret::new("1//refresh-one".to_owned())).unwrap();
        let read = store.load_secret("token").unwrap().expect("the secret that was stored");
        assert_eq!(read.expose(), "1//refresh-one");
        assert!(store.load_secret("client").unwrap().is_none(), "one entry per name");
        store.store_secret("token", &Secret::new("1//refresh-two".to_owned())).unwrap();
        assert_eq!(store.load_secret("token").unwrap().unwrap().expose(), "1//refresh-two");
        assert!(store.store_secret("token", &Secret::new(String::new())).is_err());
        assert!(store.store_secret("token", &Secret::new("x".repeat(MAX_BLOB + 1))).is_err());
        store.forget_secret("token").unwrap();
        assert!(store.load_secret("token").unwrap().is_none(), "removed");
    }

    thread_local! {
        /// The turns this thread took ([`turn`]).
        pub(super) static TURNS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }

    /// Regression (module doc, One call at a time): a call beside another one lost entries, so
    /// every call to the store takes its turn first. That a turn shuts everyone else out is the
    /// test below.
    #[test]
    fn every_call_to_the_store_takes_one_turn() {
        let store = KeyStore::for_tests(&format!("BackspinTest/turns-{}", std::process::id()));
        let target = TargetId::new("unit-test-turns").unwrap();
        let keys = S3Keys::new("TESTKEYID0003".to_owned(), "test-secret".to_owned()).unwrap();
        let secret = Secret::new("one".to_owned());
        let turns = |name: &str, call: &dyn Fn()| {
            let before = TURNS.get();
            call();
            assert_eq!(TURNS.get() - before, 1, "{name}");
        };
        turns("store", &|| store.store(&target, &keys).unwrap());
        turns("load", &|| drop(store.load(&target).unwrap()));
        turns("forget", &|| store.forget(&target).unwrap());
        turns("store_secret", &|| store.store_secret("token", &secret).unwrap());
        turns("load_secret", &|| drop(store.load_secret("token").unwrap()));
        turns("forget_secret", &|| store.forget_secret("token").unwrap());
    }

    /// Set in the child of the test below.
    const CHILD: &str = "BSP_CREDENTIALS_CHILD";
    const SELF: &str =
        "platform::credentials::tests::the_turn_at_the_store_is_one_for_all_processes";

    /// What the test's child found: with `mode` "look" whether the turn at the store is free
    /// now ("free", "taken"), with "wait" that it got the turn ("got").
    #[expect(clippy::disallowed_methods, reason = "a test waits for its child, no UI thread")]
    fn child_finds(mode: &str) -> String {
        let me = std::env::current_exe().unwrap();
        let out = std::process::Command::new(me)
            .args([SELF, "--exact", "--nocapture", "--test-threads=1"])
            .env(CHILD, mode)
            .output()
            .unwrap();
        assert!(out.status.success(), "the child failed: {out:?}");
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        // The harness prints the test's name on the same line, before what the test prints.
        let found = text.split("TURN ").nth(1).and_then(|rest| rest.split_whitespace().next());
        found.unwrap_or_else(|| panic!("the child reports the turn: {text}")).to_owned()
    }

    /// Regression (module doc, One call at a time): the turn at the store is one for every
    /// process, not one per process. A process holding it keeps another process from the store,
    /// and once it lets go the other one gets it. With a lock in each process only, three runs
    /// of the add-ons' tests side by side lost entries (module doc). The child is this test's
    /// own binary; it calls no store.
    #[test]
    fn the_turn_at_the_store_is_one_for_all_processes() {
        match std::env::var(CHILD).as_deref() {
            Ok("look") => {
                let free = turn_within(0).unwrap().is_some();
                println!("TURN {}", if free { "free" } else { "taken" });
                return;
            }
            Ok(_) => {
                let _turn = turn().unwrap();
                println!("TURN got");
                return;
            }
            Err(_) => {}
        }
        let held = turn().unwrap();
        assert_eq!(child_finds("look"), "taken", "another process finds it held");
        drop(held);
        // Waiting, not looking: another test may take a turn of its own meanwhile.
        assert_eq!(child_finds("wait"), "got", "the other process gets it once let go");
    }
}
