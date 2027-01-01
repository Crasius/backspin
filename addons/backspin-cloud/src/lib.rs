//! Clips in Backspin Cloud. The user signs in in the browser; the service signs an address for
//! each piece of a clip, this add-on hands the addresses on ([`Signs`]), and the app moves the
//! bytes, checks each copy and plays it from there.
//!
//! | Module | What it is |
//! |---|---|
//! | `service` | the calls of the service, and what a refusal means |
//! | `account` | the sign-in, what the service said last and when it is asked again |
//! | `page` | the page |
//! | `links` | the public links to clips |
//! | `making` | a link while it is made |

mod account;
mod links;
mod making;
mod page;
mod service;

use backspin::prelude::*;
use backspin::storage::{
    Begin, Begun, HeldPart, ObjectAddress, PartAddress, ProvideSigns, Quality, ReadAddress, Signed,
    Signs, Space, Storage, Stored, WhichParts,
};
use kit_storage::Chosen;
use serde::{Deserialize, Serialize};

use account::{AccountState, Known, name_of};
use links::Links;
use making::LinkInMaking;
use service::{HOST, STORES, counted};

#[derive(Clone, Default)]
pub struct Cloud {
    known: Saved<Known>,
    sharing: Saved<Sharing>,
    links: Saved<Links>,
    /// Which clips go, when and how fast.
    chosen: Saved<Chosen>,
    state: State<AccountState>,
    links_in_making: State<Vec<LinkInMaking>>,
}

/// What a link plays unless the user picks another quality.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Sharing {
    quality: Quality,
}

impl Addon for Cloud {
    fn setup(app: &mut Setup<Self>) {
        app.settings_page(t!("page.title"), Self::settings_page)
            .icon(Icon::CLOUD)
            .group(group::UPLOADS);
        app.storage(t!("addon.name"), Self::storage).icon(Icon::CLOUD);
        app.clip_entries(t!("menu.share_link"), Self::link_entries).group(group::SHARE).one_clip();
        app.card(Self::link_badge);
        app.provide::<Signs>();
        app.on(Self::settings_changed);
        app.on(Self::menu_opened);
        app.may(Permission::Storage, t!("may.clips"));
        app.may(Permission::SendClips, t!("may.clips"));
        app.may_reach(HOST, t!("may.network"));
        for store in STORES {
            app.may_reach(store, t!("may.network"));
            app.may_reach(&format!("*.{store}"), t!("may.network"));
        }
        app.rule(Matter::Network, t!("may.network"));
        app.rule(Matter::Clips, t!("may.clips"));
        app.rule(Matter::RemoveVideos, t!("may.remove_videos"));
        app.rule(Matter::Credentials, t!("may.credentials"));
        app.rule(Matter::Background, t!("may.background"));
        app.rule(Matter::Browser, t!("may.browser"));
        app.rule(Matter::GraphicsCard, t!("may.graphics_card"));
    }

    fn started(&self) {
        spawn(self.clone().read_in_rounds());
    }
}

impl Cloud {
    /// Where clips go. Without an account it is closed until the user signs in, so everything that
    /// shows it says so.
    fn storage(&self) -> Option<Storage> {
        let known = self.known.get();
        let chosen = self.chosen.get();
        let account = known.account.clone();
        let (closed, waits) = self.why_closed(&known).unzip();
        Some(Storage {
            rules: chosen.rules,
            line: Some(chosen.line),
            keeps: self.links.read(|links| links.files(&account)),
            closed: closed.map(str::to_owned),
            waits: waits.unwrap_or_default().to_owned(),
            away: (!self.is_signed_in()).then(|| t!("waits.away").to_owned()),
            space: self.space(&known),
            ..Storage::new(t!("addon.name"), Signed { account })
        })
    }

    /// Why nothing can go there now: in a sentence, and in the few words of a badge.
    fn why_closed(&self, known: &Known) -> Option<(&'static str, &'static str)> {
        if !self.is_signed_in() {
            return Some((t!("waits.signed_out"), t!("badge.signed_out")));
        }
        let Some(seen) = known.of_user() else {
            let has_trouble = self.state.read(|state| !state.trouble.is_empty());
            return Some(if has_trouble {
                (t!("waits.no_answer"), t!("badge.no_answer"))
            } else {
                (t!("waits.unread"), t!("badge.unread"))
            });
        };
        let has_plan = seen.account.running().is_some();
        (!has_plan).then(|| (t!("waits.no_plan"), t!("badge.no_plan")))
    }

    /// The space of a plan that runs.
    fn space(&self, known: &Known) -> Option<Space> {
        let seen = known.of_user().filter(|seen| seen.account.running().is_some())?;
        let shortage = self.state.read(|state| state.shortage);
        Some(Space {
            used: seen.storage.used_bytes,
            limit: seen.storage.limit_bytes?,
            is_held: shortage.is_some_and(|shortage| shortage.is_held),
        })
    }
}

impl ProvideSigns for Cloud {
    async fn begin(&self, file: Begin) -> Result<Begun> {
        let full = match service::begin(&file).await? {
            Ok(begun) => return Ok(begun),
            Err(full) => full,
        };
        if file.is_test {
            return Err(Error::of(FaultKind::Full, t!("space.full")));
        }
        let ended_uploads = service::ended_uploads().await?;
        let ended_bytes = ended_uploads.iter().map(|upload| upload.counted_bytes).sum();
        let is_held = full.is_held(ended_bytes, counted(file.bytes));
        self.had_no_room(file.bytes, is_held);
        let words = if is_held { t!("space.held") } else { t!("space.full") };
        Err(Error::of(FaultKind::Full, words))
    }

    async fn held(&self, upload: String) -> Result<Vec<HeldPart>> {
        service::held(&upload).await
    }

    async fn parts(&self, which: WhichParts) -> Result<Vec<PartAddress>> {
        service::parts(&which.upload, &which.numbers).await
    }

    async fn finish(&self, upload: String) -> Result<Stored> {
        let stored = service::finish(&upload).await?;
        self.space_changed();
        Ok(stored)
    }

    async fn give_up(&self, upload: String) -> Result {
        service::give_up(&upload).await
    }

    async fn ended(&self) -> Result<Vec<String>> {
        Ok(service::ended_uploads().await?.into_iter().map(|upload| upload.id).collect())
    }

    async fn look(&self, object: String) -> Result<Stored> {
        service::look(&object).await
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
        let account = service::account().await.map_err(|unread| unread.why)?;
        let account = name_of(&account.email);
        if account != self.known.read(|known| known.account.clone()) {
            return Err(Error::of(FaultKind::Busy, t!("why.other_account")));
        }
        Ok(stored)
    }

    async fn delete(&self, object: String) -> Result {
        self.end_link_of(&object).await?;
        service::delete(&object).await?;
        // The space it held is free: uploads that did not fit may go on.
        self.space_changed();
        Ok(())
    }

    async fn unshare(&self, clip: ClipId, object: String) -> Result {
        self.end_links_of(clip, &object).await
    }
}

backspin::export!(Cloud);

#[cfg(test)]
mod tests;
