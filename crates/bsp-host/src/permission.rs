//! What an add-on may do: its package names a permission with the reason the user reads, and the
//! user can take each one back.
//!
//! This is the one place that decides. It looks at an operation before it starts; two things are
//! known only later and come back here: the host an address leads to once its secret is in it,
//! and the one a server sends the request on to ([`Hosts::check`]).
//!
//! What gives an add-on something of the user is written down before it is given
//! ([`Keep::learns_of_user`]): from then on each of its requests needs what sending a clip needs.

use backspin_contract::op::{Fault, FaultKind, Op, Question};
use backspin_contract::package::{Package, Permission};

use crate::keep::Keep;
use crate::library::fault;

/// Whether `package` may do `op`.
pub(crate) fn check(
    package: &Package,
    refused: &[Permission],
    keep: &Keep,
    op: &Op,
) -> Result<(), Fault> {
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

/// Whether the user lets `package` do what `asked` covers.
pub(crate) fn is_allowed(package: &Package, refused: &[Permission], asked: &Permission) -> bool {
    allow(package, refused, asked).is_ok()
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
pub(crate) struct Hosts(Vec<Permission>);

impl Hosts {
    pub(crate) fn of(package: &Package, refused: &[Permission]) -> Self {
        let wishes = package.setup.permissions.iter().map(|wish| wish.permission.clone());
        Self(wishes.filter(|own| !refused.contains(own)).collect())
    }

    pub(crate) fn check(&self, host: &str) -> Result<(), Fault> {
        let asked = Permission::Internet(host.to_ascii_lowercase());
        if self.0.iter().any(|own| own.covers(&asked)) {
            return Ok(());
        }
        Err(fault(FaultKind::NotAllowed, format!("It may not reach {host}")))
    }
}

#[cfg(test)]
mod tests {
    use backspin_contract::clip::{ClipId, Span};
    use backspin_contract::op::{Body, HttpRequest, Media, MediaOp, Track};
    use backspin_contract::package::{Setup, Wish};
    use bsp_cloud::KeyStore;

    use backspin_contract::Blob;

    use super::*;
    use crate::scratch::Scratch;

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
        let keep = Keep::open(&scratch.paths, &own, KeyStore::in_memory());
        let clip = || Body::File(Media::Clip(ClipId(1)));
        let is_ok = |package: &Package, refused: &[Permission], op: Op| {
            check(package, refused, &keep, &op).is_ok()
        };

        assert!(is_ok(&own, &[], send("https://api.discord.com/x", clip())));
        assert!(!is_ok(&own, &[], send("https://discord.com.evil.net/x", Body::None)));
        assert!(!is_ok(&own, &[Permission::SendClips], send("https://api.discord.com", clip())));
        assert!(is_ok(&own, &[Permission::SendClips], send("https://api.discord.com", Body::None)));
        assert!(!is_ok(
            &own,
            std::slice::from_ref(&internet),
            send("https://api.discord.com", Body::None)
        ));
        assert!(!is_ok(&package(std::slice::from_ref(&internet)), &[], send("{webhook}", clip())));

        // The host behind a secret is checked when it is known.
        assert!(is_ok(&own, &[], send("{webhook}", clip())));
        let hosts = Hosts::of(&own, &[]);
        assert!(hosts.check("API.discord.com").is_ok());
        assert!(hosts.check("127.0.0.1").is_err());
        assert!(Hosts::of(&own, &[internet]).check("api.discord.com").is_err());
    }

    #[test]
    fn who_heard_the_sound_or_saw_the_keys_sends_nothing_without_leave_to_send_clips() {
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
        let ways: [(&str, Permission, &dyn Fn(&Package, &Keep) -> bool); 2] =
            [("hears", Permission::Sound, &hear), ("sees", Permission::Input, &see)];
        for (id, permission, learn) in ways {
            let internet = || Permission::Internet("a.net".into());
            let own = Package { id: id.into(), ..package(&[internet(), permission.clone()]) };
            let sends = Package {
                id: id.into(),
                ..package(&[internet(), permission.clone(), Permission::SendClips])
            };
            let keep = || Keep::open(&scratch.paths, &own, KeyStore::in_memory());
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
