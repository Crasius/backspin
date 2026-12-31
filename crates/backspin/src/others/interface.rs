//! Interfaces: what one add-on can do for others.
//!
//! ```ignore
//! // A small crate of its own, which both sides use:
//! #[interface("backspin.tags/1")]
//! pub trait Tags {
//!     /// Puts words on a clip.
//!     async fn add(&self, clip: ClipId, words: Vec<String>) -> Result;
//! }
//!
//! // Who can do it:
//! app.provide::<Tags>();
//! impl ProvideTags for Organise { async fn add(&self, clip: ClipId, words: Vec<String>) -> Result { .. } }
//!
//! // Who wants it done:
//! Tags.add(clip.id, vec!["ace".into()]).await?;
//! ```
//!
//! `Tags` is then a name for whoever provides it. When nobody does, a call fails with
//! [`FaultKind::Missing`], and an add-on that cannot do without says `app.needs_interface::<Tags>()`.

use std::rc::Rc;

use backspin_contract::op::Op;
use backspin_contract::{Blob, decode, try_encode};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::{Context, Error, Result};
use crate::run::{self, Calling};

pub use backspin_contract::op::FaultKind;
pub use backspin_macros::interface;

/// An interface by its name. Written by `#[interface]`.
pub trait Interface: 'static {
    const NAME: &'static str;
}

/// Something that can answer the calls of an interface. Written by `#[interface]`.
pub trait Provide<T>: Interface {
    #[doc(hidden)]
    fn serve(this: Rc<T>, asked: Asked) -> Option<Calling>;
}

/// A call as it arrives, for the code `#[interface]` writes.
#[doc(hidden)]
pub struct Asked {
    pub interface: String,
    pub method: String,
    pub args: Blob,
    pub shape: u64,
}

impl Asked {
    /// Its arguments, when the caller was built for the method of this `shape`. Two types can look
    /// the same as bytes, a `Time` and a `Span`, so the bytes alone would not tell.
    pub fn read<A: DeserializeOwned>(&self, shape: u64) -> Result<A> {
        let older = || another_version(&self.interface, &self.method);
        if self.shape != 0 && self.shape != shape {
            return Err(Error::new(older()));
        }
        decode(&self.args.0).context(older())
    }
}

fn another_version(interface: &str, method: &str) -> String {
    format!("{interface}: `{method}` was built for another version")
}

/// Calls a method of another add-on; the code `#[interface]` writes uses it.
#[doc(hidden)]
pub async fn call<A: Serialize, R: DeserializeOwned>(
    interface: &str,
    method: &str,
    shape: u64,
    args: A,
) -> Result<R> {
    let older = another_version(interface, method);
    let (interface, method) = (interface.to_owned(), method.to_owned());
    let args = Blob(try_encode(&args)?);
    let answer = run::call(Op::Call { interface, method, args, shape }).await?;
    decode(&answer.0).context(older)
}

/// The result of a call as bytes; the code `#[interface]` writes uses it.
#[doc(hidden)]
pub fn returned<R: Serialize>(result: Result<R>) -> Result<Blob> {
    Ok(Blob(try_encode(&result?)?))
}
