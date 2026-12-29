//! The Add-ons page's plain words: where a piece of an add-on shows up, what a permission lets it
//! do, how it is doing. No word here names a technique.

use backspin_contract::link::{AddonState, Condition};
use backspin_contract::package::{Permission, is_this_pc};
use backspin_contract::place::{Contribution, Place};
use bsp_i18n::t;
use bsp_model::units::ByteSize;

/// Where a piece shows up.
pub fn place(place: &Place) -> &'static str {
    match place {
        Place::Page => t!("addon.at.page"),
        Place::Sheet => t!("addon.at.sheet"),
        Place::Status => t!("addon.at.status"),
        Place::Command => t!("addon.at.command"),
        Place::FirstStart => t!("addon.at.first_start"),
        Place::Wall => t!("addon.at.wall"),
        Place::WallHead | Place::ShownHead => t!("addon.at.wall_head"),
        Place::Card => t!("addon.at.card"),
        Place::Rail => t!("addon.at.rail"),
        Place::WallTool => t!("addon.at.wall_tool"),
        Place::ClipMenu => t!("addon.at.clip_menu"),
        Place::Details => t!("addon.at.details"),
        Place::GroupMenu => t!("addon.at.group_menu"),
        Place::PlayerPanel => t!("addon.at.player_panel"),
        Place::Moments => t!("addon.at.moments"),
        Place::Lane => t!("addon.at.lane"),
        Place::Overlay => t!("addon.at.overlay"),
        Place::Settings => t!("addon.at.settings"),
        Place::GameSettings => t!("addon.at.game_settings"),
        Place::Quick => t!("addon.at.quick"),
        Place::Tray => t!("addon.at.tray"),
        Place::Storage => t!("addon.at.storage"),
        Place::Region(_) => t!("addon.at.region"),
    }
}

/// A piece's name and, when it has one of its own, where it shows up.
pub fn piece(piece: &Contribution) -> (&str, Option<&'static str>) {
    let at = place(&piece.place);
    if piece.title.is_empty() { (at, None) } else { (&piece.title, Some(at)) }
}

/// What a permission lets `addon` do.
pub fn permission(addon: &AddonState, permission: &Permission) -> String {
    match permission {
        Permission::Entered(key) => {
            let setting = addon.package.setup.settings.iter().find(|own| own.key == *key);
            let name = setting.map_or(key.as_str(), |own| own.label.as_str());
            match addon.entered.get(key).and_then(|own| own.split_once("://")) {
                Some((_, host)) => t!("addon.may.entered", name, host),
                None => t!("addon.may.entered_nothing", name),
            }
        }
        Permission::Internet(host) if is_this_pc(host) => t!("addon.may.this_pc").to_owned(),
        Permission::Internet(host) => {
            t!("addon.may.internet", host = host.trim_start_matches("*."))
        }
        Permission::SendClips => t!("addon.may.send_clips").to_owned(),
        Permission::Files(root) => match root.split_once(':') {
            Some(("appdata", name)) => {
                let name = name.split(['/', '\\']).next().unwrap_or(name);
                t!("addon.may.files_of", name)
            }
            Some(("backspin", _)) => t!("addon.may.files_earlier").to_owned(),
            _ => t!("addon.may.files").to_owned(),
        },
        Permission::HomeNetwork => t!("addon.may.home_network").to_owned(),
        Permission::ChangeClips => t!("addon.may.change_clips").to_owned(),
        Permission::MakeClips => t!("addon.may.make_clips").to_owned(),
        Permission::DeleteClips => t!("addon.may.delete_clips").to_owned(),
        Permission::Record => t!("addon.may.record").to_owned(),
        Permission::Game => t!("addon.may.game").to_owned(),
        Permission::Storage => t!("addon.may.storage").to_owned(),
        Permission::Input => t!("addon.may.input").to_owned(),
        Permission::Sound => t!("addon.may.sound").to_owned(),
    }
}

