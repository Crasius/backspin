//! One error for everything, so `?` always works.

use std::fmt;

use backspin_contract::op::{Fault, FaultKind};

/// What a handler returns. An error of a handler the user started is shown to them as one quiet
/// line; the log keeps all of it. With an error type of your own it is `Result<T, Refusal>`.
pub type Result<T = (), E = Error> = std::result::Result<T, E>;

/// An error with the words the user reads first and its causes behind them.
pub struct Error {
    text: String,
    causes: Vec<String>,
    kind: Option<FaultKind>,
}

impl Error {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), causes: Vec::new(), kind: None }
    }

    /// One that says why to whoever called: `Error::of(FaultKind::Missing, "No such match")`.
    pub fn of(kind: FaultKind, text: impl Into<String>) -> Self {
        Self { kind: Some(kind), ..Self::new(text) }
    }

    /// What the user reads.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Everything, for the log.
    pub fn detail(&self) -> String {
        let mut detail = self.text.clone();
        for cause in &self.causes {
            detail.push_str("\n  because ");
            detail.push_str(cause);
        }
        detail
    }

    /// Why an operation of the app failed, when that is what this is.
    pub fn kind(&self) -> Option<FaultKind> {
        self.kind
    }

    /// Whether it is an operation of the app that failed for this reason:
    /// `error.is(FaultKind::Missing)`.
    pub fn is(&self, kind: FaultKind) -> bool {
        self.kind == Some(kind)
    }

    /// The same error behind better words.
    #[must_use]
    pub fn context(mut self, text: impl Into<String>) -> Self {
        self.causes.insert(0, std::mem::replace(&mut self.text, text.into()));
        self
    }

    pub(crate) fn fault(self) -> Fault {
        Fault { kind: self.kind.unwrap_or_default(), text: self.text }
    }
}

impl<E: std::error::Error + 'static> From<E> for Error {
    fn from(error: E) -> Self {
        let any: &(dyn std::error::Error + 'static) = &error;
        let kind = any.downcast_ref::<Fault>().map(|fault| fault.kind);
        let mut causes = Vec::new();
        let mut source = error.source();
        while let Some(cause) = source {
            causes.push(cause.to_string());
            source = cause.source();
        }
        Self { text: error.to_string(), causes, kind }
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.detail())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// `.context("Could not read the match")` on a result or an option.
pub trait Context<T> {
    fn context(self, text: impl Into<String>) -> Result<T>;
}

impl<T, E: Into<Error>> Context<T> for std::result::Result<T, E> {
    fn context(self, text: impl Into<String>) -> Result<T> {
        self.map_err(|error| error.into().context(text))
    }
}

impl<T> Context<T> for Option<T> {
    fn context(self, text: impl Into<String>) -> Result<T> {
        self.ok_or_else(|| Error::new(text))
    }
}

/// Ends the handler with an error, as `throw` does: `bail!("No clip in this match")`,
/// `bail!("{name} is taken")` or, in the user's language, `bail!(t!("fail.taken", name))`.
#[macro_export]
macro_rules! bail {
    ($text:literal $($more:tt)*) => { return Err($crate::Error::new(format!($text $($more)*))) };
    ($text:expr) => { return Err($crate::Error::new($text)) };
}
