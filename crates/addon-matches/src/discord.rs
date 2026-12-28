//! Sends a clip to a Discord channel, only when the user picks it in the clip's menu: through the
//! channel's webhook, an address the user makes in Discord and pastes into the add-on's page.
//!
//! - **The address is a key**: whoever has it can post. It is kept in Windows' Credential Manager
//!   and never logged, written to a file or said back.
//! - **The size.** The user says how large a file the server takes ([`Sending`]). A larger clip is first made smaller by
//!   the recorder's own export worker, as the app's Discord preset does, into a file that is
//!   removed after the upload.
//! - Nothing but the clip and its match's words is sent, and to no other host.

use bsp_i18n::t;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use bsp_cloud::{KeyStore, http, secret::Secret};
use bsp_ipc::VideoAsk;
use bsp_model::clip::VideoCodec;
use bsp_model::settings::{Limit, Picture, RateCap};
use bsp_model::units::ByteSize;
use ureq::{Agent, SendBody};

use crate::export;
use crate::prefs::Sending;

/// The name of the key in the store.
const KEY: &str = "matches-discord";

/// The copy made of a clip for a server that takes `largest` MiB: with room for the container.
pub fn smaller(largest: u32) -> VideoAsk {
    VideoAsk::Preset {
        codec: VideoCodec::H264,
        limit: Limit::Size(ByteSize::from_bytes(u64::from(largest.max(1)) * 980_000)),
        picture: Picture::AsItFits,
        frame_rate: RateCap::AsItFits,
    }
}
/// The hosts a webhook's address may name.
const HOSTS: [&str; 4] = ["discord.com", "discordapp.com", "ptb.discord.com", "canary.discord.com"];

/// The address in `text` when it is one of a Discord webhook.
pub fn address(text: &str) -> Option<Secret> {
    let text = text.trim();
    let (host, path) = text.strip_prefix("https://")?.split_once('/')?;
    let (id, token) = path.strip_prefix("api/webhooks/")?.split_once('/')?;
    let is_token = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    let is_one = HOSTS.contains(&host)
        && !id.is_empty()
        && id.chars().all(|c| c.is_ascii_digit())
        && !token.is_empty()
        && token.chars().all(is_token);
    is_one.then(|| Secret::new(text.to_owned()))
}

pub fn keep(address: &Secret) -> io::Result<()> {
    KeyStore::owner().store_secret(KEY, address)
}

pub fn forget() -> io::Result<()> {
    KeyStore::owner().forget_secret(KEY)
}

fn kept() -> Option<Secret> {
    KeyStore::owner().load_secret(KEY).ok().flatten()
}

/// Whether an address is kept.
pub fn is_set() -> bool {
    kept().is_some()
}

