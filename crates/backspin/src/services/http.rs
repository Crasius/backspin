//! The internet, for the hosts `setup` asked for.
//!
//! ```ignore
//! let matches: Vec<Match> = http::get("https://example.com/matches").await?.json()?;
//!
//! http::post(&prefs.webhook)                    // an address kept as a secret
//!     .field("content", &clip.title)
//!     .file("file", "clip.mp4", clip.video())   // read and sent by the app
//!     .await?;
//! ```
//!
//! An answer of 400 and above is an error. [`Request::any_status`] turns that off.

use std::future::{Future, IntoFuture};
use std::pin::Pin;

use backspin_contract::clip::Span;
use backspin_contract::op::{Body, FormFile, HttpReply, HttpRequest, Op, host_of};
use backspin_contract::{Blob, answer};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::{Error, Result};
use crate::jobs::Progress;
use crate::media::File;
use crate::run;
use crate::settings::Secret;
use crate::words::t;

/// An address: words, or a secret that holds one.
pub trait Address {
    #[doc(hidden)]
    fn into_address(self) -> (String, Option<Secret>);
}

impl Address for &str {
    fn into_address(self) -> (String, Option<Secret>) {
        (self.to_owned(), None)
    }
}

impl Address for String {
    fn into_address(self) -> (String, Option<Secret>) {
        (self, None)
    }
}

impl Address for &String {
    fn into_address(self) -> (String, Option<Secret>) {
        (self.clone(), None)
    }
}

impl Address for &Secret {
    fn into_address(self) -> (String, Option<Secret>) {
        (self.placeholder(), Some(self.clone()))
    }
}

pub fn get(address: impl Address) -> Request {
    Request::new("GET", address)
}

pub fn post(address: impl Address) -> Request {
    Request::new("POST", address)
}

pub fn put(address: impl Address) -> Request {
    Request::new("PUT", address)
}

pub fn delete(address: impl Address) -> Request {
    Request::new("DELETE", address)
}

/// A request; `.await` sends it.
#[must_use = "`.await` sends it"]
pub struct Request {
    asked: HttpRequest,
    fields: Vec<(String, String)>,
    files: Vec<FormFile>,
    /// What is sent stays until it was.
    held: Vec<File>,
    takes_any_status: bool,
    shown: Option<Progress>,
    error: Option<Error>,
}

impl Request {
    fn new(method: &str, address: impl Address) -> Self {
        let (url, secret) = address.into_address();
        let secrets = secret.into_iter().map(|secret| secret.0).collect();
        let method = method.to_owned();
        let request = HttpRequest { method, url, secrets, ..HttpRequest::default() };
        Self {
            asked: request,
            fields: Vec::new(),
            files: Vec::new(),
            held: Vec::new(),
            takes_any_status: false,
            shown: None,
            error: None,
        }
    }

    pub fn header(mut self, name: &str, value: impl Into<String>) -> Self {
        self.asked.headers.push((name.to_owned(), value.into()));
        self
    }

    /// A header with a secret in it: `.secret_header("Authorization", "Bearer ", &prefs.token)`.
    pub fn secret_header(mut self, name: &str, before: &str, secret: &Secret) -> Self {
        self.asked.secrets.push(secret.0.clone());
        self.header(name, format!("{before}{}", secret.placeholder()))
    }

    /// Trusts this one root certificate (PEM) and no other: for a program on this PC that signs its
    /// own, `http::get("https://127.0.0.1:2999/..")`.
    pub fn root(mut self, pem: impl Into<String>) -> Self {
        self.asked.root = Some(pem.into());
        self
    }

    /// How long the server may take to begin its answer, 30 seconds unless you say something else:
    /// `.timeout(secs(3))` for a program on this PC that may not be there.
    pub fn timeout(mut self, longest: Span) -> Self {
        self.asked.timeout = Some(longest);
        self
    }

    /// Sends a value as JSON.
    pub fn json(mut self, value: &impl Serialize) -> Self {
        match serde_json::to_vec(value) {
            Ok(bytes) => self.asked.body = Body::Bytes(Blob(bytes)),
            Err(error) => self.error = Some(error.into()),
        }
        self.header("Content-Type", "application/json")
    }

    /// Sends bytes as they are.
    pub fn bytes(mut self, bytes: Vec<u8>) -> Self {
        self.asked.body = Body::Bytes(Blob(bytes));
        self
    }

    /// Sends one file as the whole body.
    pub fn body(mut self, file: impl Into<File>) -> Self {
        let file = file.into();
        self.asked.body = Body::File(file.media.clone());
        self.held.push(file);
        self
    }

    /// A field of a form.
    pub fn field(mut self, name: &str, value: impl Into<String>) -> Self {
        self.fields.push((name.to_owned(), value.into()));
        self
    }

    /// A file of a form.
    pub fn file(mut self, name: &str, file_name: &str, file: impl Into<File>) -> Self {
        let held = file.into();
        let (field, name, file) = (name.to_owned(), file_name.to_owned(), held.media.clone());
        self.files.push(FormFile { field, name, file });
        self.held.push(held);
        self
    }

    /// Shows how far it is: in a `&job`, in a view by its `&State<f32>`, or in both, `(&job, &self.part)`.
    pub fn progress(mut self, shown: impl Into<Progress>) -> Self {
        self.shown = Some(shown.into());
        self
    }

    /// Takes an answer of 400 and above too, instead of ending with an error: for a word of your own to a
    /// key that is wrong (`401`) or a file that is too large (`413`), by [`Reply::status`].
    pub fn any_status(mut self) -> Self {
        self.takes_any_status = true;
        self
    }

    async fn send(mut self) -> Result<Reply> {
        if let Some(error) = self.error {
            return Err(error);
        }
        if !self.fields.is_empty() || !self.files.is_empty() {
            self.asked.body = Body::Form { fields: self.fields, files: self.files };
        }
        let host = if self.asked.secrets.is_empty() {
            host_of(&self.asked.url).unwrap_or_else(|| "The server".to_owned())
        } else {
            t!("http.the_server").to_owned()
        };
        let sent = run::work(Op::Http(self.asked), answer::REPLY);
        let reply = Reply(sent.with_progress(self.shown).await?);
        if !self.takes_any_status && reply.status() >= 400 {
            let answer = Error::new(reply.text());
            return Err(answer.context(t!("http.answered", host, status = reply.status())));
        }
        Ok(reply)
    }
}

impl IntoFuture for Request {
    type Output = Result<Reply>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output>>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(self.send())
    }
}

/// What a server answered.
#[derive(Clone, Debug)]
pub struct Reply(HttpReply);

impl Reply {
    pub fn status(&self) -> u16 {
        self.0.status
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        let own = self.0.headers.iter().find(|(own, _)| own.eq_ignore_ascii_case(name));
        own.map(|(_, value)| value.as_str())
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0.body.0
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.body.0).into_owned()
    }

    /// The JSON of the answer as a type.
    pub fn json<T: DeserializeOwned>(&self) -> Result<T> {
        let read = serde_json::from_slice(&self.0.body.0);
        read.map_err(|error| Error::from(error).context(t!("http.other_form")))
    }
}
