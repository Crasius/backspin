//! The page: what the uploads do and where clips go at the left, the rules and the network at the
//! right, once a bucket is set up.
//!
//! **Where clips go** ([`S3Storage::place`]): the provider, the bucket's place, the keys, and "Save
//! and test" with the outcome under it. The form keeps what the user types until they save or leave
//! the page; the key fields start empty every time and say whether keys are stored. A save keeps the
//! keys only when both halves were typed. Once the test passed, "Add to library" brings the clips
//! of the bucket back that the library is missing.

use backspin::prelude::*;
use backspin::storage::{self, Check, StorageState};
use kit_storage::{COLUMN_MIN, network, rules, uploads};

use crate::bucket::{Bucket, Provider};
use crate::{Prefs, S3Storage};

/// What the user types.
#[derive(Clone, Debug)]
pub(crate) struct Form {
    /// `None` before the user picked one.
    provider: Option<Provider>,
    own: Bucket,
    /// Something stands in the fields of the key.
    has_key_id: bool,
    has_key: bool,
}

impl Form {
    fn of(saved: &Bucket) -> Self {
        let provider = saved.is_set_up().then_some(saved.provider);
        Self { provider, own: saved.clone(), has_key_id: false, has_key: false }
    }

    /// The bucket as the form has it. The provider decides where it stands in an address.
    fn bucket(&self) -> Option<Bucket> {
        let provider = self.provider?;
        let is_in_host = provider == Provider::AmazonS3;
        // The user's own name for it was another bucket's.
        Bucket { provider, is_in_host, name: String::new(), ..self.own.clone() }.tidy()
    }

    /// Whether the form holds what is saved.
    fn is_saved(&self, saved: &Bucket) -> bool {
        let same = |own: Bucket| {
            let (name, is_in_host) = (saved.name.clone(), saved.is_in_host);
            Bucket { name, is_in_host, ..own } == *saved
        };
        saved.is_set_up() && self.bucket().is_some_and(same)
    }

    /// Why the form cannot be saved yet, in words; `None` when it can.
    fn missing(&self, are_keys_stored: bool) -> Option<&'static str> {
        let has_keys = are_keys_stored || (self.has_key_id && self.has_key);
        if self.provider.is_none() {
            Some(t!("missing.provider"))
        } else if self.own.endpoint.trim().is_empty() {
            Some(t!("missing.endpoint"))
        } else if self.bucket().is_none() {
            Some(t!("missing.no_region"))
        } else if self.own.bucket.trim().is_empty() {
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
        let own = storage::state();
        let is_set_up = self.bucket.read(Bucket::is_set_up);
        let left = [uploads::card(self, &own, None), self.place(&own)];
        let right = is_set_up.then(|| {
            let mut cards = rules::cards(self, true);
            cards.extend(network::cards(self, &own));
            cards
        });
        columns(COLUMN_MIN, column(left), right.map(column)).on_arrive(Self::arrived)
    }

    fn arrived(&self, is_new: bool) {
        if is_new {
            self.form.set(None);
            self.page.opened();
        }
    }

    fn change(&self, change: impl FnOnce(&mut Form)) {
        let saved = self.bucket.get();
        self.form.update(|form| change(form.get_or_insert_with(|| Form::of(&saved))));
    }

    fn place(&self, own: &StorageState) -> View {
        let saved = self.bucket.get();
        let form = self.form.get().unwrap_or_else(|| Form::of(&saved));
        let prefs = settings::<Prefs>();
        let are_keys_stored = prefs.key_id.is_set() && prefs.key.is_set();
        let mut rows = vec![provider(form.provider)];
        if let Some(provider) = form.provider {
            rows.extend(fields(provider, &form.own));
            rows.extend(keys(&prefs, are_keys_stored));
            rows.extend(self.connection(own, (&form, &saved), &prefs, are_keys_stored));
            if are_keys_stored && saved.is_set_up() && own.has_passed {
                rows.extend(clips_in_bucket(own));
            }
        }
        section(t!("place.title"), card(rows))
    }

    /// "Save and test" or "Test again", and what came of it.
    fn connection(
        &self,
        own: &StorageState,
        (form, saved): (&Form, &Bucket),
        prefs: &Prefs,
        are_keys_stored: bool,
    ) -> Vec<View> {
        let missing = form.missing(are_keys_stored);
        let is_testing = own.check == Check::Running;
        let (label, icon) = if form.is_saved(saved) && !form.has_key_id {
            (t!("test.again"), Icon::ARROW_CLOCKWISE)
        } else {
            (t!("test.save"), Icon::LINK_SIMPLE)
        };
        let button = button(label)
            .primary()
            .icon(icon)
            .busy(is_testing)
            .keeps([&prefs.key_id, &prefs.key])
            .on_click(Self::save);
        let button = if missing.is_some() || is_testing { button.disabled("") } else { button };
        let row = setting(t!("place.connection"), button).hint(missing.unwrap_or("")).one_line();
        let line = match outcome(&own.check, self.is_saving.get()) {
            Some((line, tone)) => Some(message(line).tone(tone)),
            None => (!saved.is_set_up()).then(|| message(t!("test.first"))),
        };
        [Some(row), line].into_iter().flatten().collect()
    }

