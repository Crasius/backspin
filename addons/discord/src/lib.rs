//! Sends a clip to a Discord channel.

use backspin::prelude::*;

#[derive(Default)]
struct Discord;

#[derive(Settings)]
struct Prefs {
    /// Webhook address
    /// In Discord: the channel's settings, Integrations, Webhooks, Copy address.
    #[setting(placeholder = "https://discord.com/api/webhooks/...")]
    webhook: Secret,
    /// Write the clip's title into the message
    #[setting(default = true)]
    with_title: bool,
}

/// What this add-on knows about a clip.
#[fact]
struct Sent {
    at: Time,
}

/// What Discord takes in one message without a boost.
const MOST_BYTES: u64 = 10_000_000;

impl Addon for Discord {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        app.clip_menu("Send to Discord", Self::send).icon(Icon::ARROW_SQUARE_OUT).needs_video();
        app.card(Self::card);
        app.may_reach("discord.com", "to send the clip");
        app.may(Permission::SendClips, "when you pick Send to Discord");
    }
}

impl Discord {
    async fn send(&self, clip: Clip) -> Result {
        let prefs = settings::<Prefs>();
        prefs.webhook.ask_once().await?;
        app::confirm("Send this clip to Discord?", "Everyone in the channel can see it.", "Send").await?;

        let job = jobs::start("Sending to Discord");
        let video = match clip.bytes > MOST_BYTES {
            true => media::portable(&clip).at_most(MOST_BYTES).progress(&job).await?,
            false => clip.video(),
        };
        let mut post = http::post(&prefs.webhook).file("file", "clip.mp4", video).progress(&job);
        if prefs.with_title {
            post = post.field("content", &clip.title);
        }
        post.await?;
        clip.set_fact(&Sent { at: app::now() });
        app::tell("The clip is in your channel");
        Ok(())
    }

    fn card(&self, clip: &Clip) -> Option<CardFace> {
        clip.fact::<Sent>()?;
        Some(CardFace::badge(badge(Icon::ARROW_SQUARE_OUT).hint("Sent to Discord")))
    }
}

backspin::export!(Discord);

#[cfg(test)]
mod tests {
    use backspin::test::{TestApp, clip};

    use super::*;

    #[test]
    fn a_clip_goes_to_the_channel_and_says_so() {
        let mut app = TestApp::<Discord>::new();
        app.secret("webhook");
        app.answer_http(200, "");
        let ace = app.clip(Clip { title: "Ace".into(), bytes: 4_000_000, ..clip("cs2") });

        app.pick("Send to Discord", [ace]);

        assert_eq!(app.failed(), [""; 0]);
        // The add-on never sees the address: the app puts it in.
        assert_eq!(app.requests()[0].url, "{webhook}");
        assert_eq!(app.card(ace).unwrap().badges[0].hint, "Sent to Discord");
    }

    #[test]
    fn nothing_is_sent_when_the_user_says_no() {
        let mut app = TestApp::<Discord>::new();
        app.secret("webhook");
        app.says_no();
        let ace = app.clip(clip("cs2"));

        app.pick("Send to Discord", [ace]);

        assert!(app.requests().is_empty());
        assert!(app.failed().is_empty());
        assert!(app.card(ace).is_none());
    }

    #[test]
    fn a_refusal_is_said_in_one_line() {
        let mut app = TestApp::<Discord>::new();
        app.secret("webhook");
        app.answer_http(404, "Unknown Webhook");
        let ace = app.clip(Clip { bytes: 1, ..clip("cs2") });

        app.pick("Send to Discord", [ace]);

        assert_eq!(app.failed(), ["The server answered 404"]);
        assert!(!app.holds(|op| matches!(op, backspin::contract::op::Op::Job { .. })));
    }
}
