//! A target's keys in memory (rule `desktop`, Network).
//!
//! [`Secret`] holds one key. It has no `Debug`, no `Display` and no `Serialize`, so it cannot
//! reach a log line, an error text, a settings file or a pipe message by a derive; a struct
//! that holds one writes its own `Debug` without it. On drop it overwrites its bytes with
//! zeros. That is best effort: safe Rust cannot promise that the compiler keeps the write or
//! that no copy was left by a reallocation, so a `Secret` is built once from its text and
//! never grown.
//!
//! [`S3Keys`] is the pair an S3 target signs with. Both halves are secrets here: the access key
//! id is not one by S3's rules, but it names the user's account, and nothing needs to show it.
//!
//! The keys are stored as one blob, `<access key id>\n<secret key>`, in Windows' Credential
//! Manager ([`crate::KeyStore`]). Neither half may hold a line break, which [`S3Keys::new`]
//! checks, so the blob splits back at the first one.

/// One secret text (module doc).
pub struct Secret(String);

impl Secret {
    pub fn new(text: String) -> Self {
        Self(text)
    }

    /// The secret itself, for signing and for the credential store. Never format it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        let mut bytes = std::mem::take(&mut self.0).into_bytes();
        bytes.fill(0);
        // The buffer is freed right after; `black_box` keeps the fill from being dropped as a
        // dead store.
        std::hint::black_box(&bytes);
    }
}

/// The keys of an S3 target (module doc).
pub struct S3Keys {
    access_key_id: Secret,
    secret_key: Secret,
}

impl S3Keys {
    /// The pair, or `None` when a half is empty, holds a line break or the pair is longer than
    /// the credential store takes.
    pub fn new(access_key_id: String, secret_key: String) -> Option<Self> {
        let keys =
            Self { access_key_id: Secret::new(access_key_id), secret_key: Secret::new(secret_key) };
        let usable = [&keys.access_key_id, &keys.secret_key].into_iter().all(|half| {
            let text = half.expose();
            !text.is_empty() && !text.contains(['\n', '\r'])
        });
        let fits = keys.access_key_id.expose().len() + keys.secret_key.expose().len() < MAX_BLOB;
        (usable && fits).then_some(keys)
    }

    pub fn access_key_id(&self) -> &str {
        self.access_key_id.expose()
    }

    pub fn secret_key(&self) -> &str {
        self.secret_key.expose()
    }

    /// The pair as the blob the credential store keeps (module doc).
    pub(crate) fn to_blob(&self) -> Secret {
        Secret::new(format!("{}\n{}", self.access_key_id(), self.secret_key()))
    }

    /// The pair from a stored blob; `None` for a blob that is not one of ours.
    pub(crate) fn from_blob(blob: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(blob).ok()?;
        let (id, secret) = text.split_once('\n')?;
        Self::new(id.to_owned(), secret.to_owned())
    }
}

/// Bytes a generic credential's blob holds at most (`CRED_MAX_CREDENTIAL_BLOB_SIZE`, \[docs\]
/// `CREDENTIALW`).
pub(crate) const MAX_BLOB: usize = 2560;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip_through_the_stored_blob() {
        let keys = S3Keys::new("AKIDEXAMPLE".to_owned(), "s3cr3t/with+signs=".to_owned()).unwrap();
        let blob = keys.to_blob();
        let read = S3Keys::from_blob(blob.expose().as_bytes()).unwrap();
        assert_eq!(read.access_key_id(), "AKIDEXAMPLE");
        assert_eq!(read.secret_key(), "s3cr3t/with+signs=");
    }

    #[test]
    fn a_pair_the_blob_cannot_hold_is_refused() {
        assert!(S3Keys::new(String::new(), "x".to_owned()).is_none(), "an empty id");
        assert!(S3Keys::new("id".to_owned(), String::new()).is_none(), "an empty secret");
        assert!(S3Keys::new("i\nd".to_owned(), "x".to_owned()).is_none(), "a line break");
        assert!(S3Keys::new("id".to_owned(), "x".repeat(MAX_BLOB)).is_none(), "too long");
        assert!(S3Keys::from_blob(b"no line break").is_none());
        assert!(S3Keys::from_blob(&[0xff, 0xfe, b'\n', b'x']).is_none(), "not UTF-8");
    }
}
