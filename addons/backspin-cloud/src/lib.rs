//! Clips in Backspin Cloud. The user signs in in the browser; the service signs an address for
//! each piece of a clip, this add-on hands the addresses on ([`Signs`]), and the app moves the
//! bytes, checks each copy and plays it from there.

mod links;
mod service;

use backspin::prelude::*;
use backspin::storage::{
    Begin, Begun, HeldPart, Line, ObjectAddress, PartAddress, ProvideSigns, ReadAddress, Rules,
    Signed, Signs, Space as Used, Storage, Stored, WhichParts,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use links::Links;
use service::{HOST, STORES, token};

#[derive(Default)]
struct Cloud {
    known: Saved<Known>,
    links: Saved<Links>,
    /// The clips a link is being made for.
    making: State<Vec<ClipId>>,
}

/// The account as the service said it last. It stays after a sign-out, because the clips do.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Known {
    email: String,
    /// The account's page, for the browser.
    page: String,
    /// The plan's size while one runs.
    gigabytes: Option<u64>,
    has_failed_payment: bool,
    /// Whether the plan includes public links.
    can_share: bool,
    used: u64,
    limit: u64,
    /// The day the clips are deleted because the plan ended.
    ends: String,
}

#[derive(Settings)]
struct Prefs {
    /// Clips go after
    #[setting(range = 0..=3650, default = 30, unit = "days", group = "Which clips")]
    after_days: u32,
    /// Clips Backspin made
    #[setting(default = true, group = "Which clips")]
    auto_clips: bool,
    /// Your own clips
    #[setting(default = true, group = "Which clips")]
    own_clips: bool,
    /// Long recordings
    #[setting(group = "Which clips")]
    recordings: bool,
    /// Free the space on this PC
    /// A clip's video leaves this PC once its copy is checked. It plays from Backspin Cloud while
    /// your plan runs, and you can bring it back.
    #[setting(group = "Which clips")]
    frees_space: bool,

    /// Limit the upload
    #[setting(group = "Your line")]
    is_limited: bool,
    /// At most
    #[setting(range = 1..=4000, default = 20, unit = "Mbit/s", group = "Your line", needs = "is_limited")]
    most: u32,
    /// Your upload speed
    /// 0: what the speed test finds.
    #[setting(range = 0..=4000, unit = "Mbit/s", group = "Your line")]
    speed: u32,
    /// Only at certain hours
    #[setting(group = "Your line")]
    has_hours: bool,
    /// From
    #[setting(range = 0..=23, default = 1, unit = "o'clock", group = "Your line", needs = "has_hours")]
    from: u32,
    /// Until
    #[setting(range = 0..=23, default = 8, unit = "o'clock", group = "Your line", needs = "has_hours")]
    until: u32,
    /// Also over a metered connection
    #[setting(group = "Your line")]
    metered: bool,
}

impl Addon for Cloud {
    fn setup(app: &mut Setup<Self>) {
        app.settings::<Prefs>();
        app.settings_page("Your account", Self::page);
        app.storage("Backspin Cloud", Self::storage).icon(Icon::CLOUD);
        app.quick("Backspin Cloud", Self::room);
        app.clip_entries("Links", Self::link_entries);
        app.card(Self::link_badge);
        app.provide::<Signs>();
        app.may(Permission::Storage, "Uploads your clips to your account");
        app.may(Permission::SendClips, "to upload them");
        app.may_reach(HOST, "to sign you in and to keep your clips");
        for store in STORES {
            app.may_reach(store, "where your clips lie, in the EU");
            app.may_reach(&format!("*.{store}"), "where your clips lie, in the EU");
        }
    }

    fn started(&self) {
        if token().is_set() {
            spawn(refresh(self.known.clone(), self.links.clone()));
        }
    }
}

/// Asks the service for the account and its links.
async fn refresh(known: Saved<Known>, links: Saved<Links>) -> Result {
    look(known.clone()).await?;
    let known = known.get();
    if known.can_share {
        links::refresh(links, name_of(&known.email)).await?;
    }
    Ok(())
}

/// Asks the service for the account and its space.
async fn look(known: Saved<Known>) -> Result {
    let account = service::account().await?;
    let room = service::room().await?;
    let plan = account.plan.filter(|plan| plan.status != "Ended");
    known.set(Known {
        email: account.email,
        page: account.page,
        has_failed_payment: plan.as_ref().is_some_and(|plan| plan.status == "PaymentFailed"),
        can_share: plan.as_ref().is_some_and(|plan| plan.can_share),
        gigabytes: plan.map(|plan| plan.gigabytes),
        used: room.used_bytes,
        limit: room.limit_bytes.unwrap_or_default(),
        ends: room.deletion_at.and_then(|at| Some(at.get(..10)?.to_owned())).unwrap_or_default(),
    });
    Ok(())
}

/// The name the copies of this account are known by: 16 bytes of the address's SHA-256, so a file
/// beside a clip names no one.
fn name_of(email: &str) -> String {
    format!("account-{}", short_digest(email.trim().to_lowercase().as_bytes()))
}

fn short_digest(bytes: &[u8]) -> String {
    let mut first = [0; 16];
    first.copy_from_slice(&Sha256::digest(bytes)[..16]);
    format!("{:032x}", u128::from_be_bytes(first))
}

