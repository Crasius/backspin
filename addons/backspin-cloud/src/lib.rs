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

mod account;
mod links;
mod page;
mod service;

use backspin::prelude::*;
use backspin::storage::{
    Begin, Begun, HeldPart, ObjectAddress, PartAddress, ProvideSigns, Quality, ReadAddress, Signed,
    Signs, Space, Storage, Stored, WhichParts,
};
use kit_storage::Chosen;
use serde::{Deserialize, Serialize};

use account::{Known, Visit, name_of};
use links::Links;
use service::{HOST, STORES, counted, token};

#[derive(Clone, Default)]
pub struct Cloud {
    known: Saved<Known>,
    sharing: Saved<Sharing>,
    links: Saved<Links>,
    /// Which clips go, when and how fast.
    chosen: Saved<Chosen>,
    visit: State<Visit>,
    /// The links that are being made.
    making: State<Vec<links::Sharing>>,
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
        app.on(|own: &Self, _: SettingsChanged| own.has_ended());
        app.on(|own: &Self, _: MenuAsked| own.menu_opened());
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
        spawn(self.clone().rounds());
    }
}

impl Cloud {
    /// Where clips go. Without an account it is closed until the user signs in, so everything that
    /// shows it says so.
    fn storage(&self) -> Option<Storage> {
        let known = self.known.get();
        let account = known.account.clone();
        let seen = known.of_user();
        let is_out = !token().is_set() || self.visit.read(|visit| visit.leaves.is_some());
        let has_trouble = self.visit.read(|visit| !visit.trouble.is_empty());
        let closed = match seen {
            _ if is_out => Some((t!("waits.signed_out"), t!("badge.signed_out"))),
            None if has_trouble => Some((t!("waits.no_answer"), t!("badge.unread"))),
            None => Some((t!("waits.unread"), t!("badge.unread"))),
            Some(seen) if seen.account.running().is_none() => {
                Some((t!("waits.no_plan"), t!("badge.no_plan")))
            }
            Some(_) => None,
        };
        let (closed, waits) = closed.unzip();
        let chosen = self.chosen.get();
        let space = seen.filter(|seen| seen.account.running().is_some()).and_then(|seen| {
            let shortage = self.visit.read(|visit| visit.shortage);
            Some(Space {
                used: seen.storage.used_bytes,
                limit: seen.storage.limit_bytes?,
                is_held: shortage.is_some_and(|own| own.is_held),
            })
        });
        Some(Storage {
            rules: chosen.rules,
            line: Some(chosen.line),
            keeps: self.links.read(|links| links.files(&account)),
            closed: closed.map(str::to_owned),
            waits: waits.unwrap_or_default().to_owned(),
            away: is_out.then(|| t!("waits.away").to_owned()),
            space,
            ..Storage::new(t!("addon.name"), Signed { account })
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
        let ended = service::ended().await?.iter().map(|(_, size)| size).sum();
        let is_held = full.is_held(ended, counted(file.bytes));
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
        self.has_changed();
        Ok(stored)
    }

    async fn give_up(&self, upload: String) -> Result {
        service::give_up(&upload).await
    }

    async fn ended(&self) -> Result<Vec<String>> {
        Ok(service::ended().await?.into_iter().map(|(upload, _)| upload).collect())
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
        self.has_changed();
        Ok(())
    }

    async fn unshare(&self, clip: ClipId, object: String) -> Result {
        self.end_links_of(clip, &object).await
    }
}

backspin::export!(Cloud);

#[cfg(test)]
mod tests;
