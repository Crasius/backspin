//! The page: what the uploads do and where clips go at the left, the rules and the network at the
//! right, once a bucket is set up.
//!
//! **Where clips go** ([`S3Storage::place`]): the provider, the bucket's place, the keys, and "Save
//! and test" with the outcome under it. The form keeps what the user types until they save or leave
//! the page; the key fields start empty every time and say whether keys are stored. A save keeps the
//! keys only when both halves were typed. Once the test passed, "Add to library" brings the clips
//! of the bucket back that the library is missing.

use backspin::prelude::*;
use backspin::storage::{self, Bringing, Check, StorageState};
use kit_storage::{COLUMN_MIN, network, rules, uploads};

use crate::bucket::{Bucket, Provider};
use crate::{Prefs, S3Storage};

/// What the user types.
#[derive(Clone, Debug)]
pub(crate) struct Form {
    /// `None` before the user picked one.
    provider: Option<Provider>,
    typed_bucket: Bucket,
    /// Something stands in the fields of the key.
    has_key_id: bool,
    has_key: bool,
}

impl Form {
    fn of(saved: &Bucket) -> Self {
        let provider = saved.is_set_up().then_some(saved.provider);
        Self { provider, typed_bucket: saved.clone(), has_key_id: false, has_key: false }
    }

    /// The bucket as the form has it. The provider decides where it stands in an address.
    fn tidy_bucket(&self) -> Option<Bucket> {
        let provider = self.provider?;
        let is_in_host = provider == Provider::AmazonS3;
        // The user's own name for it was another bucket's.
        Bucket { provider, is_in_host, name: String::new(), ..self.typed_bucket.clone() }.tidy()
    }

    /// Whether the form holds what is saved.
    fn is_saved(&self, saved: &Bucket) -> bool {
        let Some(typed_bucket) = self.tidy_bucket() else { return false };
        // The form sets these two by itself, so they are no change of the user's.
        let name = saved.name.clone();
        let is_in_host = saved.is_in_host;
        saved.is_set_up() && *saved == Bucket { name, is_in_host, ..typed_bucket }
    }

    /// Why the form cannot be saved yet, in words; `None` when it can.
    fn what_is_missing(&self, are_keys_stored: bool) -> Option<&'static str> {
        let has_keys = are_keys_stored || (self.has_key_id && self.has_key);
        if self.provider.is_none() {
            Some(t!("missing.provider"))
        } else if self.typed_bucket.endpoint.trim().is_empty() {
            Some(t!("missing.endpoint"))
        } else if self.tidy_bucket().is_none() {
            Some(t!("missing.no_region"))
        } else if self.typed_bucket.bucket.trim().is_empty() {
            Some(t!("missing.bucket"))
        } else if !has_keys {
            Some(t!("missing.keys"))
        } else {
            None
        }
    }
}

impl S3Storage {
    pub(crate) fn page(&self) -> View {
        let storage_state = storage::state();
        let left = column((uploads::card(self, &storage_state, None), self.place(&storage_state)));
        let is_set_up = self.bucket.read(Bucket::is_set_up);
        let right = is_set_up
            .then(|| column((rules::cards(self, true), network::cards(self, &storage_state))));
        columns(COLUMN_MIN, left, right).on_arrive(Self::arrived)
    }

    /// "Where clips go".
    fn place(&self, storage_state: &StorageState) -> View {
        let saved_bucket = self.bucket.get();
        let form = self.form.get().unwrap_or_else(|| Form::of(&saved_bucket));
        let prefs = settings::<Prefs>();
        let mut rows = vec![provider_row(form.provider)];
        if let Some(provider) = form.provider {
            rows.extend(bucket_rows(provider, &form.typed_bucket));
            rows.extend(keys(&prefs, prefs.are_keys_stored()));
            rows.push(connection_row(&form, &saved_bucket, &prefs, storage_state));
            rows.extend(self.connection_message(&saved_bucket, storage_state));
            if prefs.are_keys_stored() && saved_bucket.is_set_up() && storage_state.has_passed {
                rows.extend(clips_in_bucket(storage_state));
            }
        }
        section(t!("place.title"), card(rows))
    }

