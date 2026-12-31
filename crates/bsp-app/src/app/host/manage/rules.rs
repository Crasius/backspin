//! What an add-on may do, a line each: the kind and the exact rule
//! ([`backspin_contract::package::Rule`]).
//!
//! What it is permitted and says no rule for stands there too, in the app's words where a kind has
//! some, else with the reason of the permission: nothing an add-on may do is left out.

use backspin_contract::link::AddonState;
use backspin_contract::package::{Matter, Permission, Wish, is_this_pc};
use bsp_i18n::t;

/// One line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    pub kind: String,
    pub rule: String,
    /// The servers it connects to, under the rule of the network.
    pub servers: Vec<String>,
    /// The add-on the line is about, by its id and its name, while it is off and "Switch on" stands
    /// beside it (`super::others`).
    pub switches_on: Option<(String, String)>,
}

impl Told {
    pub(super) fn new(kind: String, rule: String) -> Self {
        Self { kind, rule, servers: Vec::new(), switches_on: None }
    }
}

/// The kinds, in the order the page lists them.
const KINDS: [Matter; 7] = [
    Matter::Network,
    Matter::Clips,
    Matter::RemoveVideos,
    Matter::Credentials,
    Matter::Background,
    Matter::Browser,
    Matter::GraphicsCard,
];

/// The lines of `addon`.
pub fn of(addon: &AddonState) -> Vec<Told> {
    let setup = &addon.package.setup;
    let mut lines: Vec<Told> = Vec::new();
    for about in KINDS {
        let own = setup.rules.iter().find(|own| own.about == about).map(|own| own.rule.clone());
        if let Some(rule) = own.or_else(|| unsaid(addon, about)) {
            let servers = match about {
                Matter::Network => addon.package.servers().map(str::to_owned).collect(),
                _ => Vec::new(),
            };
            lines.push(Told { servers, ..Told::new(kind(about).to_owned(), rule) });
        }
    }
    let newer = setup.rules.iter().filter(|own| own.about == Matter::Newer);
    lines.extend(newer.map(|own| Told::new(kind(own.about).to_owned(), own.rule.clone())));
    let others = setup.permissions.iter().filter(|wish| wish.permission.matter().is_none());
    let told = |wish: &Wish| Told::new(permission(&wish.permission), sentence(&wish.reason));
    lines.extend(others.map(told));
    lines
}

/// The name of a kind.
fn kind(about: Matter) -> &'static str {
    match about {
        Matter::Network => t!("permission.network"),
        Matter::Clips => t!("permission.clips"),
        Matter::RemoveVideos => t!("permission.remove_videos"),
        Matter::Credentials => t!("permission.credentials"),
        Matter::Background => t!("permission.background"),
        Matter::Browser => t!("permission.browser"),
        Matter::GraphicsCard => t!("permission.graphics_card"),
        Matter::Newer => t!("permission.other"),
    }
}

/// The rule of a kind the add-on may do and says no sentence for.
fn unsaid(addon: &AddonState, about: Matter) -> Option<String> {
    let setup = &addon.package.setup;
    let own: Vec<_> =
        setup.permissions.iter().filter(|own| own.permission.matter() == Some(about)).collect();
    if about == Matter::Background {
        return setup.works_in_background.then(|| t!("permission.in_background").to_owned());
    }
    if own.is_empty() {
        return None;
    }
    if about != Matter::Network {
        return Some(own.iter().map(|own| sentence(&own.reason)).collect::<Vec<_>>().join(" "));
    }
    let is_named = |own: &Permission| matches!(own, Permission::Internet(_));
    let is_here = |own: &Permission| matches!(own, Permission::Internet(host) if is_this_pc(host));
    let rule = if own.iter().all(|own| is_here(&own.permission)) {
        t!("permission.this_pc")
    } else if own.iter().all(|own| is_named(&own.permission)) {
        t!("permission.servers")
    } else {
        t!("permission.configured")
    };
    Some(rule.to_owned())
}

