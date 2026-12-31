//! Sends a clip to a Discord channel.

use backspin::prelude::*;

#[derive(Default)]
pub struct Discord;

#[derive(Settings)]
struct Prefs {
    #[setting(placeholder = "https://discord.com/api/webhooks/...")]
    webhook: Secret,
    #[setting(default = true)]
    with_title: bool,
    #[setting(default = Largest::Any)]
    largest: Largest,
}

/// What Discord takes in one message hangs on the server.
#[derive(Choices, Clone, Copy)]
enum Largest {
    Any,
    Level2,
    Level3,
}

impl Largest {
    fn bytes(self) -> u64 {
        match self {
            Self::Any => 10_000_000,
            Self::Level2 => 50_000_000,
            Self::Level3 => 100_000_000,
        }
    }
}

/// What this add-on knows about a clip.
#[fact]
struct Sent {
    at: Time,
}

impl Addon for Discord {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        app.clip_menu(t!("send"), Self::send).group(group::SHARE).needs_video();
        app.card(Self::card);
        app.may_reach("discord.com", t!("may.internet"));
        app.may(Permission::SendClips, t!("may.send_clips"));
    }
}

impl Discord {
    async fn send(&self, clip: Clip) -> Result {
        let prefs = settings::<Prefs>();
        prefs.webhook.ask_if_missing().await?;

        let job = jobs::start(t!("sending"));
        let limit = prefs.largest.bytes();
        let video = if clip.bytes > limit {
            media::portable(&clip).at_most(limit).progress(&job).await?
        } else {
            clip.video()
        };

        let mut message = http::post(&prefs.webhook).file("file", "clip.mp4", video).progress(&job);
        if prefs.with_title && !clip.title.is_empty() {
            message = message.field("content", &clip.title);
        }
        match message.any_status().await?.status() {
            200..=299 => {}
            401 | 404 => bail!(t!("fail.address")),
            413 => bail!(t!("fail.too_large")),
            429 => bail!(t!("fail.too_many")),
            status => bail!(t!("fail.other", code = status.to_string())),
        }

        clip.set_fact(&Sent { at: app::now() });
        app::tell(t!("sent"));
        Ok(())
    }

    fn card(&self, clip: &Clip) -> Option<CardFace> {
        let sent = clip.fact::<Sent>()?;
        let sent_on = t!("sent_on", day = sent.at.day().name());
        Some(CardFace::new().badge(badge(Icon::ARROW_SQUARE_OUT).hint(sent_on)))
    }
}

backspin::export!(Discord);

#[cfg(test)]
mod tests {
    use backspin::test::{TestApp, clip};

    use super::*;

    const HOOK: &str = "https://discord.com/api/webhooks/1/x";

    #[test]
    fn a_clip_goes_to_the_channel_and_says_so() {
        let mut app = TestApp::<Discord>::new();
        app.secret("webhook", HOOK);
        app.answer_http(200, "");
        let ace = app.clip(Clip { title: "Ace".into(), bytes: 4_000_000, ..clip("cs2") });

        app.pick("Send to Discord", [ace]);

        app.assert_no_failure();
        // The add-on never sees the address: the app puts it in.
        assert_eq!(app.requests()[0].url, "{webhook}");
        let hint = &app.card(ace).unwrap().badges[0].hint;
        assert_eq!(hint, "Sent to Discord on Tuesday, 14 November");
    }

    #[test]
    fn the_message_is_the_title_when_the_user_wants_it() {
        let says = |with_title| {
            let mut app = TestApp::<Discord>::new();
            app.settings(&Prefs { with_title, ..Prefs::default() });
            app.secret("webhook", HOOK);
            app.answer_http(200, "");
            let ace = app.clip(Clip { title: "Ace".into(), ..clip("cs2") });
            app.pick("Send to Discord", [ace]);
            app.assert_no_failure();
            app.requests()[0].field("content").map(str::to_owned)
        };
        assert_eq!(says(true).unwrap(), "Ace");
        assert_eq!(says(false), None);
    }

    #[test]
    fn a_clip_too_large_for_the_server_goes_as_a_smaller_copy() {
        let sends = |largest| {
            let mut app = TestApp::<Discord>::new();
            app.settings(&Prefs { largest, ..Prefs::default() });
            app.secret("webhook", HOOK);
            app.answer_http(200, "");
            let ace = app.clip(Clip { bytes: 40_000_000, ..clip("cs2") });
            app.pick("Send to Discord", [ace]);
            app.assert_no_failure();
            app.requests()[0].file("file") == Some(&Media::Clip(ace))
        };
        assert!(!sends(Largest::Any), "a smaller copy");
        assert!(sends(Largest::Level2), "the clip itself");
    }

    #[test]
    fn the_user_is_asked_once_for_each_channel() {
        let mut app = TestApp::<Discord>::new();
        let mut asked_after_a_clip = |channel| {
            app.secret("webhook", &format!("https://discord.com/api/webhooks/{channel}"));
            app.answer_http(200, "");
            let ace = app.clip(clip("cs2"));
            app.pick("Send to Discord", [ace]);
            app.assert_no_failure();
            app.questions().len()
        };
        assert_eq!(asked_after_a_clip("1/x"), 1);
        assert_eq!(asked_after_a_clip("1/x"), 1);
        assert_eq!(asked_after_a_clip("2/y"), 2);
        assert_eq!(asked_after_a_clip("2/y"), 2);
    }

    #[test]
    fn a_no_is_asked_once_and_the_clip_stays_here() {
        let mut app = TestApp::<Discord>::new();
        app.secret("webhook", HOOK);
        app.says_no();
        let ace = app.clip(clip("cs2"));

        app.pick("Send to Discord", [ace]);

        assert_eq!(app.questions(), ["May clips go to {webhook}?"]);
        app.assert_no_failure();
        assert!(app.card(ace).is_none());
    }

    #[test]
    fn a_refusal_is_said_in_one_line() {
        let mut app = TestApp::<Discord>::new();
        app.secret("webhook", HOOK);
        app.answer_http(404, "Unknown Webhook");
        let ace = app.clip(Clip { bytes: 1, ..clip("cs2") });

        app.pick("Send to Discord", [ace]);

        let line = "Discord no longer knows this address. Set a new one in the settings";
        assert_eq!(app.failed(), [line]);
        assert!(app.card(ace).is_none());
        assert!(app.jobs().is_empty(), "nothing is left in the activity list");
    }
}
