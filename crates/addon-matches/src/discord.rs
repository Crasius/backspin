//! Sends a clip to a Discord channel, only when the user picks it in the clip's menu: through the
//! channel's webhook, an address the user makes in Discord and pastes into the add-on's page.
//!
//! - **The address is a key**: whoever has it can post. It is kept in Windows' Credential Manager
//!   and never logged, written to a file or said back.
//! - **The size.** Discord takes files up to [`LARGEST`]. A larger clip is first made smaller by
//!   the recorder's own export worker, as the app's Discord preset does, into a file that is
//!   removed after the upload.
//! - Nothing but the clip and its match's words is sent, and to no other host.

use std::io::{self, BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use bsp_cloud::{KeyStore, http, secret::Secret};
use bsp_ipc::{EXPORT_ARG, ExportFailure, ExportJob, ExportNotice, SoundAsk, VideoAsk};
use bsp_model::clip::VideoCodec;
use bsp_model::settings::{Limit, Picture, RateCap};
use bsp_model::units::{Bitrate, ByteSize};
use ureq::Agent;

/// The name of the key in the store.
const KEY: &str = "matches-discord";
/// The most bytes a server without boosts takes in one file.
const LARGEST: u64 = 10 * 1024 * 1024;
/// What a smaller copy is made for, with room for the container.
const FITTED: ByteSize = ByteSize::from_bytes(9_800_000);
/// `CREATE_NO_WINDOW`.
const NO_WINDOW: u32 = 0x0800_0000;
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

/// Sends the clip at `video` with the message `words`; the sentence for the user, or why not.
/// `folder` takes the job and the smaller copy while it works.
pub fn send(
    video: &Path,
    words: &str,
    folder: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<String, String> {
    let address = kept().ok_or("No Discord channel is set in the add-on's settings.")?;
    let size = std::fs::metadata(video).map_err(|error| format!("The clip: {error}."))?.len();
    let smaller = (size > LARGEST).then(|| folder.join("discord.mp4"));
    let sent = smaller
        .as_ref()
        .map_or(Ok(()), |smaller| {
            let recorder = recorder().ok_or("Backspin's recorder was not found.")?;
            shrink(&recorder, (video, smaller), folder, progress)
        })
        .and_then(|()| {
            let bytes = std::fs::read(smaller.as_deref().unwrap_or(video));
            let bytes = bytes.map_err(|error| format!("The clip: {error}."))?;
            post(&http::agent(true), address.expose(), words, &bytes)
        });
    if let Some(smaller) = smaller {
        remove(&smaller);
    }
    sent.map(|()| "Sent to Discord.".to_owned())
}

/// Makes a copy of `video` at `smaller` that fits, with the export worker of `recorder`.
fn shrink(
    recorder: &Path,
    (video, smaller): (&Path, &Path),
    folder: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), String> {
    remove(smaller);
    let job = ExportJob {
        source: video.to_owned(),
        destination: smaller.to_owned(),
        range: None,
        video: VideoAsk::Preset {
            codec: VideoCodec::H264,
            limit: Limit::Size(FITTED),
            picture: Picture::AsItFits,
            frame_rate: RateCap::AsItFits,
        },
        sound: SoundAsk::Mix { bitrate: Bitrate::from_kbps(128), gains: Vec::new() },
        overlay: None,
    };
    let file = folder.join("discord-job.json");
    let written = job.to_json().map_err(io::Error::from);
    written
        .and_then(|text| std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&file, text)))
        .map_err(|error| format!("The job was not written: {error}."))?;
    let ended = work(recorder, &file, progress);
    remove(&file);
    ended
}