/// Sends the clip at `video`, with the message `words` if the user wants one; the sentence for the user, or why not.
/// `folder` takes the job and the smaller copy while it works.
pub fn send(
    (video, words): (&Path, &str),
    how: Sending,
    folder: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<String, String> {
    let address = kept().ok_or(t!("discord.no_channel"))?;
    let size = std::fs::metadata(video)
        .map_err(|error| t!("discord.clip", error = error.to_string()))?
        .len();
    let smaller = (size > ByteSize::from_mib(how.largest.max(1).into()).as_bytes())
        .then(|| folder.join("discord.mp4"));
    let sent = smaller
        .as_ref()
        .map_or(Ok(()), |smaller| {
            export::copy((video, smaller), self::smaller(how.largest), "discord", progress, &|| {
                true
            })
        })
        .and_then(|()| {
            let file = File::open(smaller.as_deref().unwrap_or(video));
            let file = file.and_then(|file| Ok((file.metadata()?.len(), file)));
            let file = file.map_err(|error| t!("discord.clip", error = error.to_string()))?;
            let words = if how.words { words } else { "" };
            post(&http::agent(true), address.expose(), words, file)
        });
    if let Some(smaller) = smaller {
        export::remove(&smaller);
    }
    sent.map(|()| t!("discord.sent").to_owned())
}

/// Posts the video, its bytes and their number, with the message `words` to `address`. It is read
/// as it goes: a file for a boosted server never lies in memory as a whole.
fn post(
    agent: &Agent,
    address: &str,
    words: &str,
    (length, video): (u64, impl Read),
) -> Result<(), String> {
    // A line no video holds by chance; what it separates ends with the video.
    let line = format!("backspin-{}", bsp_model::ids::ClipId::new(&bsp_model::time::QpcClock));
    // Nobody is notified by a name in a title.
    let message = serde_json::json!({ "content": words, "allowed_mentions": { "parse": [] } });
    let head = format!(
        "--{line}\r\nContent-Disposition: form-data; name=\"payload_json\"\r\n\
         Content-Type: application/json\r\n\r\n{message}\r\n--{line}\r\n\
         Content-Disposition: form-data; name=\"files[0]\"; filename=\"clip.mp4\"\r\n\
         Content-Type: video/mp4\r\n\r\n"
    );
    let tail = format!("\r\n--{line}--\r\n");
    let whole = head.len() as u64 + length + tail.len() as u64;
    let mut body = head.as_bytes().chain(video.take(length)).chain(tail.as_bytes());
    let kind = format!("multipart/form-data; boundary={line}");
    let request = agent.post(address).header("Content-Type", kind);
    let request = request.header("Content-Length", whole.to_string());
    let answer = request.send(SendBody::from_reader(&mut body));
    // The client's own error text could hold the address.
    let answer = answer.map_err(|_| t!("discord.unreachable").to_owned())?;
    match answer.status().as_u16() {
        200..=299 => Ok(()),
        401 | 403 | 404 => Err(t!("discord.unknown").to_owned()),
        413 => Err(t!("discord.too_large").to_owned()),
        429 => Err(t!("discord.wait").to_owned()),
        status => Err(t!("discord.refused", status)),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn only_a_discord_webhook_is_an_address() {
        let good = "https://discord.com/api/webhooks/123/aB-_9";
        assert_eq!(address(&format!("  {good}\n")).unwrap().expose(), good);
        for bad in [
            "",
            "http://discord.com/api/webhooks/123/aB",
            "https://discord.com.evil.example/api/webhooks/123/aB",
            "https://evil.example/discord.com/api/webhooks/123/aB",
            "https://me@discord.com/api/webhooks/123/aB",
            "https://discord.com/api/webhooks/123",
            "https://discord.com/api/webhooks/123/aB/../../other",
            "https://discord.com/api/webhooks/123/aB?wait=1",
        ] {
            assert!(address(bad).is_none(), "{bad}");
        }
    }

    /// What a server on this PC received, which answers with `status`; and what came back.
    fn posted(status: &'static str) -> (Vec<u8>, Result<(), String>) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/api/webhooks/1/hush", server.local_addr().unwrap());
        let received = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let (mut all, mut part) = (Vec::new(), [0; 4096]);
            while !all.ends_with(b"--\r\n") {
                let read = stream.read(&mut part).unwrap();
                all.extend_from_slice(&part[..read]);
            }
            write!(stream, "HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n").unwrap();
            all
        });
        let result =
            post(&http::agent(false), &address, "Ahri 5/1/7 \"@everyone\"", (5, &b"VIDEO"[..]));
        (received.join().unwrap(), result)
    }

    #[test]
    fn the_clip_goes_up_with_its_words_and_notifies_nobody() {
        let (request, result) = posted("200 OK");
        assert_eq!(result, Ok(()));
        let text = String::from_utf8(request).unwrap();
        // The length it says is the length of what came: the video is streamed.
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        let length = head.to_lowercase().split_once("content-length: ").unwrap().1.to_owned();
        assert_eq!(length.lines().next().unwrap(), body.len().to_string());
        assert!(text.starts_with("POST /api/webhooks/1/hush "));
        assert!(text.contains(r#""content":"Ahri 5/1/7 \"@everyone\"""#), "{text}");
        assert!(text.contains(r#""allowed_mentions":{"parse":[]}"#));
        assert!(
            text.contains("filename=\"clip.mp4\"\r\nContent-Type: video/mp4\r\n\r\nVIDEO\r\n--")
        );
    }

    #[test]
    fn a_refusal_says_what_to_do_and_never_the_address() {
        for status in ["404 Not Found", "413 Too Large", "429 Slow", "500 Broken"] {
            let sentence = posted(status).1.unwrap_err();
            assert!(!sentence.contains("hush"), "{sentence}");
        }
        let gone =
            post(&http::agent(false), "http://127.0.0.1:1/hush", "", (0, &b""[..])).unwrap_err();
        assert_eq!(gone, "Discord could not be reached.");
    }

    #[test]
    fn a_boosted_server_takes_a_larger_copy() {
        let size = |largest| match smaller(largest) {
            VideoAsk::Preset { limit: Limit::Size(size), .. } => size.as_bytes(),
            other => panic!("{other:?}"),
        };
        assert_eq!((size(10), size(50)), (9_800_000, 49_000_000));
        assert!(size(0) > 0, "a file edited by hand");
    }
}