    /// What came of "Save and test", or that it comes first.
    fn connection_message(
        &self,
        saved_bucket: &Bucket,
        storage_state: &StorageState,
    ) -> Option<View> {
        if let Some((words, tone)) = test_outcome(&storage_state.check, self.is_saving.get()) {
            return Some(message(words).tone(tone));
        }
        (!saved_bucket.is_set_up()).then(|| message(t!("test.first")))
    }

    fn arrived(&self, is_new: bool) {
        if is_new {
            self.form.set(None);
            self.page.opened();
        }
    }

    fn change_form(&self, change: impl FnOnce(&mut Form)) {
        let saved_bucket = self.bucket.get();
        self.form.update(|form| change(form.get_or_insert_with(|| Form::of(&saved_bucket))));
    }

    fn pick_provider(&self, index: usize) {
        if let Some(provider) = Provider::ALL.get(index) {
            self.change_form(|form| form.provider = Some(*provider));
        }
    }

    fn key_id_changed(&self, is_filled: bool) {
        self.change_form(|form| form.has_key_id = is_filled);
    }

    fn key_changed(&self, is_filled: bool) {
        self.change_form(|form| form.has_key = is_filled);
    }

    /// Keeps the form and has the app test it; the typed keys left the page with the click.
    async fn save(&self) {
        let saved_bucket = self.bucket.get();
        let form = self.form.get().unwrap_or_else(|| Form::of(&saved_bucket));
        if !form.is_saved(&saved_bucket)
            && let Some(typed_bucket) = form.tidy_bucket()
        {
            self.bucket.set(typed_bucket);
        }
        self.form.set(None);
        self.is_saving.set(true);
        // What it came to stands on the page.
        let _on_the_page = storage::check().await;
        self.is_saving.set(false);
    }

    async fn add_clips(&self) {
        // What it came to stands on the page.
        let _on_the_page = storage::bring_back().await;
    }
}

/// The provider's row. Before a pick the list leads with what to do.
fn provider_row(chosen: Option<Provider>) -> View {
    let names = Provider::ALL.map(Provider::label);
    let list = if let Some(chosen) = chosen {
        let index = Provider::ALL.iter().position(|provider| *provider == chosen);
        select(names, index.unwrap_or(0)).on_change(S3Storage::pick_provider)
    } else {
        let choices = [t!("place.choose_provider")].into_iter().chain(names);
        select(choices, 0).on_change(|addon: &S3Storage, choice: usize| {
            if let Some(index) = choice.checked_sub(1) {
                addon.pick_provider(index);
            }
        })
    };
    setting(t!("place.provider"), list.named(t!("place.provider"))).one_line()
}

/// The endpoint, the region of a provider without a pattern, the bucket and the folder.
fn bucket_rows(provider: Provider, typed_bucket: &Bucket) -> Vec<View> {
    let endpoint = bucket_field(&typed_bucket.endpoint, |bucket, text| bucket.endpoint = text)
        .placeholder(provider.pattern())
        .named(t!("place.endpoint"));
    let endpoint_note = if provider.names_region() { t!("place.region_read") } else { "" };
    let mut rows = vec![setting(t!("place.endpoint"), endpoint).hint(endpoint_note).one_line()];
    if provider.asks_region() {
        let region = bucket_field(&typed_bucket.region, |bucket, text| bucket.region = text)
            .placeholder("us-east-1")
            .named(t!("place.region"));
        rows.push(setting(t!("place.region"), region).hint(t!("place.region_note")).one_line());
    }
    let bucket = bucket_field(&typed_bucket.bucket, |bucket, text| bucket.bucket = text)
        .placeholder("backspin")
        .named(t!("place.bucket"));
    rows.push(setting(t!("place.bucket"), bucket).one_line());
    let folder = bucket_field(&typed_bucket.folder, |bucket, text| bucket.folder = text)
        .placeholder(t!("place.optional"))
        .named(t!("place.folder"));
    rows.push(setting(t!("place.folder"), folder).hint(t!("place.folder_note")).one_line());
    rows
}

