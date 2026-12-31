//! Where the key of the live check (`super::live_measure`) comes from, tried with a store in memory.

use bsp_cloud::secret::{S3Keys, Secret};
use bsp_cloud::{KeyStore, TargetId};
use bsp_store::packages::file_name;

#[path = "../../../bsp-cloud/tests/live/keys.rs"]
pub(super) mod keys;

/// The stored key is the add-on's; before there were add-ons it was the target's.
#[test]
fn the_stored_key_is_the_add_ons_and_else_the_one_before_it() {
    let store = KeyStore::in_memory();
    let none = keys::stored(&store).err();
    assert_eq!(none, Some(keys::KeyFileError::NotStored));
    let pair = S3Keys::new("old id".to_owned(), "old key".to_owned()).unwrap();
    store.before().store(&TargetId::new("main").unwrap(), &pair).unwrap();
    let id = |store: &KeyStore| keys::stored(store).ok().unwrap().access_key_id().to_owned();
    assert_eq!(id(&store), "old id");
    for (name, half) in [("key_id", " new id "), ("key", "new key")] {
        store.store_secret(&file_name(name), &Secret::new(half.to_owned())).unwrap();
    }
    assert_eq!(id(&store), "new id");
}
