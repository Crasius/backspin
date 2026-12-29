//! A request to a server, and its answer.

use serde::{Deserialize, Serialize};

use super::Media;
use crate::clip::{Span, secs};
use crate::{Blob, is_default};

/// A request over HTTPS (or to a loopback port that was declared).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<(String, String)>,
    #[serde(skip_serializing_if = "is_default")]
    pub body: Body,
    /// Headers and addresses with a secret in them: `{name}` stands for the secret, and the
    /// host puts it in when it sends.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<String>,
    /// The one root certificate (PEM) a server on this PC (`https://127.0.0.1:..`) must chain to,
    /// for a program that signs its own. Refused for any other host.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    /// How long the server may take to begin its answer once it has the whole request;
    /// [`HttpRequest::WAIT`] when nothing is said.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout: Option<Span>,
}

impl HttpRequest {
    pub const WAIT: Span = secs(30);

    /// What a field of the form it sends holds.
    pub fn field(&self, name: &str) -> Option<&str> {
        let Body::Form { fields, .. } = &self.body else { return None };
        fields.iter().find(|(own, _)| own == name).map(|(_, value)| value.as_str())
    }

    /// The file in a field of the form it sends.
    pub fn file(&self, field: &str) -> Option<&Media> {
        let Body::Form { files, .. } = &self.body else { return None };
        files.iter().find(|own| own.field == field).map(|own| &own.file)
    }
}

/// What a request sends. A clip's file is read and sent by the host and never enters the add-on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Body {
    #[default]
    None,
    Bytes(Blob),
    File(Media),
    /// `multipart/form-data`: fields by name, then files.
    Form {
        fields: Vec<(String, String)>,
        files: Vec<FormFile>,
    },
}

/// A file in a form ([`Body::Form`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FormFile {
    /// The field it fills.
    pub field: String,
    /// What the server is told it is called.
    pub name: String,
    pub file: Media,
}

/// Answers at any status; an error is only a request that got no answer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HttpReply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Blob,
}
