//! The service's answers as the add-on reads them. A field the add-on does not use is not named
//! here; one the service adds later changes nothing.

use bsp_model::time::WallTime;
use chrono::DateTime;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// What the smallest object counts, in the service's own accounting.
pub(crate) const LEAST_COUNTED: u64 = 65_536;

/// `size` as the service counts it against the plan.
pub(crate) fn counted(size: u64) -> u64 {
    size.max(LEAST_COUNTED)
}

/// Who is signed in, and the plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Account {
    pub(crate) email: String,
    /// `None` when the account never had one.
    pub(crate) plan: Option<Plan>,
    /// The account's page, for the browser.
    #[serde(rename = "accountPage")]
    pub(crate) page: String,
}

impl Account {
    /// A plan runs: clips may go up.
    pub(crate) fn has_running_plan(&self) -> bool {
        self.plan.as_ref().is_some_and(|plan| plan.status != PlanStatus::Ended)
    }

    /// Clips may be shared by a link: a running plan that includes it.
    pub(crate) fn can_share(&self) -> bool {
        self.has_running_plan() && self.plan.as_ref().is_some_and(|plan| plan.can_share)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Plan {
    pub(crate) gigabytes: u64,
    pub(crate) status: PlanStatus,
    /// Clips may be shared by a link; a service that does not say so shares none.
    #[serde(default)]
    pub(crate) can_share: bool,
}

/// A link the service just made or changed. The address opens the clip to whoever has it: this
/// type has no `Debug`.
#[derive(Deserialize)]
pub(crate) struct Shared {
    pub(crate) id: String,
    pub(crate) url: String,
}

/// A link of the account, as the list of them names it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ShareRow {
    pub(crate) id: String,
    /// The object it plays.
    pub(crate) object_id: String,
    pub(crate) url: String,
    #[serde(default)]
    pub(crate) blocked: bool,
}

#[derive(Deserialize)]
pub(crate) struct ShareList {
    pub(crate) shares: Vec<ShareRow>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum PlanStatus {
    Active,
    /// The last payment failed; the plan still runs.
    PaymentFailed,
    Ended,
}

/// The space.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Storage {
    /// What counts against the limit: the stored objects and the unfinished uploads.
    pub(crate) used_bytes: u64,
    /// `None` without a running plan.
    pub(crate) limit_bytes: Option<u64>,
    /// When the clips are deleted because the plan ended.
    #[serde(deserialize_with = "moment", serialize_with = "spelt")]
    pub(crate) deletion_at: Option<WallTime>,
}

/// A timestamp of the service (RFC 3339), or none.
fn moment<'de, D: Deserializer<'de>>(from: D) -> Result<Option<WallTime>, D::Error> {
    let text = Option::<String>::deserialize(from)?;
    text.map(|text| {
        DateTime::parse_from_rfc3339(&text)
            .map(|at| WallTime::from_unix_millis(at.timestamp_millis()))
            .map_err(serde::de::Error::custom)
    })
    .transpose()
}

/// The same as the service spells it.
#[expect(clippy::ref_option, reason = "serde hands it so")]
fn spelt<S: Serializer>(at: &Option<WallTime>, to: S) -> Result<S::Ok, S::Error> {
    at.and_then(|at| DateTime::from_timestamp_millis(at.as_unix_millis()))
        .map(|at| at.to_rfc3339())
        .serialize(to)
}

/// An upload that began.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Begun {
    pub(crate) id: String,
    pub(crate) part_count: u32,
}

/// An upload that has not finished.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Unfinished {
    pub(crate) id: String,
    pub(crate) size: u64,
    /// Its time ran out: it only holds space until it is cleared.
    pub(crate) ended: bool,
}

#[derive(Debug, Deserialize)]
pub(crate) struct UnfinishedList {
    pub(crate) uploads: Vec<Unfinished>,
}

/// Where one part goes. The address is signed, so it is a secret: this type has no `Debug`.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PartAddress {
    pub(crate) part_number: u32,
    pub(crate) length: u64,
    pub(crate) url: String,
}

#[derive(Deserialize)]
pub(crate) struct PartAddresses {
    pub(crate) parts: Vec<PartAddress>,
}

/// A part the store holds.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HeldPart {
    pub(crate) part_number: u32,
    pub(crate) size: u64,
    pub(crate) etag: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct HeldParts {
    pub(crate) parts: Vec<HeldPart>,
}

/// A stored object.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Stored {
    pub(crate) id: String,
    /// What the upload called it, such as `Game/clip.mp4`; a label, not unique.
    pub(crate) name: String,
    pub(crate) size: u64,
    pub(crate) etag: String,
    #[serde(default, deserialize_with = "moment")]
    pub(crate) created_at: Option<WallTime>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct StoredPage {
    pub(crate) objects: Vec<Stored>,
    pub(crate) next: Option<String>,
}

/// Where a small object is read from, one of many. The address is signed, so it is a secret: this
/// type has no `Debug`.
#[derive(Deserialize)]
pub(crate) struct ObjectAddress {
    pub(crate) id: String,
    pub(crate) url: String,
    pub(crate) size: u64,
}

#[derive(Deserialize)]
pub(crate) struct ObjectAddresses {
    pub(crate) objects: Vec<ObjectAddress>,
}

/// Where an object is read from. The address is signed, so it is a secret: this type has no
/// `Debug`.
#[derive(Clone, Deserialize)]
pub(crate) struct ReadAddress {
    pub(crate) url: String,
    pub(crate) size: u64,
    pub(crate) etag: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_contracts_storage_example_reads() {
        let storage: Storage = serde_json::from_str(
            r#"{"usedBytes":5,"storedBytes":5,"reservedBytes":0,"limitBytes":null,
            "deletionAt":"2027-01-18T12:00:00+00:00"}"#,
        )
        .unwrap();
        assert_eq!(storage.deletion_at, Some(WallTime::from_unix_millis(1_800_273_600_000)));
    }

    /// An older service does not name the ability; an ended plan has none.
    #[test]
    fn only_a_running_plan_that_says_so_shares() {
        let can_share = |plan: &str| {
            let text = format!(r#"{{"email":"ada@example.com","plan":{plan},"accountPage":""}}"#);
            serde_json::from_str::<Account>(&text).unwrap().can_share()
        };
        assert!(!can_share("null"));
        assert!(!can_share(r#"{"gigabytes":250,"status":"Active"}"#));
        assert!(!can_share(r#"{"gigabytes":250,"status":"Ended","canShare":true}"#));
        assert!(can_share(r#"{"gigabytes":250,"status":"Active","canShare":true}"#));
    }
}
