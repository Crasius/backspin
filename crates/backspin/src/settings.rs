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
//! `Prefs::default()` has the shipped values, so a test says only what it changes:
//! `app.settings(&Prefs { longest: 30, ..Prefs::default() })`.

use backspin_contract::op::{Answer, Op, Question};
use backspin_contract::package::{Setting, SettingValue};
use backspin_contract::storage::SignIn;
use backspin_contract::view::Choice;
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
    const NAMES: &'static [&'static str];
    #[doc(hidden)]
    fn choices() -> Vec<Choice>;
}

/// The settings as they are now. A view that reads them is drawn again when they change.
pub fn settings<S: Settings>() -> S {
    read(None)
}

/// The settings as they hold for a game: its own values where it has some.
pub fn settings_for<S: Settings>(game: &str) -> S {
    read(Some(game.to_owned()))
}

fn read<S: Settings>(game: Option<String>) -> S {
    let Answer::Settings(Some(Blob(bytes))) = run::ask(Question::Settings { game }) else {
        return S::unchanged();
    };
    decode(&bytes).unwrap_or_else(|error| {
        crate::warn(format!("The settings could not be read, so the shipped ones hold: {error}"));
        S::unchanged()
    })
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

    /// Asks the user for it, if it is not set.
    pub async fn ask_once(&self) -> crate::Result {
        if !self.is_set() {
            run::work_only(Op::SetSecret { name: self.0.clone(), value: None }).await?;
        }
        Ok(())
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
        let values = C::NAMES.iter().map(|&name| name.to_owned()).collect();
        SettingKind::Choice { values, choices: C::choices() }
    }
}
