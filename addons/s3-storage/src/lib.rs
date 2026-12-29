//! Clips in a bucket of the user's own, at any S3-compatible service: the user says which bucket
//! and which clips, the app uploads them, checks each copy and plays it from there.

use backspin::prelude::*;
use backspin::storage::{Line, Rules, S3, Storage};

#[derive(Default)]
struct S3Storage;

#[derive(Settings)]
struct Prefs {
    /// Endpoint
    /// Your provider's page shows it. Its region is read from it where it names one.
    #[setting(placeholder = "s3.eu-central-003.backblazeb2.com", group = "Where clips go")]
    endpoint: String,
    /// Bucket
    #[setting(placeholder = "my-clips", group = "Where clips go")]
    bucket: String,
    /// Access key ID
    #[setting(group = "Where clips go")]
    key_id: Secret,
    /// Secret access key
    #[setting(group = "Where clips go")]
    key: Secret,
    /// Folder in the bucket
    /// Empty: right in the bucket.
    #[setting(placeholder = "clips", group = "Where clips go")]
    folder: String,
    /// Region
    /// Only when your provider asks for one the endpoint does not name.
    #[setting(placeholder = "us-east-1", group = "Where clips go")]
    region: String,

    /// Clips go after
    #[setting(range = 0..=3650, default = 30, unit = "days", group = "Which clips")]
    after_days: u32,
    /// Clips Backspin made
    #[setting(default = true, group = "Which clips")]
    auto_clips: bool,
    /// Your own clips
    #[setting(default = true, group = "Which clips")]
    own_clips: bool,
    /// Long recordings
    #[setting(group = "Which clips")]
    recordings: bool,
    /// Free the space on this PC
    /// A clip's video leaves this PC once its copy is checked. It plays from the bucket, and you
    /// can bring it back.
    #[setting(group = "Which clips")]
    frees_space: bool,

    /// Limit the upload
    #[setting(group = "Your line")]
    is_limited: bool,
    /// At most
    #[setting(range = 1..=4000, default = 20, unit = "Mbit/s", group = "Your line", needs = "is_limited")]
    most: u32,
    /// Your upload speed
    /// 0: what the speed test finds.
    #[setting(range = 0..=4000, unit = "Mbit/s", group = "Your line")]
    speed: u32,
    /// Only at certain hours
    #[setting(group = "Your line")]
    has_hours: bool,
    /// From
    #[setting(range = 0..=23, default = 1, unit = "o'clock", group = "Your line", needs = "has_hours")]
    from: u32,
    /// Until
    #[setting(range = 0..=23, default = 8, unit = "o'clock", group = "Your line", needs = "has_hours")]
    until: u32,
    /// Also over a metered connection
    #[setting(group = "Your line")]
    metered: bool,
}

/// Amazon wants the bucket in front of the endpoint's name, the others take it behind.
const AMAZON: &str = ".amazonaws.com";

impl Addon for S3Storage {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        app.settings_page("Uploads", Self::page);
        app.storage("Your own cloud storage", Self::storage).icon(Icon::CLOUD);
        app.may(Permission::Storage, "Uploads your clips to the bucket you name");
        app.may(Permission::SendClips, "to upload them");
    }
}

impl S3Storage {
    fn storage(&self) -> Option<Storage> {
        let prefs = settings::<Prefs>();
        if prefs.endpoint.is_empty() || prefs.bucket.is_empty() {
            return None;
        }
        let name = prefs.bucket.clone();
        let bucket = S3 {
            is_bucket_in_host: prefs.endpoint.trim_end_matches('/').ends_with(AMAZON),
            endpoint: prefs.endpoint,
            region: prefs.region,
            bucket: prefs.bucket,
            folder: prefs.folder,
            key_id: prefs.key_id.name(),
            key: prefs.key.name(),
        };
        let hours = prefs.has_hours.then(|| kit_storage::between(prefs.from, prefs.until));
        let line = Line {
            most: prefs.is_limited.then_some(prefs.most),
            speed: (prefs.speed > 0).then_some(prefs.speed),
            metered: prefs.metered,
            hours: hours.flatten(),
        };
        let rules = Rules {
            after_days: prefs.after_days,
            auto_clips: prefs.auto_clips,
            own_clips: prefs.own_clips,
            recordings: prefs.recordings,
            frees_space: prefs.frees_space,
        };
        Some(Storage { rules, line: Some(line), ..Storage::new(name, bucket) })
    }

    fn page(&self) -> View {
        if self.storage().is_none() {
            let how = "Fill in the endpoint, the bucket and its keys on the add-on's page.";
            return empty(Icon::CLOUD, "No bucket yet", how);
        }
        kit_storage::status::<Self>("the bucket", true)
    }
}

backspin::export!(S3Storage);

#[cfg(test)]
mod tests {
    use backspin::contract::op::Op;
    use backspin::contract::place::{Place, Subject};
    use backspin::contract::storage::{StorageOp, Target};
    use backspin::storage::{Check, Doing, Hours, StorageState};
    use backspin::test::TestApp;

    use super::*;

    fn filled() -> Prefs {
        Prefs {
            endpoint: "s3.eu-central-003.backblazeb2.com".into(),
            bucket: "clips".into(),
            ..Prefs::default()
        }
    }

    #[test]
    fn the_bucket_the_rules_and_the_line_are_what_the_user_set() {
        let mut app = TestApp::<S3Storage>::new();
        assert_eq!(app.storage(), None);

        app.settings(&Prefs { is_limited: true, has_hours: true, ..filled() });
        let own = app.storage().unwrap();
        let line =
            Line { most: Some(20), hours: Some(Hours { from: 60, to: 480 }), ..Line::default() };
        assert_eq!(own.line, Some(line));
        let Target::S3(bucket) = own.target else { panic!() };
        // The keys' names, never the keys.
        assert_eq!((bucket.key_id.as_str(), bucket.key.as_str()), ("key_id", "key"));
        assert!(!bucket.is_bucket_in_host);

        app.settings(&Prefs { endpoint: "https://s3.eu-west-1.amazonaws.com/".into(), ..filled() });
        let Target::S3(bucket) = app.storage().unwrap().target else { panic!() };
        assert!(bucket.is_bucket_in_host);
    }

    #[test]
    fn the_page_holds_the_uploads_and_tests_the_line() {
        let mut app = TestApp::<S3Storage>::new();
        app.settings(&filled());
        app.storage_does(StorageState {
            doing: Doing::UpToDate,
            check: Check::Passed { can_delete: true, free: None },
            stored: Some(12),
            speed: Some(45),
            ..StorageState::default()
        });
        let mut page = app.place(&Place::Settings, Subject::None);
        assert!(page.sees("Up to date") && page.sees("12") && page.sees("45"));
        page.click("Pause").click("Test the speed");
        let asked = [StorageOp::Pause(true), StorageOp::Measure].map(Op::Storage);
        assert!(asked.iter().all(|op| app.did().contains(op)));
    }
}
