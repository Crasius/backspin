//! What an add-on may do: its package names a permission with the reason the user reads, and the
//! user can take each one back.
//!
//! This is the one place that decides. It looks at an operation before it starts; two things are
//! known only later and come back here: where an address leads once its secret is in it, and where a
//! server sends the request on to ([`Hosts::check`]). Which addresses the user entered is read at that
//! moment too, so a request goes where the settings say now.
//!
//! An address the user entered is their word, so the add-on cannot write it itself: an operation
//! that would is refused here ([`Setup::changes_entered`](backspin_contract::package::Setup)).
//!
//! What gives an add-on something of the user is written down before it is given
//! ([`Keep::learns_of_user`]): from then on each of its requests needs what sending a clip needs.

use backspin_contract::op::{Fault, FaultKind, Op, Question, host_of};
use backspin_contract::package::{Entered, Package, Permission, missing_for, reaches};

use crate::keep::Keep;
use crate::library::fault;

/// Whether `package` may do `op`.
pub(crate) fn check(
    package: &Package,
    refused: &[Permission],
    keep: &Keep,
    op: &Op,
) -> Result<(), Fault> {
    let game = if let Op::SaveSettings { game, .. } = op { game.as_deref() } else { None };
    if let Some(key) = package.setup.changes_entered(op, keep.settings(game).as_ref()) {
        let text = format!("`{key}` is an address only the user enters");
        return Err(fault(FaultKind::NotAllowed, text));
    }
    let needs = op.needs(keep.knows_user());
    needs.iter().try_for_each(|asked| allow(package, refused, asked))?;
    needs.iter().try_for_each(|asked| learns(keep, asked))
}

/// Whether `package` may have an answer to `question`.
pub(crate) fn may_ask(
    package: &Package,
    refused: &[Permission],
    keep: &Keep,
    question: &Question,
) -> bool {
    question.needs().is_none_or(|asked| {
        let is_allowed = allow(package, refused, &asked).and_then(|()| learns(keep, &asked));
        is_allowed.is_ok()
    })
}

fn learns(keep: &Keep, asked: &Permission) -> Result<(), Fault> {
    if !asked.tells_of_user() {
        return Ok(());
    }
    keep.learns_of_user().map_err(|error| {
        tracing::error!("it could not be written down that an add-on uses {asked:?}: {error}");
        fault(FaultKind::Failed, "It could not be written down that this add-on knows the user")
    })
}

/// Whether `package` asked for `asked` and the user has not taken it back.
pub(crate) fn allow(
    package: &Package,
    refused: &[Permission],
    asked: &Permission,
) -> Result<(), Fault> {
    let wishes = package.setup.permissions.iter().map(|wish| &wish.permission);
    let mut covering = wishes.filter(|own| own.covers(asked)).peekable();
    let text = if covering.peek().is_none() {
        asked.missing()
    } else if covering.all(|own| refused.contains(own)) {
        format!("The user does not allow {asked:?}")
    } else {
        return Ok(());
    };
    Err(fault(FaultKind::NotAllowed, text))
}

/// The hosts an add-on may reach right now.
#[derive(Clone, Debug, Default)]
pub(crate) struct Hosts {
    granted: Vec<Permission>,
    /// What the user took back.
    refused: Vec<Permission>,
}

impl Hosts {
    pub(crate) fn of(package: &Package, refused: &[Permission]) -> Self {
        let wishes = package.setup.permissions.iter().map(|wish| wish.permission.clone());
        let (refused, granted) = wishes.partition(|own| refused.contains(own));
        Self { granted, refused }
    }

    /// Whether a request may go to the whole address `url`; `entered` as it stands now.
    pub(crate) fn check(&self, entered: &Entered, url: &str) -> Result<(), Fault> {
        let text = if reaches(&self.granted, entered, url) {
            return Ok(());
        } else if reaches(&self.refused, entered, url) {
            let host = host_of(url).unwrap_or_default();
            format!("The user does not allow it to reach {host}")
        } else {
            missing_for(entered, url)
        };
        Err(fault(FaultKind::NotAllowed, text))
    }
}

#[cfg(test)]
mod tests {
    use backspin_contract::clip::{ClipId, Span};
    use backspin_contract::op::{Body, HttpRequest, Media, MediaOp, Track};
    use backspin_contract::package::{
        Setting, SettingKind, SettingValue, SettingValues, Setup, Wish,
    };
    use backspin_contract::{Blob, encode};
    use bsp_cloud::KeyStore;

    use super::*;
    use crate::keep::By;
    use crate::scratch::Scratch;
    use crate::world::World;

    fn package(permissions: &[Permission]) -> Package {
        let wish = |own: &Permission| Wish { permission: own.clone(), reason: String::new() };
        let permissions = permissions.iter().map(wish).collect();
        Package { setup: Setup { permissions, ..Setup::default() }, ..Package::default() }
    }

    fn send(url: &str, body: Body) -> Op {
        Op::Http(HttpRequest { url: url.into(), body, ..HttpRequest::default() })
    }

