//! The words and icons of the groups Backspin knows itself.

use backspin_contract::group::Known;
use backspin_contract::view::Icon;
use bsp_i18n::{Text, text};

/// The word of a group Backspin knows, in every language.
pub fn word(known: Known) -> Text {
    match known {
        Known::Share => text!("share"),
        Known::Organise => text!("organise"),
        Known::Make => text!("make"),
        Known::About => text!("about"),
        Known::Uploads => text!("uploads"),
        Known::Export => text!("export"),
        Known::Matches => text!("matches"),
    }
}

/// Its icon.
pub fn icon(known: Known) -> Icon {
    match known {
        Known::Share => Icon::ARROW_SQUARE_OUT,
        Known::Organise => Icon::FOLDER_SIMPLE,
        Known::Make => Icon::FILM_STRIP,
        Known::About => Icon::INFO,
        Known::Uploads => Icon::CLOUD,
        Known::Export => Icon::EXPORT,
        Known::Matches => Icon::TROPHY,
    }
}