/// An add-on's own reason as a line: its first letter large, as every line here begins.
pub fn reason(reason: &str) -> String {
    let mut letters = reason.trim().chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// What went wrong with an add-on that is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trouble {
    pub words: String,
    /// Whether starting it again can help.
    pub can_start: bool,
}

pub fn trouble(addon: &AddonState) -> Option<Trouble> {
    match &addon.condition {
        Condition::Stopped(_) if addon.is_on => {
            Some(Trouble { words: t!("addon.stopped").to_owned(), can_start: true })
        }
        Condition::Paused(_) if addon.is_on => {
            Some(Trouble { words: t!("addon.paused").to_owned(), can_start: true })
        }
        Condition::Cannot(why) => Some(Trouble { words: reason(why), can_start: false }),
        _ => None,
    }
}

/// What the add-on needs right now.
pub fn needs(addon: &AddonState) -> String {
    if !addon.is_on || (addon.memory == 0 && addon.condition != Condition::Working) {
        return t!("addon.rests").to_owned();
    }
    let memory = ByteSize::from_bytes(addon.memory).to_string();
    let seconds = std::time::Duration::from_millis(addon.cpu_ms).as_secs_f64();
    if seconds < 0.1 {
        t!("addon.uses", memory)
    } else {
        t!("addon.uses_cpu", memory, seconds = bsp_i18n::decimal(seconds, 1))
    }
}

#[cfg(test)]
mod tests {
    use backspin_contract::package::Setting;

    use super::*;

    #[test]
    fn a_reason_and_a_folder_read_as_a_persons_words() {
        assert_eq!(reason(" to send the clip"), "To send the clip");
        assert_eq!(reason(""), "");
        let nobody = AddonState::default();
        let permission = |own: &Permission| permission(&nobody, own);
        let files = |root: &str| permission(&Permission::Files(root.to_owned()));
        assert_eq!(files("appdata:FPSAimTrainer/stats"), "Read files of FPSAimTrainer");
        assert_eq!(files("steam:730/game/csgo"), "Read the game's files");
        assert_eq!(files("backspin:earlier"), "Read the collections you made before");
        let host = Permission::Internet("*.leagueoflegends.com".to_owned());
        assert_eq!(permission(&host), "Connect to leagueoflegends.com");
        for own in ["127.0.0.1", "localhost"] {
            let own = Permission::Internet(own.to_owned());
            assert_eq!(permission(&own), "Talk to a program on this PC");
        }
    }

    #[test]
    fn an_entered_address_is_named_with_its_setting_and_what_stands_there() {
        let mut lamps = AddonState::default();
        let label = "Webhook".to_owned();
        let setting = Setting { key: "hook".to_owned(), label, ..Setting::default() };
        lamps.package.setup.settings = vec![setting];
        let own = Permission::Entered("hook".to_owned());
        let nothing = "Reach the address you entered under Webhook (no address entered yet)";
        assert_eq!(permission(&lamps, &own), nothing);
        let address = "http://homeassistant.local:8123".to_owned();
        lamps.entered.insert("hook".to_owned(), address);
        let now = "Reach the address you entered under Webhook (homeassistant.local:8123)";
        assert_eq!(permission(&lamps, &own), now);
    }

    #[test]
    fn only_an_add_on_that_is_on_or_can_never_run_has_trouble() {
        let addon = |is_on, condition| AddonState { is_on, condition, ..AddonState::default() };
        let stopped = || Condition::Stopped("unreachable".to_owned());
        assert!(trouble(&addon(true, stopped())).is_some_and(|trouble| trouble.can_start));
        assert_eq!(trouble(&addon(false, stopped())), None);
        let cannot = addon(false, Condition::Cannot("it needs a newer Backspin".to_owned()));
        let words = "It needs a newer Backspin".to_owned();
        assert_eq!(trouble(&cannot), Some(Trouble { words, can_start: false }));
    }
}
