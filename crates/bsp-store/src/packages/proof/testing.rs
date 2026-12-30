//! Our signature in tests (`super`), by a key pair everybody can read: test 1 of RFC 8032,
//! section 7.1. It counts in programs built for tests and in no other.

use std::fs;
use std::path::Path;

use ring::signature::Ed25519KeyPair;
use semver::Version;

use super::{Key, PROOF_FILE, Proof, SIGNATURE_FILE};

pub(super) const PUBLISHED: Key = [
    0xd7, 0x5a, 0x98, 0x01, 0x82, 0xb1, 0x0a, 0xb7, 0xd5, 0x4b, 0xfe, 0xd3, 0xc9, 0x64, 0x07, 0x3a,
    0x0e, 0xe1, 0x72, 0xf3, 0xda, 0xa6, 0x23, 0x25, 0xaf, 0x02, 0x1a, 0x68, 0xf7, 0x07, 0x51, 0x1a,
];
const PUBLISHED_SEED: [u8; 32] = [
    0x9d, 0x61, 0xb1, 0x9d, 0xef, 0xfd, 0x5a, 0x60, 0xba, 0x84, 0x4a, 0xf4, 0x92, 0xec, 0x2c, 0xc4,
    0x44, 0x49, 0xc5, 0x69, 0x7b, 0x32, 0x69, 0x19, 0x70, 0x3b, 0xac, 0x03, 0x1c, 0xae, 0x7f, 0x60,
];

/// Signs the package that lies in `folder`, for every Backspin.
pub fn sign(folder: &Path) {
    sign_for(folder, "0.0.0");
}

/// Signs the package that lies in `folder`, for the Backspins from `backspin` on.
pub fn sign_for(folder: &Path, backspin: &str) {
    let backspin = Version::parse(backspin).expect("a version");
    let proof = Proof::of(folder, backspin).expect("the package reads");
    put(folder, &proof, &signature(&proof));
}

/// Our signature over `proof`.
pub fn signature(proof: &[u8]) -> Vec<u8> {
    by(&PUBLISHED_SEED, &PUBLISHED, proof)
}

pub(super) fn put(folder: &Path, proof: &[u8], signature: &[u8]) {
    fs::write(folder.join(PROOF_FILE), proof).expect("the package can be written");
    fs::write(folder.join(SIGNATURE_FILE), signature).expect("the package can be written");
}

/// The signature over `bytes` with this key pair.
pub(super) fn by(seed: &[u8; 32], public: &Key, bytes: &[u8]) -> Vec<u8> {
    let pair = Ed25519KeyPair::from_seed_and_public_key(seed, public).expect("a key pair");
    pair.sign(bytes).as_ref().to_vec()
}
