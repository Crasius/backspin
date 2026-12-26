//! The words this crate keeps follow a switch of the language.

use bsp_i18n::{LANGUAGES, Language, decimal, set_language};
use bsp_input::keys::KeyNames;

use crate::Part;
use crate::arrange::Board;
use crate::panel::Memo;

fn german() -> &'static Language {
    Language::of_tag("de").expect("German is a language of the app")
}

#[test]
fn kept_words_follow_a_switch_and_come_back() {
    let (names, mut board, mut memo) = (KeyNames::default(), None, Memo::default());
    let mut said = || {
        let board = Board::made(&mut board, &names);
        let shown = board.shown_text(7).to_owned();
        let value = memo.of(15, |tenths: u32| decimal(f64::from(tenths) / 10.0, 1)).to_owned();
        (shown, value, Part::Mouse.name())
    };
    let english = said();
    assert_eq!(english, ("7 of 85".to_owned(), "1.5".to_owned(), "Mouse"));
    set_language(german());
    assert_eq!(said(), ("7 von 85".to_owned(), "1,5".to_owned(), "Maus"));
    set_language(&LANGUAGES[0]);
    assert_eq!(said(), english);
}