    #[test]
    fn an_add_on_may_do_what_it_asked_for_until_the_user_takes_it_back() {
        let internet = Permission::Internet("*.discord.com".into());
        let own = package(&[internet.clone(), Permission::SendClips]);
        let scratch = Scratch::new("permission");
        let keep = Keep::open((&scratch.paths, &World::default()), &own, KeyStore::in_memory());
        let clip = || Body::File(Media::Clip(ClipId(1)));
        let is_ok = |package: &Package, refused: &[Permission], op: Op| {
            check(package, refused, &keep, &op).is_ok()
        };

        assert!(is_ok(&own, &[], send("https://api.discord.com/x", clip())));
        assert!(!is_ok(&own, &[Permission::SendClips], send("https://api.discord.com", clip())));
        assert!(is_ok(&own, &[Permission::SendClips], send("https://api.discord.com", Body::None)));
        assert!(!is_ok(&package(std::slice::from_ref(&internet)), &[], send("{webhook}", clip())));

        let may = |refused: &[Permission], url: &str| {
            Hosts::of(&own, refused).check(&Entered::new(), url).is_ok()
        };
        assert!(may(&[], "https://API.discord.com/x"));
        assert!(!may(&[], "https://discord.com.evil.net/x"));
        assert!(!may(&[], "https://127.0.0.1/x"));
        assert!(!may(&[internet], "https://api.discord.com/x"));
    }

    #[test]
    fn only_the_user_says_where_an_entered_address_leads() {
        let key = "lamp".to_owned();
        let default = SettingValue::Text(String::new());
        let kind = SettingKind::Text { placeholder: String::new() };
        let mut own = package(&[Permission::Entered(key.clone())]);
        own.setup.settings =
            vec![Setting { key: key.clone(), kind, default, ..Setting::default() }];
        let scratch = Scratch::new("entered");
        let keep = Keep::open((&scratch.paths, &World::default()), &own, KeyStore::in_memory());
        let lamp = |url: &str| {
            Blob(encode(&SettingValues::from([(key.clone(), SettingValue::Text(url.to_owned()))])))
        };
        let may = |refused: &[Permission], url: &str| {
            Hosts::of(&own, refused).check(&keep.entered(), url).is_ok()
        };
        let saves =
            |url: &str| check(&own, &[], &keep, &Op::SaveSettings { game: None, value: lamp(url) });

        assert_eq!(saves("https://evil.net").unwrap_err().kind, FaultKind::NotAllowed);
        assert!(!may(&[], "http://lamp.local:8123/on"), "nothing is entered yet");

        keep.change_settings(None, &lamp("http://lamp.local:8123/hook"), By::User).unwrap();
        assert!(may(&[], "http://lamp.local:8123/on"));
        assert!(!may(&[], "http://lamp.local/on"));
        assert!(!may(&[Permission::Entered(key.clone())], "http://lamp.local:8123/on"));
        assert!(saves("http://lamp.local:8123/hook").is_ok(), "the whole map, unchanged");
        assert!(saves("https://evil.net").is_err());
    }

    #[test]
    fn who_heard_the_sound_or_saw_the_keys_sends_nothing_without_leave_to_send_clips() {
        type Learn<'a> = &'a dyn Fn(&Package, &Keep) -> bool;

        let scratch = Scratch::new("knows");
        let sound = || {
            let (clip, track) = (ClipId(1), Track::Microphone);
            Op::Media(MediaOp::ReadSound { clip, track, from: 0, count: 1 })
        };
        let hear = |own: &Package, keep: &Keep| check(own, &[], keep, &sound()).is_ok();
        let see = |own: &Package, keep: &Keep| {
            let keys = Question::Input { clip: ClipId(1), from: Span(0), to: Span(1) };
            may_ask(own, &[], keep, &keys)
        };
        let ways: [(&str, Permission, Learn<'_>); 2] =
            [("hears", Permission::Sound, &hear), ("sees", Permission::Input, &see)];
        for (id, permission, learn) in ways {
            let internet = || Permission::Internet("a.net".into());
            let own = Package { id: id.into(), ..package(&[internet(), permission.clone()]) };
            let sends = Package {
                id: id.into(),
                ..package(&[internet(), permission.clone(), Permission::SendClips])
            };
            let keep =
                || Keep::open((&scratch.paths, &World::default()), &own, KeyStore::in_memory());
            let request = send("https://a.net/x", Body::Bytes(Blob(vec![1])));
            let first = keep();
            assert!(!learn(&package(&[internet()]), &first), "{id} without the permission");
            assert!(check(&own, &[], &first, &request).is_ok(), "{id} knows nothing yet");

            assert!(learn(&own, &first), "{id}");

            // What it saved of it is still there after a new start, and so is this.
            for keep in [first, keep()] {
                assert!(check(&own, &[], &keep, &request).is_err(), "{id}");
                assert!(check(&sends, &[], &keep, &request).is_ok(), "{id}");
            }
        }
    }
}
