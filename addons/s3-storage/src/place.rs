//! The card "Where clips go": the provider, the bucket's place, the keys, and "Save and test" with
//! the outcome under it.
//!
//! It keeps what the user types until they save or leave the page. The key fields start empty every
//! time and say whether keys are stored; a save keeps the keys only when both halves were typed. Once
//! the test passed, "Add to library" brings the clips of the bucket back that the library is missing.

use backspin::prelude::*;
use backspin::storage::{self, Bringing, Check, StorageState};

use crate::Prefs;
use crate::bucket::{Bucket, Provider};

/// The bucket the clips go to, and the test that it takes them.
#[component]
pub struct WhereClipsGo {
    bucket: Binding<Bucket>,
    #[default(Form::of(&bucket.get()))]
    form: State<Form>,
    /// "Save and test" was clicked and the test has not ended.
    is_saving: State<bool>,
}

/// What the user types.
#[derive(Clone, Debug)]
pub struct Form {
    /// `None` before the user picked one.
    provider: Option<Provider>,
    typed_bucket: Bucket,
    /// Something stands in the two fields of the key.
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
        // The name the user gave belongs to the bucket before this one.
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

impl Component for WhereClipsGo {
    fn view(&self) -> View {
        let form = self.form.get();
        let prefs = settings::<Prefs>();
        let storage_state = storage::state();
        let mut rows = vec![provider_row(form.provider)];
        if let Some(provider) = form.provider {
            rows.extend(bucket_rows(provider, &form.typed_bucket));
            rows.extend(key_rows(&prefs));
            rows.push(self.connection_row(&form, &prefs, &storage_state));
            rows.extend(self.connection_message(&storage_state));
            if prefs.are_keys_stored() && self.is_set_up() && storage_state.has_passed {
                rows.extend(library_rows(&storage_state));
            }
        }
        section(t!("place.title"), card(rows))
    }
}

impl WhereClipsGo {
    fn is_set_up(&self) -> bool {
        self.bucket.read(Bucket::is_set_up)
    }

    /// "Save and test" or "Test again", and what is missing for it.
    fn connection_row(&self, form: &Form, prefs: &Prefs, storage_state: &StorageState) -> View {
        let is_saved = self.bucket.read(|saved_bucket| form.is_saved(saved_bucket));
        let (label, icon) = if is_saved && !form.has_key_id {
            (t!("test.again"), Icon::ARROW_CLOCKWISE)
        } else {
            (t!("test.save"), Icon::LINK_SIMPLE)
        };
        let missing = form.what_is_missing(prefs.are_keys_stored());
        let is_testing = storage_state.check == Check::Running;
        let mut test_button = button(label)
            .primary()
            .icon(icon)
            .busy(is_testing)
            .keeps([&prefs.key_id, &prefs.key])
            .on_click(Self::save_and_test);
        if missing.is_some() || is_testing {
            test_button = test_button.disabled("");
        }
        setting(t!("place.connection"), test_button).hint(missing.unwrap_or("")).one_line()
    }

    /// What came of "Save and test", or that it comes first.
    fn connection_message(&self, storage_state: &StorageState) -> Option<View> {
        if let Some((words, tone)) = test_outcome(&storage_state.check, self.is_saving.get()) {
            return Some(message(words).tone(tone));
        }
        (!self.is_set_up()).then(|| message(t!("test.first")))
    }

    fn pick_provider(&self, index: usize) {
        if let Some(provider) = Provider::ALL.get(index) {
            self.form.update(|form| form.provider = Some(*provider));
        }
    }

    /// The first line of this list says what to do; the providers follow it.
    fn pick_first_provider(&self, line: usize) {
        if let Some(index) = line.checked_sub(1) {
            self.pick_provider(index);
        }
    }

    fn endpoint_changed(&self, endpoint: String) {
        self.form.update(|form| form.typed_bucket.endpoint = endpoint);
    }

    fn region_changed(&self, region: String) {
        self.form.update(|form| form.typed_bucket.region = region);
    }

    fn bucket_changed(&self, bucket: String) {
        self.form.update(|form| form.typed_bucket.bucket = bucket);
    }

    fn folder_changed(&self, folder: String) {
        self.form.update(|form| form.typed_bucket.folder = folder);
    }

    fn key_id_changed(&self, is_filled: bool) {
        self.form.update(|form| form.has_key_id = is_filled);
    }

    fn key_changed(&self, is_filled: bool) {
        self.form.update(|form| form.has_key = is_filled);
    }

    /// Keeps the form and has the app test it; the typed keys left the page with the click.
    async fn save_and_test(&self) {
        let saved_bucket = self.bucket.get();
        let form = self.form.get();
        if !form.is_saved(&saved_bucket)
            && let Some(typed_bucket) = form.tidy_bucket()
        {
            self.bucket.set(typed_bucket);
        }
        self.form.set(Form::of(&self.bucket.get()));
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
    let provider_list = if let Some(chosen) = chosen {
        let index = Provider::ALL.iter().position(|provider| *provider == chosen);
        select(names, index.unwrap_or(0)).on_change(WhereClipsGo::pick_provider)
    } else {
        let choices = [t!("place.choose_provider")].into_iter().chain(names);
        select(choices, 0).on_change(WhereClipsGo::pick_first_provider)
    };
    setting(t!("place.provider"), provider_list.named(t!("place.provider"))).one_line()
}

/// The endpoint, the region of a provider without a pattern, the bucket and the folder.
fn bucket_rows(provider: Provider, typed_bucket: &Bucket) -> Vec<View> {
    let endpoint = text_field(&typed_bucket.endpoint)
        .placeholder(provider.pattern())
        .named(t!("place.endpoint"))
        .on_change(WhereClipsGo::endpoint_changed);
    let endpoint_note = if provider.names_region() { t!("place.region_read") } else { "" };
    let mut rows = vec![setting(t!("place.endpoint"), endpoint).hint(endpoint_note).one_line()];
    if provider.asks_region() {
        let region = text_field(&typed_bucket.region)
            .placeholder("us-east-1")
            .named(t!("place.region"))
            .on_change(WhereClipsGo::region_changed);
        rows.push(setting(t!("place.region"), region).hint(t!("place.region_note")).one_line());
    }
    let bucket = text_field(&typed_bucket.bucket)
        .placeholder("backspin")
        .named(t!("place.bucket"))
        .on_change(WhereClipsGo::bucket_changed);
    rows.push(setting(t!("place.bucket"), bucket).one_line());
    let folder = text_field(&typed_bucket.folder)
        .placeholder(t!("place.optional"))
        .named(t!("place.folder"))
        .on_change(WhereClipsGo::folder_changed);
    rows.push(setting(t!("place.folder"), folder).hint(t!("place.folder_note")).one_line());
    rows
}

fn key_rows(prefs: &Prefs) -> [View; 2] {
    let stored_note = if prefs.are_keys_stored() { t!("place.keys_stored") } else { "" };
    let key_id = secret_field(&prefs.key_id)
        .shown()
        .named(t!("place.access_key"))
        .on_change(WhereClipsGo::key_id_changed);
    let key =
        secret_field(&prefs.key).named(t!("place.secret_key")).on_change(WhereClipsGo::key_changed);
    [
        setting(t!("place.access_key"), key_id).hint(stored_note).one_line(),
        setting(t!("place.secret_key"), key).hint(t!("place.key_kept")).one_line(),
    ]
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
fn library_rows(storage_state: &StorageState) -> Vec<View> {
    let add_button = button(t!("restore.add")).icon(Icon::PLUS).on_click(WhereClipsGo::add_clips);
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
