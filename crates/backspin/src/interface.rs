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
//! [`FaultKind::Missing`], and an add-on that cannot do without says `app.needs::<Tags>()`.

use std::rc::Rc;

use backspin_contract::op::Op;
use backspin_contract::{Blob, try_encode};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::Result;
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
    fn serve(this: Rc<T>, method: &str, args: Blob) -> Option<Calling>;
}

/// Calls a method of another add-on; the code `#[interface]` writes uses it.
#[doc(hidden)]
pub async fn call<A: Serialize, R: DeserializeOwned + 'static>(
    interface: &str,
    method: &str,
    args: A,
) -> Result<R> {
    let (interface, method) = (interface.to_owned(), method.to_owned());
    let args = Blob(try_encode(&args)?);
    run::work(Op::Call { interface, method, args }).await
}

/// The result of a call as bytes; the code `#[interface]` writes uses it.
#[doc(hidden)]
pub fn returned<R: Serialize>(result: Result<R>) -> Result<Blob> {
    Ok(Blob(try_encode(&result?)?))
}