    /// Keeps the form and has the app test it; the typed keys left the page with the click.
    async fn save(&self) {
        let form = self.form.get().unwrap_or_else(|| Form::of(&self.bucket.get()));
        if let Some(bucket) = form.bucket().filter(|_| !form.is_saved(&self.bucket.get())) {
            self.bucket.set(bucket);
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
fn provider(chosen: Option<Provider>) -> View {
    let lead = usize::from(chosen.is_none());
    let labels = chosen.is_none().then(|| t!("place.choose_provider")).into_iter();
    let labels: Vec<&str> = labels.chain(Provider::ALL.map(Provider::label)).collect();
    let at = chosen.and_then(|own| Provider::ALL.iter().position(|other| *other == own));
    let picked = move |own: &S3Storage, at: usize| {
        if let Some(provider) = at.checked_sub(lead).and_then(|at| Provider::ALL.get(at)) {
            own.change(|form| form.provider = Some(*provider));
        }
    };
    let list = select(labels, at.unwrap_or(0)).named(t!("place.provider")).on_change(picked);
    setting(t!("place.provider"), list).one_line()
}

/// The endpoint, the region of a provider without a pattern, the bucket and the folder.
fn fields(provider: Provider, own: &Bucket) -> Vec<View> {
    let typed = |text: &str, set: fn(&mut Bucket, String)| {
        let changed =
            move |own: &S3Storage, text: String| own.change(|form| set(&mut form.own, text));
        text_field(text).on_change(changed)
    };
    let endpoint = typed(&own.endpoint, |own, text| own.endpoint = text)
        .placeholder(provider.pattern())
        .named(t!("place.endpoint"));
    let note = if provider.names_region() { t!("place.region_read") } else { "" };
    let region = || {
        let field = typed(&own.region, |own, text| own.region = text)
            .placeholder("us-east-1")
            .named(t!("place.region"));
        setting(t!("place.region"), field).hint(t!("place.region_note")).one_line()
    };
    let bucket = typed(&own.bucket, |own, text| own.bucket = text)
        .placeholder("backspin")
        .named(t!("place.bucket"));
    let folder = typed(&own.folder, |own, text| own.folder = text)
        .placeholder(t!("place.optional"))
        .named(t!("place.folder"));
    let rows = [
        Some(setting(t!("place.endpoint"), endpoint).hint(note).one_line()),
        provider.asks_region().then(region),
        Some(setting(t!("place.bucket"), bucket).one_line()),
        Some(setting(t!("place.folder"), folder).hint(t!("place.folder_note")).one_line()),
    ];
    rows.into_iter().flatten().collect()
}

fn keys(prefs: &Prefs, are_stored: bool) -> [View; 2] {
    let stored = if are_stored { t!("place.keys_stored") } else { "" };
    let key_id = secret_field(&prefs.key_id)
        .shown()
        .named(t!("place.access_key"))
        .on_change(|own: &S3Storage, stands: bool| own.change(|form| form.has_key_id = stands));
    let key = secret_field(&prefs.key)
        .named(t!("place.secret_key"))
        .on_change(|own: &S3Storage, stands: bool| own.change(|form| form.has_key = stands));
    [
        setting(t!("place.access_key"), key_id).hint(stored).one_line(),
        setting(t!("place.secret_key"), key).hint(t!("place.key_kept")).one_line(),
    ]
}

/// The line under "Save and test" and its tone; `None` before anything was saved or tested.
fn outcome(check: &Check, is_saving: bool) -> Option<(String, Tone)> {
    let passed = |can_delete: bool| {
        let words = if can_delete { t!("test.passed") } else { t!("test.passed_no_delete") };
        (words.to_owned(), Tone::Good)
    };
    match check {
        Check::Running => Some((t!("test.testing").to_owned(), Tone::Accent)),
        Check::Due => Some((t!("test.saved").to_owned(), Tone::Neutral)),
        _ if is_saving => Some((t!("test.saved").to_owned(), Tone::Neutral)),
        Check::Passed { can_delete, .. } => Some(passed(*can_delete)),
        Check::Failed(why) => Some((t!("test.failed", why), Tone::Bad)),
        Check::None | Check::Newer => None,
    }
}

/// "Add to library" and what it came to. It reads the saved bucket, whatever the form holds.
fn clips_in_bucket(own: &StorageState) -> Vec<View> {
    let far = own.bringing.map(|far| match far.total {
        0 => (t!("restore.reading").to_owned(), None),
        total => {
            #[expect(clippy::cast_precision_loss, reason = "a share of a bar")]
            let part = far.done as f32 / total as f32;
            (t!("restore.progress", done = far.done, total), Some(part))
        }
    });
    let button = button(t!("restore.add"))
        .icon(Icon::PLUS)
        .busy(far.is_some())
        .on_click(S3Storage::add_clips);
    let button = if far.is_some() { button.disabled("") } else { button };
    let hint = far.as_ref().map_or(t!("restore.hint"), |(words, _)| words);
    let mut rows = vec![setting(t!("restore.title"), button).hint(hint).one_line()];
    rows.extend(far.map(|(words, part)| progress(part).named(words)));
    if let Some(brought) = own.brought.as_ref().filter(|_| own.bringing.is_none()) {
        rows.push(if brought.because.is_empty() {
            message(t!("restore.added", count = brought.clips)).tone(Tone::Good)
        } else {
            message(t!("restore.failed", why = &brought.because)).tone(Tone::Bad)
        });
    }
    rows
}