/// What a permission without a kind lets an add-on do.
fn permission(permission: &Permission) -> String {
    match permission {
        Permission::Files(root) => match root.split_once(':') {
            Some(("appdata", name)) => {
                let name = name.split(['/', '\\']).next().unwrap_or(name);
                t!("addon.may.files_of", name)
            }
            _ => t!("addon.may.files").to_owned(),
        },
        Permission::Record => t!("addon.may.record").to_owned(),
        Permission::Game => t!("addon.may.game").to_owned(),
        Permission::Input => t!("addon.may.input").to_owned(),
        Permission::Sound => t!("addon.may.sound").to_owned(),
        _ => t!("permission.other").to_owned(),
    }
}

/// The words of an add-on's own reason, "to notice kills", as a sentence.
pub(super) fn sentence(reason: &str) -> String {
    let mut letters = reason.trim().chars();
    let mut said: String =
        letters.next().into_iter().flat_map(char::to_uppercase).chain(letters).collect();
    if !said.is_empty() && !said.ends_with(['.', '!', '?', '…']) {
        said.push('.');
    }
    said
}

#[cfg(test)]
mod tests {
    use backspin_contract::package::Rule;

    use super::*;

    fn addon(permissions: &[(Permission, &str)]) -> AddonState {
        let mut addon = AddonState::default();
        let wish = |(permission, reason): &(Permission, &str)| Wish {
            permission: permission.clone(),
            reason: (*reason).to_owned(),
        };
        addon.package.setup.permissions = permissions.iter().map(wish).collect();
        addon
    }

    fn lines(addon: &AddonState) -> Vec<(String, String)> {
        of(addon).into_iter().map(|own| (own.kind, own.rule)).collect()
    }

    fn internet(host: &str) -> Permission {
        Permission::Internet(host.to_owned())
    }

    /// What an add-on may do stands there whether or not it wrote a rule for it.
    #[test]
    fn every_permission_has_a_line_and_a_rule_of_the_add_ons_own_replaces_it() {
        let mut own = addon(&[
            (Permission::Game, "to notice kills"),
            (Permission::SendClips, "to upload them"),
            (internet("example.com"), "to keep them"),
            (internet("*.example.com"), "to keep them"),
        ]);
        own.package.setup.works_in_background = true;
        let line = |kind: &str, rule: &str| (kind.to_owned(), rule.to_owned());
        let said = [
            line("Network", "Connects only to these servers."),
            line("Your clips", "To upload them."),
            line("Background", "Keeps working when the Backspin window is closed."),
            line("Notice what happens in the game", "To notice kills."),
        ];
        assert_eq!(lines(&own), said);
        assert_eq!(of(&own)[0].servers, ["example.com"]);

        let rule = "Uploads the clips you pick.".to_owned();
        own.package.setup.rules = vec![Rule { about: Matter::Clips, rule: rule.clone() }];
        assert_eq!(lines(&own)[1], ("Your clips".to_owned(), rule));
    }

    #[test]
    fn the_network_is_this_pc_a_place_of_the_users_or_servers() {
        let network = |own: Permission| lines(&addon(&[(own, "to work")]))[0].1.clone();
        assert_eq!(network(internet("127.0.0.1")), "Connects only to programs on this PC.");
        let configured = "Connects only to the place you set up in its settings.";
        assert_eq!(network(Permission::Storage), configured);
        assert_eq!(network(Permission::Entered("hook".to_owned())), configured);
        assert_eq!(network(internet("example.com")), "Connects only to these servers.");
    }

    #[test]
    fn a_folder_reads_as_a_persons_words() {
        let files = |root: &str| permission(&Permission::Files(root.to_owned()));
        assert_eq!(files("appdata:FPSAimTrainer/stats"), "Read files of FPSAimTrainer");
        assert_eq!(files("steam:730/game/csgo"), "Read the game's files");
        assert_eq!(sentence(""), "");
    }
}
