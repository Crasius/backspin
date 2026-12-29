//! Settings from a plain struct: the app draws the page, keeps the values, and an add-on reads
//! them as its own type.
//!
//! ```ignore
//! #[derive(Settings)]
//! struct Prefs {
//!     /// Make a video after each evening
//!     #[setting(default = true)]
//!     by_itself: bool,
//!     /// Longest video
//!     #[setting(range = 15..=300, default = 60, unit = "s", needs = "by_itself")]
//!     longest: u32,
//!     /// Webhook address
//!     #[setting(placeholder = "https://discord.com/api/webhooks/...")]
//!     webhook: Secret,
//! }
//!
//! let prefs = settings::<Prefs>();
//! ```
//!
//! What the user reads is the field's own comment: the first line is its name, the rest says more.
//! An add-on with languages ([`crate::words`]) has it in `locales/en.json` instead, and a comment
//! is a comment again:
//!
//! ```json
//! "settings": {
//!   "by_itself": "Make a video after each evening",
//!   "webhook": { "name": "Webhook address", "hint": "Discord shows it under Channel settings." }
//! },
//! "groups": { "video": "Video" },
//! "choices": { "order": { "best": "The best last", "time": "As they happened" } }
//! ```
//!
//! `unit` and `placeholder` can stand there too. A field, a `group = "video"` or a variant of a
//! `Choices` enum (`Order::Best`) without its word there does not compile.
//!
//! A field marked `per_game` can have another value for a game and for a single clip:
//! `settings_on::<Prefs>(clip)`. One marked `hidden` is on no page of the app and needs no words, for
//! a value your own page changes.
//!
//! `Prefs::default()` has the shipped values, so a test says only what it changes:
//! `app.settings(&Prefs { longest: 30, ..Prefs::default() })`.

use backspin_contract::clip::Clip;
use backspin_contract::message::Level;
pub use backspin_contract::op::SignIn;
use backspin_contract::op::{Answer, Op, Question};
use backspin_contract::package::{
    CLIP_SETTINGS, Setting, SettingChoice, SettingKind, SettingValue, SettingValues,
};
use backspin_contract::{Blob, decode, encode};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::run;

pub use backspin_macros::{Choices, Settings};

/// A struct of settings. Written by `#[derive(Settings)]`.
pub trait Settings: Serialize + DeserializeOwned + 'static {
    #[doc(hidden)]
    fn fields() -> Vec<Setting>;
    /// The values while the user changed none; `Default` gives the same.
    #[doc(hidden)]
    fn unchanged() -> Self;
}

/// The shipped value of a field as the app shows it.
#[doc(hidden)]
pub fn shipped(value: &impl Serialize) -> SettingValue {
    decode(&encode(value)).unwrap_or_default()
}

/// An enum the user picks a variant of. Written by `#[derive(Choices)]`.
pub trait Choices {
    #[doc(hidden)]
    fn choices() -> Vec<SettingChoice>;
}

/// The settings as they are now. A view that reads them is drawn again when they change.
pub fn settings<S: Settings>() -> S {
    read(None)
}

/// The settings as they hold for a game: its own values where it has some.
pub fn settings_for<S: Settings>(game: &str) -> S {
    read(Some(game.to_owned()))
}

/// The settings as they hold for a clip: what the user set for it alone, else for its game, else
/// for all. A layer reads them so (`Setup::overlay`).
pub fn settings_on<S: Settings>(clip: &Clip) -> S {
    let name = format!("{}/{CLIP_SETTINGS}", crate::id());
    let own = clip.facts.get(&name).and_then(|own| decode::<SettingValues>(&own.0).ok());
    let Some(own) = own.filter(|own| !own.is_empty()) else { return settings_for(&clip.game) };
    let mut all: SettingValues =
        asked(Some(clip.game.clone())).and_then(|bytes| decode(&bytes).ok()).unwrap_or_default();
    all.extend(own);
    from_bytes(&encode(&all))
}

fn asked(game: Option<String>) -> Option<Vec<u8>> {
    match run::ask(Question::Settings { game }) {
        Answer::Settings(Some(Blob(bytes))) => Some(bytes),
        _ => None,
    }
}

fn read<S: Settings>(game: Option<String>) -> S {
    asked(game).map_or_else(S::unchanged, |bytes| from_bytes(&bytes))
}

fn from_bytes<S: Settings>(bytes: &[u8]) -> S {
    decode(bytes).unwrap_or_else(|_| read_each(bytes))
}

/// The settings when one of them does not fit any more, as after an update that made a number of
/// a text: that one has its shipped value again, and the others stay as the user set them.
fn read_each<S: Settings>(bytes: &[u8]) -> S {
    let mut said: SettingValues = decode(bytes).unwrap_or_default();
    let fields = S::fields();
    said.retain(|key, value| {
        let alone = SettingValues::from([(key.clone(), value.clone())]);
        let fits = decode::<S>(&encode(&alone)).is_ok();
        if let (false, Some(own)) = (fits, fields.iter().find(|own| own.key == *key)) {
            let (wanted, shipped) = (wanted(&own.kind), &own.default);
            let text = format!(
                "is a setting that holds {wanted}, but {value} was saved; it is {shipped} again, \
                 and the others stay as they are"
            );
            run::say_once(Level::Warning, key, &text);
        }
        fits
    });
    decode(&encode(&said)).unwrap_or_else(|_| S::unchanged())
}

