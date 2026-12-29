//! Ids that stay stable across renames and restarts.

use std::fmt;
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::time::{Clock, Timestamp, WallTime};

/// One long recording, while it runs: a stop names the one it means, so a late one never ends or
/// starts another. It stays the same when the recording goes on in a new file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RecordingId(pub u64);

/// The id of a clip or recording, written into its sidecar when it is saved. The library keys
/// its index, caches and the user's labels by it, so renaming or moving the file keeps them.
/// 128 bits: the wall time in ms, the QPC time and a process-wide counter, mixed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClipId(u128);

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

impl ClipId {
    /// A new id from the clock; two calls in one process never return the same id.
    pub fn new(clock: &dyn Clock) -> Self {
        Self::from_parts(clock.wall_now(), clock.now(), SEQUENCE.fetch_add(1, Ordering::Relaxed))
    }

    fn from_parts(wall: WallTime, qpc: Timestamp, seq: u64) -> Self {
        let hi = wall.as_unix_millis().cast_unsigned();
        let mixed = splitmix64(seq ^ u64::from(std::process::id()));
        let lo = splitmix64(qpc.as_hns().cast_unsigned() ^ mixed);
        Self((u128::from(hi) << 64) | u128::from(lo))
    }

    pub const fn from_u128(raw: u128) -> Self {
        Self(raw)
    }

    pub const fn as_u128(self) -> u128 {
        self.0
    }
}

fn splitmix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// 32 lowercase hex digits.
impl fmt::Display for ClipId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:032x}", self.0)
    }
}

impl FromStr for ClipId {
    type Err = std::num::ParseIntError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        u128::from_str_radix(s, 16).map(Self)
    }
}

impl Serialize for ClipId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for ClipId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::ManualClock;

    #[test]
    fn ids_are_unique_and_round_trip_through_text() {
        let clock =
            ManualClock::new(Timestamp::from_hns(5), WallTime::from_unix_millis(1_700_000_000_000));
        let a = ClipId::new(&clock);
        let b = ClipId::new(&clock);
        assert_ne!(a, b);
        assert_eq!(a.to_string().parse::<ClipId>().unwrap(), a);
        let json = serde_json::to_string(&a).unwrap();
        assert_eq!(serde_json::from_str::<ClipId>(&json).unwrap(), a);
    }
}