/// A text field of the form. `set` puts what the user types into the bucket.
fn bucket_field(text: &str, set: fn(&mut Bucket, String)) -> View<String> {
    text_field(text).on_change(move |addon: &S3Storage, text: String| {
        addon.change_form(|form| set(&mut form.typed_bucket, text));
    })
}

fn keys(prefs: &Prefs, are_stored: bool) -> [View; 2] {
    let stored_note = if are_stored { t!("place.keys_stored") } else { "" };
    let key_id = secret_field(&prefs.key_id)
        .shown()
        .named(t!("place.access_key"))
        .on_change(S3Storage::key_id_changed);
    let key =
        secret_field(&prefs.key).named(t!("place.secret_key")).on_change(S3Storage::key_changed);
    [
        setting(t!("place.access_key"), key_id).hint(stored_note).one_line(),
        setting(t!("place.secret_key"), key).hint(t!("place.key_kept")).one_line(),
    ]
}

/// "Save and test" or "Test again", and what is missing for it.
fn connection_row(
    form: &Form,
    saved_bucket: &Bucket,
    prefs: &Prefs,
    storage_state: &StorageState,
) -> View {
    let missing = form.what_is_missing(prefs.are_keys_stored());
    let is_testing = storage_state.check == Check::Running;
    let (label, icon) = if form.is_saved(saved_bucket) && !form.has_key_id {
        (t!("test.again"), Icon::ARROW_CLOCKWISE)
    } else {
        (t!("test.save"), Icon::LINK_SIMPLE)
    };
    let mut test_button = button(label)
        .primary()
        .icon(icon)
        .busy(is_testing)
        .keeps([&prefs.key_id, &prefs.key])
        .on_click(S3Storage::save);
    if missing.is_some() || is_testing {
        test_button = test_button.disabled("");
    }
    setting(t!("place.connection"), test_button).hint(missing.unwrap_or("")).one_line()
}

/// The line under "Save and test" and its tone; `None` before anything was saved or tested.
fn test_outcome(check: &Check, is_saving: bool) -> Option<(String, Tone)> {
    match check {
        Check::Running => Some((t!("test.testing").to_owned(), Tone::Accent)),
        Check::Due => Some((t!("test.saved").to_owned(), Tone::Neutral)),
        _ if is_saving => Some((t!("test.saved").to_owned(), Tone::Neutral)),
        Check::Passed { can_delete: true, .. } => Some((t!("test.passed").to_owned(), Tone::Good)),
        Check::Passed { can_delete: false, .. } => {
            Some((t!("test.passed_no_delete").to_owned(), Tone::Good))
        }
        Check::Failed(why) => Some((t!("test.failed", why), Tone::Bad)),
        Check::None | Check::Newer => None,
    }
}

/// "Add to library" and what it came to. It reads the saved bucket, whatever the form holds.
fn clips_in_bucket(storage_state: &StorageState) -> Vec<View> {
    let add_button = button(t!("restore.add")).icon(Icon::PLUS).on_click(S3Storage::add_clips);
    if let Some(bringing) = storage_state.bringing {
        let (words, part) = bringing_progress(bringing);
        let busy_button = add_button.busy(true).disabled("");
        return vec![
            setting(t!("restore.title"), busy_button).hint(&words).one_line(),
            progress(part).named(words),
        ];
    }
    let add_row = setting(t!("restore.title"), add_button).hint(t!("restore.hint")).one_line();
    let mut rows = vec![add_row];
    if let Some(brought) = &storage_state.brought {
        rows.push(if brought.because.is_empty() {
            message(t!("restore.added", count = brought.clips)).tone(Tone::Good)
        } else {
            message(t!("restore.failed", why = &brought.because)).tone(Tone::Bad)
        });
    }
    rows
}

/// How far the clips are on their way into the library, in words and from 0 to 1. The share is
/// `None` while the bucket is still read.
fn bringing_progress(bringing: Bringing) -> (String, Option<f32>) {
    let Bringing { done, total } = bringing;
    if total == 0 {
        return (t!("restore.reading").to_owned(), None);
    }
    #[expect(clippy::cast_precision_loss, reason = "a share of a bar")]
    let part = done as f32 / total as f32;
    (t!("restore.progress", done, total), Some(part))
}