/// What a setting holds, in the words of the log.
fn wanted(kind: &SettingKind) -> String {
    match kind {
        SettingKind::Switch => "yes or no".to_owned(),
        SettingKind::Number { step, .. } if step.fract() == 0.0 => "a whole number".to_owned(),
        SettingKind::Number { .. } => "a number".to_owned(),
        SettingKind::Choice { choices } => {
            let names: Vec<_> = choices.iter().map(|own| own.value.as_str()).collect();
            format!("one of {}", names.join(", "))
        }
        SettingKind::Text { .. }
        | SettingKind::Secret { .. }
        | SettingKind::Folder
        | SettingKind::Key => "text".to_owned(),
    }
}

/// Changes the settings: `change_settings(|prefs: &mut Prefs| prefs.longest = 30)`.
pub fn change_settings<S: Settings>(change: impl FnOnce(&mut S)) {
    let mut own: S = settings();
    change(&mut own);
    if let Some(value) = run::written("The settings", &own) {
        run::order(Op::SaveSettings { game: None, value });
    }
}

/// A secret: a password, a key, an address with a key in it. Windows keeps it; the add-on uses
/// it in a request without ever seeing it (`http::post(&prefs.webhook)`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(pub(crate) String);

impl Secret {
    /// The secret of this name.
    pub fn named(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    /// Whether the user has given it.
    pub fn is_set(&self) -> bool {
        matches!(run::ask(Question::HasSecret(self.0.clone())), Answer::HasSecret(true))
    }

    /// Asks the user to enter it when it is not set, and goes on once it is; when they close the
    /// dialog, the handler ends there.
    pub async fn ask_if_missing(&self) -> crate::Result {
        if !self.is_set() {
            run::work_only(Op::AskSecret { name: self.0.clone() }).await?;
        }
        Ok(())
    }

    /// Forgets it, as when a server no longer knows it: [`Secret::ask_if_missing`] then asks anew.
    pub fn forget(&self) {
        run::order(Op::ForgetSecret { name: self.0.clone() });
    }

    /// The name it is kept under, for a place that takes one: [`crate::storage::S3::key`].
    pub fn name(&self) -> String {
        self.0.clone()
    }

    /// Has the user sign in to a service in the browser. The secret is then the service's token of
    /// the hour, for `.secret_header("Authorization", "Bearer ", &secret)`.
    pub async fn sign_in(&self, service: SignIn) -> crate::Result {
        run::work_only(Op::SignIn(SignIn { secret: self.0.clone(), ..service })).await
    }

    /// Where the browser goes that waits at the end of a sign-in with [`SignIn::leads_on`]: a page
    /// of the service, or none to say that the user can go back to Backspin.
    pub fn lead_on(&self, page: Option<String>) {
        run::order(Op::LeadOn { secret: self.0.clone(), page });
    }

    /// Opens the page of a sign-in that still waits for the browser once more.
    pub fn open_again(&self) {
        run::order(Op::OpenAgain { secret: self.0.clone() });
    }

    /// Ends a sign-in, at the service and here.
    pub async fn sign_out(&self) -> crate::Result {
        run::work_only(Op::SignOut { secret: self.0.clone() }).await
    }

    /// Where it goes in a request: the host puts the secret in its place.
    pub(crate) fn placeholder(&self) -> String {
        format!("{{{}}}", self.0)
    }
}

/// How a type of a field is drawn, for `#[derive(Settings)]`.
#[doc(hidden)]
pub mod draws {
    use backspin_contract::package::SettingKind;

    use super::{Choices, Secret};

    /// What the attributes of a field say.
    #[derive(Default)]
    pub struct Says {
        pub range: Option<(f64, f64)>,
        pub step: Option<f64>,
        pub unit: &'static str,
        pub placeholder: &'static str,
        pub is_folder: bool,
        pub is_key: bool,
    }

    pub trait Draws {
        fn kind(says: &Says) -> SettingKind;
    }

    impl Draws for bool {
        fn kind(_: &Says) -> SettingKind {
            SettingKind::Switch
        }
    }

    impl Draws for String {
        fn kind(says: &Says) -> SettingKind {
            if says.is_folder {
                SettingKind::Folder
            } else if says.is_key {
                SettingKind::Key
            } else {
                SettingKind::Text { placeholder: says.placeholder.to_owned() }
            }
        }
    }

    impl Draws for Secret {
        fn kind(says: &Says) -> SettingKind {
            SettingKind::Secret { placeholder: says.placeholder.to_owned() }
        }
    }

    macro_rules! numbers {
        ($step:literal: $($own:ty)*) => {$(
            impl Draws for $own {
                fn kind(says: &Says) -> SettingKind {
                    let (min, max) = says.range.unwrap_or((0.0, 100.0));
                    let step = says.step.unwrap_or($step);
                    SettingKind::Number { min, max, step, unit: says.unit.to_owned() }
                }
            }
        )*};
    }

    numbers!(1.0: u8 u16 u32 u64 usize i32 i64);
    numbers!(0.1: f32 f64);

    /// An enum with `#[derive(Choices)]`.
    pub fn choice<C: Choices>() -> SettingKind {
        SettingKind::Choice { choices: C::choices() }
    }
}
