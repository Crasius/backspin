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
    /// Write how the match went into the message
    /// Such as Ahri 5/1/7 · Victory.
    #[setting(default = true)]
    with_match: bool,
    /// Largest file
    /// A larger clip is sent as a smaller copy.
    #[setting(default = Largest::Any)]
    largest: Largest,
}

/// What Discord takes in one message hangs on the server.
#[derive(Choices, Clone, Copy)]
enum Largest {
    /// 10 MB, for every server
    Any,
    /// 50 MB, from boost level 2
    Level2,
    /// 100 MB, from boost level 3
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

        let job = jobs::start("Sending to Discord");
        let largest = prefs.largest.bytes();
        let video = match clip.bytes > largest {
            true => media::portable(&clip).at_most(largest).progress(&job).await?,
            false => clip.video(),
        };
        let mut post = http::post(&prefs.webhook).file("file", "clip.mp4", video).progress(&job);
        let words = message(&clip, &prefs);
        if !words.is_empty() {
            post = post.field("content", &words);
        }
        match post.any_status().await?.status() {
            200..=299 => {}
            401 | 404 => {
                bail!("Discord no longer knows this address. Set a new one in the settings")
            }
            413 => {
                bail!("The clip is too large for this server. Pick a smaller size in the settings")
            }
            429 => bail!("Discord takes no more for now. Try again in a minute"),
            other => bail!("Discord did not take the clip (error {other})"),
        }
        clip.set_fact(&Sent { at: app::now() });
        app::tell("The clip is in your channel");
        Ok(())
    }

    fn card(&self, clip: &Clip) -> Option<CardFace> {
        let sent = clip.fact::<Sent>()?;
        let hint = format!("Sent to Discord on {}", sent.at.day().name());
        Some(CardFace::badge(badge(Icon::ARROW_SQUARE_OUT).hint(hint)))
    }
}

/// What stands above the video.
fn message(clip: &Clip, prefs: &Prefs) -> String {
    let title = prefs.with_title.then(|| clip.title.clone());
    let of = kit_matches::match_of(clip).filter(|_| prefs.with_match).map(kit_matches::told);
    let lines = title.into_iter().chain(of).filter(|line| !line.is_empty());
    lines.collect::<Vec<_>>().join("\n")
}

backspin::export!(Discord);

#[cfg(test)]
mod tests {
    use backspin::contract::op::{Body, Op};
    use backspin::test::{TestApp, clip};
    use kit_matches::sample::in_match;
    use kit_matches::{Kda, Match, Outcome, Thing};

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
        let hint = &app.card(ace).unwrap().badges[0].hint;
        assert_eq!(hint, "Sent to Discord on Tuesday, 14 November");
    }

    #[test]
    fn the_message_says_how_the_match_went() {
        let of = Match {
            who: Thing::new("champion-Ahri", "Ahri"),
            kda: Kda::new(5, 1, 7),
            outcome: Outcome::Won,
            ..Match::default()
        };
        let says = |with_title, with_match| {
            let mut app = TestApp::<Discord>::new();
            app.settings(&Prefs { with_title, with_match, ..Prefs::default() });
            app.secret("webhook");
            app.answer_http(200, "");
            let ace = Clip { title: "Ace".into(), ..clip("league-of-legends") };
            let ace = app.clip(in_match(ace, &of));
            app.pick("Send to Discord", [ace]);
            assert_eq!(app.failed(), [""; 0]);
            match &app.requests()[0].body {
                Body::Form { fields, .. } => fields.clone(),
                other => panic!("no form: {other:?}"),
            }
        };
        assert_eq!(says(true, true)[0].1, "Ace\nAhri 5/1/7 · Victory");
        assert_eq!(says(true, false)[0].1, "Ace");
        assert!(says(false, false).is_empty());
    }

    #[test]
    fn a_clip_too_large_for_the_server_goes_as_a_smaller_copy() {
        let sends = |largest| {
            let mut app = TestApp::<Discord>::new();
            app.settings(&Prefs { largest, ..Prefs::default() });
            app.secret("webhook");
            app.answer_http(200, "");
            let own = app.clip(Clip { bytes: 40_000_000, ..clip("cs2") });
            app.pick("Send to Discord", [own]);
            assert_eq!(app.failed(), [""; 0]);
            match &app.requests()[0].body {
                Body::Form { files, .. } => files[0].file != Media::Clip(own),
                other => panic!("no form: {other:?}"),
            }
        };
        assert!(sends(Largest::Any));
        assert!(!sends(Largest::Level2));
    }

    #[test]
    fn the_user_is_asked_once_for_each_channel() {
        let mut app = TestApp::<Discord>::new();
        let mut asked_after_a_clip = |is_new_channel| {
            if is_new_channel {
                app.secret("webhook");
            }
            app.answer_http(200, "");
            let own = app.clip(clip("cs2"));
            app.pick("Send to Discord", [own]);
            assert_eq!(app.failed(), [""; 0]);
            app.questions().len()
        };
        assert_eq!(asked_after_a_clip(true), 1);
        assert_eq!(asked_after_a_clip(false), 1);
        assert_eq!(asked_after_a_clip(true), 2);
        assert_eq!(asked_after_a_clip(false), 2);
    }

    #[test]
    fn a_no_is_asked_once_and_the_clip_stays_here() {
        let mut app = TestApp::<Discord>::new();
        app.secret("webhook");
        app.says_no();
        let ace = app.clip(clip("cs2"));

        app.pick("Send to Discord", [ace]);

        assert_eq!(app.questions(), ["May clips go to {webhook}?"]);
        assert_eq!(app.failed(), [""; 0]);
        assert!(app.card(ace).is_none());
    }

    #[test]
    fn a_refusal_is_said_in_one_line() {
        let mut app = TestApp::<Discord>::new();
        app.secret("webhook");
        app.answer_http(404, "Unknown Webhook");
        let ace = app.clip(Clip { bytes: 1, ..clip("cs2") });

        app.pick("Send to Discord", [ace]);

        let line = "Discord no longer knows this address. Set a new one in the settings";
        assert_eq!(app.failed(), [line]);
        assert!(app.card(ace).is_none());
        assert!(!app.holds(|op| matches!(op, Op::Job { .. })));
    }
}