impl Cloud {
    fn storage(&self) -> Option<Storage> {
        let known = self.known.get();
        if known.email.is_empty() {
            return None;
        }
        let closed = if !token().is_set() {
            Some("Sign in to Backspin Cloud first")
        } else if known.gigabytes.is_none() {
            Some("Choose a plan first")
        } else {
            None
        };
        let prefs = settings::<Prefs>();
        let hours = prefs.has_hours.then(|| kit_storage::between(prefs.from, prefs.until));
        let line = Line {
            most: prefs.is_limited.then_some(prefs.most),
            speed: (prefs.speed > 0).then_some(prefs.speed),
            metered: prefs.metered,
            hours: hours.flatten(),
        };
        let rules = Rules {
            after_days: prefs.after_days,
            auto_clips: prefs.auto_clips,
            own_clips: prefs.own_clips,
            recordings: prefs.recordings,
            frees_space: prefs.frees_space,
        };
        let space = Used { used: known.used, limit: known.limit };
        let account = name_of(&known.email);
        Some(Storage {
            rules,
            keeps: self.links.read(|links| links.files(&account)),
            line: Some(line),
            closed: closed.map(str::to_owned),
            space: (known.limit > 0).then_some(space),
            ..Storage::new("Backspin Cloud", Signed { account })
        })
    }

    fn page(&self) -> View {
        let known = self.known.get();
        if !token().is_set() {
            let more = "Your clips move there by themselves and play from there.";
            return column((
                empty(Icon::CLOUD, "Sign in to keep your clips in Backspin Cloud", more),
                button("Sign in").primary().on_click(Self::sign_in),
            ))
            .align(Align::Center);
        }
        column((
            card((
                row((
                    column((heading(&known.email), plan(&known))),
                    spacer(),
                    button("Your account").on_click(Self::open_account),
                    button("Sign out").quiet().on_click(Self::sign_out),
                )),
                (known.limit > 0).then(|| space(&known)),
            )),
            known.gigabytes.map(|_| kit_storage::status::<Self>("Backspin Cloud", true)),
        ))
    }

    async fn sign_in(&self) -> Result {
        token().sign_in(service::sign_in()).await?;
        refresh(self.known.clone(), self.links.clone()).await
    }

    /// The space, for the quick settings.
    fn room(&self) -> Option<View> {
        let known = self.known.get();
        (token().is_set() && known.limit > 0).then(|| space(&known))
    }

    async fn sign_out(&self) -> Result {
        app::confirm(
            "Sign out of Backspin Cloud?",
            "Your clips stay there. They play again once you sign in.",
            "Sign out",
        )
        .await?;
        token().sign_out().await
    }

    /// Only a page of the service itself.
    fn open_account(&self) {
        let page = self.known.get().page;
        if service::is_own_page(&page) {
            app::open_url(page);
        }
    }
}

fn plan(known: &Known) -> View {
    match known.gigabytes {
        Some(gigabytes) if known.has_failed_payment => {
            small(format!("{gigabytes} GB. The last payment failed.")).tone(Tone::Warning)
        }
        Some(gigabytes) => small(format!("{gigabytes} GB in Backspin Cloud")),
        None if known.ends.is_empty() => small("No plan yet"),
        None => {
            let until = &known.ends;
            small(format!("Your plan ended. Your clips play until {until}, then they are deleted."))
                .tone(Tone::Warning)
        }
    }
}

#[expect(clippy::cast_precision_loss, reason = "a bar on the screen")]
fn space(known: &Known) -> View {
    let (used, limit) = (known.used, known.limit);
    let words = format!("{} of {} used", kit_storage::size(used), kit_storage::size(limit));
    column((progress((used as f32 / limit as f32).min(1.0)), small(words).number()))
}

impl ProvideSigns for Cloud {
    async fn begin(&self, file: Begin) -> Result<Begun> {
        let begun = service::begin(&file).await;
        if begun.as_ref().is_err_and(|error| error.kind() == Some(FaultKind::Full)) {
            spawn(look(self.known.clone()));
        }
        begun
    }

    async fn held(&self, upload: String) -> Result<Vec<HeldPart>> {
        service::held(&upload).await
    }

    async fn parts(&self, which: WhichParts) -> Result<Vec<PartAddress>> {
        service::parts(&which.upload, &which.numbers).await
    }

    async fn finish(&self, upload: String) -> Result<Stored> {
        let stored = service::finish(&upload).await?;
        self.known.update(|known| known.used += stored.bytes);
        Ok(stored)
    }

    async fn give_up(&self, upload: String) -> Result {
        service::give_up(&upload).await
    }

    async fn ended(&self) -> Result<Vec<String>> {
        service::ended().await
    }

    async fn read(&self, object: String) -> Result<ReadAddress> {
        service::read(&object).await
    }

    async fn reads(&self, objects: Vec<String>) -> Result<Vec<ObjectAddress>> {
        service::reads(&objects).await
    }

    async fn list(&self) -> Result<Vec<Stored>> {
        let stored = service::list().await?;
        // Asked after the list: that of another account, signed in meanwhile, judges no clip here.
        if service::account().await?.email != self.known.get().email {
            return Err(Error::of(FaultKind::Busy, "Another account is signed in"));
        }
        Ok(stored)
    }

    async fn delete(&self, object: String) -> Result {
        self.end_link_of(&object).await?;
        service::delete(&object).await?;
        // The space it held is free: uploads that did not fit may go on.
        look(self.known.clone()).await
    }
}

backspin::export!(Cloud);

#[cfg(test)]
mod tests;