/// Runs the worker `recorder` on the job in `file` to its end.
fn work(recorder: &Path, file: &Path, progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
    let mut command = Command::new(recorder);
    command.arg(EXPORT_ARG).arg(file).creation_flags(NO_WINDOW);
    // Its input stays open while it works: the end of it means cancel.
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut worker = command.spawn().map_err(|error| format!("The export: {error}."))?;
    let mut ended = Err("The smaller copy ended without a result.".to_owned());
    let output = worker.stdout.take().map(BufReader::new);
    for line in output.into_iter().flat_map(BufRead::lines).map_while(Result::ok) {
        match ExportNotice::from_line(&line) {
            Some(ExportNotice::Progress { frames_done, frames, .. }) => {
                progress(frames_done, frames);
            }
            Some(ExportNotice::Done { .. }) => ended = Ok(()),
            Some(ExportNotice::Failed { reason, detail }) => {
                tracing::warn!(?reason, "The smaller copy failed: {detail}");
                ended = Err(match reason {
                    ExportFailure::TooLong => {
                        "The clip is too long for Discord's 10 MB. Shorten it in Trim."
                    }
                    ExportFailure::NoEncoder => {
                        "No hardware encoder is free. Close other programs that record."
                    }
                    _ => "A copy small enough for Discord could not be made.",
                }
                .to_owned());
            }
            Some(ExportNotice::Started { .. }) | None => {}
        }
    }
    worker.wait().map_err(|error| format!("The export: {error}."))?;
    ended
}

/// The recorder's program: two folders above the add-on's (`addons\matches\`).
fn recorder() -> Option<PathBuf> {
    let own = std::env::current_exe().ok()?;
    let base = own.ancestors().nth(3)?;
    Some(base.join(bsp_model::exe::RECORDER)).filter(|exe| exe.is_file())
}

/// Posts the video `bytes` with the message `words` to `address`.
fn post(agent: &Agent, address: &str, words: &str, bytes: &[u8]) -> Result<(), String> {
    // A line no video holds by chance; what it separates ends with the video.
    let line = format!("backspin-{}", bsp_model::ids::ClipId::new(&bsp_model::time::QpcClock));
    // Nobody is notified by a name in a title.
    let message = serde_json::json!({ "content": words, "allowed_mentions": { "parse": [] } });
    let mut body = format!(
        "--{line}\r\nContent-Disposition: form-data; name=\"payload_json\"\r\n\
         Content-Type: application/json\r\n\r\n{message}\r\n--{line}\r\n\
         Content-Disposition: form-data; name=\"files[0]\"; filename=\"clip.mp4\"\r\n\
         Content-Type: video/mp4\r\n\r\n"
    )
    .into_bytes();
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{line}--\r\n").as_bytes());
    let kind = format!("multipart/form-data; boundary={line}");
    let answer = agent.post(address).header("Content-Type", kind).send(&body);
    // The client's own error text could hold the address.
    let answer = answer.map_err(|_| "Discord could not be reached.".to_owned())?;
    match answer.status().as_u16() {
        200..=299 => Ok(()),
        401 | 403 | 404 => {
            Err("Discord does not know the channel's webhook any more. Set a new one.".to_owned())
        }
        413 => Err("The clip is too large for this Discord server.".to_owned()),
        429 => Err("Discord takes no more for now. Try again in a minute.".to_owned()),
        status => Err(format!("Discord did not take the clip (error {status}).")),
    }
}

fn remove(file: &Path) {
    if let Err(error) = std::fs::remove_file(file)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!("{} stays behind: {error}", file.display());
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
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

    /// Run by hand with a recorder's program and a clip: it needs a graphics card's encoder.
    #[test]
    #[ignore = "needs BSP_RECORDER, BSP_CLIP and a hardware encoder"]
    fn a_large_clip_is_made_small_enough() {
        let path = |name| PathBuf::from(std::env::var_os(name).unwrap());
        let folder = std::env::temp_dir().join(format!("bsp-discord-{}", std::process::id()));
        let smaller = folder.join("small.mp4");
        let clip = path("BSP_CLIP");
        shrink(&path("BSP_RECORDER"), (&clip, &smaller), &folder, &mut |_, _| {}).unwrap();
        let (before, after) = (clip.metadata().unwrap().len(), smaller.metadata().unwrap().len());
        println!("{before} to {after} bytes");
        assert!(before > LARGEST && after <= LARGEST, "{before} to {after}");
        std::fs::remove_dir_all(folder).unwrap();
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
        let result = post(&http::agent(false), &address, "Ahri 5/1/7 \"@everyone\"", b"VIDEO");
        (received.join().unwrap(), result)
    }

    #[test]
    fn the_clip_goes_up_with_its_words_and_notifies_nobody() {
        let (request, result) = posted("200 OK");
        assert_eq!(result, Ok(()));
        let text = String::from_utf8(request).unwrap();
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
        let gone = post(&http::agent(false), "http://127.0.0.1:1/hush", "", b"").unwrap_err();
        assert_eq!(gone, "Discord could not be reached.");
    }
}
