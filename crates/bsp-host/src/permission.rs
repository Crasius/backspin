//! What an add-on may do: its package names a permission with the reason the user reads, and the
//! user can take each one back.
//!
//! This is the one place that decides. It looks at an operation before it starts; two things are
//! known only later and come back here: the host an address leads to once its secret is in it,
//! and the one a server sends the request on to ([`Hosts::check`]).

use backspin_contract::op::{Fault, FaultKind, Op};
use backspin_contract::package::{Package, Permission};

use crate::library::fault;

/// Whether `package` may do `op`.
pub(crate) fn check(package: &Package, refused: &[Permission], op: &Op) -> Result<(), Fault> {
    if op.sends_clips() {
        allow(package, refused, &Permission::SendClips)?;
    }
    match op.needs() {
        // An address with a secret in it is checked when it is whole.
        Some(Permission::Internet(host)) if host.contains('{') => Ok(()),
        Some(asked) => allow(package, refused, &asked),
        None => Ok(()),
    }
}

fn allow(package: &Package, refused: &[Permission], asked: &Permission) -> Result<(), Fault> {
    let wishes = package.setup.permissions.iter().map(|wish| &wish.permission);
    let mut covering = wishes.filter(|own| own.covers(asked)).peekable();
    let text = if covering.peek().is_none() {
        format!("It never asked for {asked:?} in `setup`")
    } else if covering.all(|own| refused.contains(own)) {
        format!("The user does not allow {asked:?}")
    } else {
        return Ok(());
    };
    Err(fault(FaultKind::NotAllowed, text))
}

/// Whether `package` asked for it and the user did not take it back.
pub(crate) fn is_allowed(package: &Package, refused: &[Permission], asked: &Permission) -> bool {
    allow(package, refused, asked).is_ok()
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
    use backspin_contract::clip::ClipId;
    use backspin_contract::op::{Body, HttpRequest, Media};
    use backspin_contract::package::{Setup, Wish};

    use super::*;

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
        let clip = || Body::File(Media::Clip(ClipId(1)));
        let is_ok = |package: &Package, refused: &[Permission], op: Op| {
            check(package, refused, &op).is_ok()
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
}
