//! What an add-on may do, a line each: the kind and the exact rule
//! ([`backspin_contract::package::Rule`]).
//!
//! What it is permitted and says no rule for stands there too, in the app's words where a kind has
//! some, else with the reason of the permission: nothing an add-on may do is left out. Neither is what
//! Backspin itself opens for a game the add-on brings: its files, ports and servers stand in a line
//! for each game.

use backspin_contract::link::AddonState;
use backspin_contract::package::{Matter, Opening, Opens, Permission, Wish, is_this_pc};
use bsp_i18n::t;
use bsp_model::game::GameId;
use bsp_store::packages;

/// One line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    pub kind: String,
    pub rule: String,
    /// The servers it connects to, under the rule of the network, or what Backspin opens for a game.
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
    lines.extend(others.map(asks_for));
    lines.extend(games(&packages::opens(&addon.package)));
    lines
}

/// The lines of what a new version wants beyond the one before: each permission by itself, and what
/// Backspin opens for its games.
pub fn beyond(wishes: &[Wish], opens: &[Opening]) -> Vec<Told> {
    let told = |wish: &Wish| match (wish.permission.matter(), &wish.permission) {
        (Some(Matter::Network), Permission::Internet(host)) => {
            let servers = vec![host.clone()];
            let rule = sentence(&wish.reason);
            Told { servers, ..Told::new(kind(Matter::Network).to_owned(), rule) }
        }
        (Some(about), _) => Told::new(kind(about).to_owned(), sentence(&wish.reason)),
        (None, _) => asks_for(wish),
    };
    wishes.iter().map(told).chain(games(opens)).collect()
}

fn asks_for(wish: &Wish) -> Told {
    Told::new(permission(&wish.permission), sentence(&wish.reason))
}

/// A line for each game: what Backspin itself opens to hear it.
fn games(opens: &[Opening]) -> Vec<Told> {
    let mut lines: Vec<(&str, Told)> = Vec::new();
    for own in opens {
        let what = match &own.what {
            Opens::Host(host) => host.clone(),
            Opens::Port(Some(port)) => t!("permission.port", port = i64::from(*port)),
            Opens::Port(None) => t!("permission.port_of_the_moment").to_owned(),
            Opens::Reads(file) => t!("permission.reads", file = file.as_str()),
            Opens::Writes(file) => t!("permission.writes", file = file.as_str()),
        };
        if let Some((_, told)) = lines.iter_mut().find(|(game, _)| *game == own.game) {
            told.servers.push(what);
        } else {
            let game = bsp_games::by_id(&GameId::new(&own.game));
            let name = game.map_or(own.game.as_str(), |game| game.name);
            let told = Told::new(name.to_owned(), t!("permission.for_game").to_owned());
            lines.push((&own.game, Told { servers: vec![what], ..told }));
        }
    }
    lines.into_iter().map(|(_, told)| told).collect()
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

    /// What Backspin opens for the add-on's game stands there as what the add-on itself may do does,
    /// and in the question about a new version only what that adds.
    #[test]
    fn what_backspin_opens_for_a_game_has_a_line_of_its_own() {
        let mut own = addon(&[]);
        own.package.setup.games = vec![
            r#"{"id":"no-such-game","poll":{"port":2999},"report":{"hosts":["a.example"]}}"#.into(),
        ];
        let told = of(&own);
        assert_eq!(told.len(), 1);
        assert_eq!((told[0].kind.as_str(), told[0].servers.len()), ("no-such-game", 2));
        assert!(told[0].servers.contains(&"Port 2999 on this PC".to_owned()));

        let wish = Wish { permission: internet("b.example"), reason: "to ask".to_owned() };
        let what = Opens::Reads(r"AppData\Local\Game\log.txt".to_owned());
        let told = beyond(&[wish], &[Opening { game: "no-such-game".to_owned(), what }]);
        assert_eq!(
            (told[0].rule.as_str(), &told[0].servers[..]),
            ("To ask.", &["b.example".to_owned()][..])
        );
        assert_eq!(told[1].servers, [r"AppData\Local\Game\log.txt, to read"]);
    }

    #[test]
    fn a_folder_reads_as_a_persons_words() {
        let files = |root: &str| permission(&Permission::Files(root.to_owned()));
        assert_eq!(files("appdata:FPSAimTrainer/stats"), "Read files of FPSAimTrainer");
        assert_eq!(files("steam:730/game/csgo"), "Read the game's files");
        assert_eq!(sentence(""), "");
    }
}
