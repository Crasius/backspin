//! The words this crate keeps follow a switch of the language.

use backspin_contract::clip::ClipId;
use bsp_i18n::{LANGUAGES, Language, decimal, set_language};

use crate::demo::Demo;
use crate::drawn::Source;
use crate::panel::{Memo, Texts};
use crate::support::{self, Desk};

fn german() -> &'static Language {
    Language::of_tag("de").expect("German is a language of the app")
}

#[test]
fn kept_words_follow_a_switch_and_come_back() {
    let (desk, input) = (Desk::new(), support::sample());
    let (mut texts, mut memo) = (Texts::default(), Memo::default());
    let mut said = |tag: &str| {
        let layers = desk.layers_in(tag);
        let layer = layers.get(support::keys()).expect("the keyboard's layer");
        let (clip, moment) = (ClipId::SAMPLE, Demo::moment(0.0, true));
        let source = Source { clip, input: &input, moment, places: &desk.places };
        let board = texts.board(layer, source).expect("a layer of pieces");
        let shown = board.shown_text(layer.pieces().expect("its keys"), 7).to_owned();
        let value = memo.of(15, |tenths: u32| decimal(f64::from(tenths) / 10.0, 1)).to_owned();
        let mouse = layers.get(support::mouse()).expect("the mouse's layer");
        (shown, value, mouse.title().to_owned())
    };
    let of = |shown: &str, value: &str, title: &str| {
        (shown.to_owned(), value.to_owned(), title.to_owned())
    };
    let english = said("en");
    assert_eq!(english, of("7 of 85", "1.5", "Mouse"));
    set_language(german());
    assert_eq!(said("de"), of("7 von 85", "1,5", "Maus"));
    set_language(&LANGUAGES[0]);
    assert_eq!(said("en"), english);
}
