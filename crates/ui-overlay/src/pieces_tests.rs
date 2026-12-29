use bsp_model::clip::overlay::KeyPos;
use bsp_model::clip::overlay::Place;

use super::*;
use crate::support::{self, SETS, key, mouse_cap};

/// A piece's cell as x, y, width and height.
type At = (u16, u16, u8, u8);

fn at(layout: &Layout, wanted: PieceKey) -> At {
    let own = layout.pieces.iter().find(|own| own.key == wanted).unwrap();
    (own.cell.x, own.cell.y, own.cell.w, own.cell.h)
}

/// The keyboard on its set `set`, nothing else chosen.
fn on(set: &str) -> LayerLook {
    let place = Place { x: 5_000, y: 5_000, height: 400 };
    LayerLook { set: set.to_owned(), ..LayerLook::at(place) }
}

fn set(set: &str) -> Vec<Named> {
    Shows::of(support::board(), &on(set)).shown().to_vec()
}

fn of(name: &str) -> Layout {
    arrange(support::board(), &set(name), &[])
}

/// A preset's extent is the box around its keys on the real board: Minimal is W over
/// A S D, Racing reaches over to the arrows.
#[test]
fn a_presets_extent_is_the_box_around_its_keys_on_the_board() {
    let extent = |name| {
        let layout = of(name);
        (layout.width, layout.height)
    };
    assert_eq!(extent("minimal"), (12, 8));
    assert_eq!(extent("racing"), (74, 16));
    let minimal = of("minimal");
    assert_eq!(at(&minimal, key(KeyPos::W)), (3, 0, 4, 4), "W over the gap of A and S");
    assert_eq!(at(&minimal, key(KeyPos::A)), (0, 4, 4, 4));
    assert_eq!(minimal.origin, (7, 8), "A's left edge and W's row on the board");
    // Shift added to Minimal: at its place left of and under A's row, the others stay.
    let mut caps = set("minimal");
    caps.push(Named::of(key(KeyPos::LEFT_SHIFT)));
    let more = arrange(support::board(), &caps, &[]);
    assert_eq!(at(&more, key(KeyPos::LEFT_SHIFT)), (0, 8, 9, 4));
    assert_eq!(at(&more, key(KeyPos::A)), (7, 4, 4, 4));
    assert_eq!(at(&more, key(KeyPos::W)), (10, 0, 4, 4));
}

/// Regression: hiding Tab and showing it again put it in a free cell. Now no
/// cap moves against another, whatever shows.
#[test]
fn a_hidden_key_shown_again_is_back_at_its_place_and_no_cap_moves_against_another() {
    let (board, tab) = (support::board(), key(KeyPos::TAB));
    let all = set("left_hand");
    let before = arrange(board, &all, &[]);
    let hidden: Vec<Named> = all.iter().filter(|cap| cap.key != tab).cloned().collect();
    let without = arrange(board, &hidden, &[]);
    assert_eq!((without.width, without.height), (before.width, before.height), "Caps holds");
    let mut again = hidden;
    again.push(Named::of(tab));
    let after = arrange(board, &again, &[]);
    assert_eq!(at(&after, tab), at(&before, tab));
    for cap in &before.pieces {
        assert_eq!(at(&after, cap.key), at(&before, cap.key), "{}", cap.key.id(board));
    }
}

/// The user's own places: a wide Space widens the part's extent, Q moved
/// one key right stays there while it is hidden and shown again and under another preset,
/// and a place set back to the home is no place of its own.
#[test]
fn an_own_place_wins_over_the_home_and_holds_through_hide_show_and_presets() {
    let board = support::board();
    let (space, q) = (key(KeyPos::SPACE), key(KeyPos::Q));
    let mut places = Vec::new();
    set_place(board, &mut places, space, CapCell { x: 15, y: 20, w: 45, h: 4 });
    set_place(board, &mut places, q, CapCell { x: 10, y: 8, w: 4, h: 4 });
    assert_eq!(places.len(), 2);
    let all = set("left_hand");
    let layout = arrange(board, &all, &places);
    assert_eq!((layout.width, layout.height), (60, 20), "Space reaches 15 + 45 quarters");
    assert_eq!(at(&layout, space), (15, 16, 45, 4));
    assert_eq!(at(&layout, q), (10, 4, 4, 4), "one key right");
    let hidden: Vec<Named> = all.iter().filter(|cap| cap.key != q).cloned().collect();
    let mut again = hidden;
    again.push(Named::of(q));
    let after = arrange(board, &again, &places);
    assert_eq!(at(&after, q), (10, 4, 4, 4), "hidden and shown: it stays");
    let shooter = arrange(board, &set("shooter"), &places);
    assert_eq!(at(&shooter, q), (10, 4, 4, 4), "another preset: it stays");
    // Back home: the place is dropped, so only places that differ are stored.
    set_place(board, &mut places, q, home(board, q).unwrap());
    assert_eq!(places.iter().map(|place| place.key).collect::<Vec<_>>(), [space]);
}

/// Two shown caps never share room: a cell onto another is not free, and a key shown again
/// whose place is taken goes to the nearest free spot.
#[test]
fn a_taken_place_is_not_free_and_the_nearest_free_spot_is_beside_it() {
    let w = home(support::board(), key(KeyPos::W)).unwrap();
    let q = home(support::board(), key(KeyPos::Q)).unwrap();
    assert!(!is_free(CapCell { x: q.x + 1, ..q }, &[w]), "a quarter right of Q is on W");
    assert!(is_free(q, &[w]), "Q and W touch");
    let spot = free_spot(w, &[w, q]);
    assert!(is_free(spot, &[w, q]) && spot != w, "{spot:?}");
    let way =
        (i32::from(spot.x) - i32::from(w.x)).abs() + (i32::from(spot.y) - i32::from(w.y)).abs();
    assert_eq!(way, 4, "a key's side away: {spot:?}");
    assert_eq!(free_spot(q, &[w]), q, "a free place stays");
}

/// Regression: D placed on F's home, then Shooter, which shows F, put two shown caps on one
/// room. D keeps the place the user gave it, F goes to the nearest free spot, and no two caps
/// share room. F's spot is drawn, not stored.
#[test]
fn a_cap_shown_on_a_taken_room_goes_to_the_nearest_free_spot() {
    let board = support::board();
    let (d, f) = (key(KeyPos::D), key(KeyPos::F));
    let mut places = Vec::new();
    set_place(board, &mut places, d, home(board, f).unwrap());
    let caps = set("shooter");
    let found = resolved(board, &caps, &places);
    assert_eq!(found.len(), caps.len());
    for (index, own) in found.iter().enumerate() {
        for other in &found[index + 1..] {
            assert!(!own.cell.overlaps(other.cell), "{own:?} on {other:?}");
        }
    }
    let at = |key| found.iter().find(|own| own.key == key).unwrap().cell;
    assert_eq!(at(d), home(board, f).unwrap(), "D stays where the user put it");
    assert_ne!(at(f), home(board, f).unwrap(), "F moves off D");
    let others: Vec<CapCell> =
        found.iter().filter(|own| own.key != f).map(|own| own.cell).collect();
    assert_eq!(at(f), free_spot(home(board, f).unwrap(), &others));
    let drawn = arrange(board, &caps, &places);
    assert_eq!(drawn.pieces.len(), caps.len(), "the drawing takes the same cells");
    assert_eq!(places.len(), 1, "only D, the key the user moved, has a place");
    assert_eq!(resolved(board, &caps, &places), found, "the same spots every time they are drawn");
    let without_d: Vec<Named> = caps.iter().filter(|cap| cap.key != d).cloned().collect();
    let freed = resolved(board, &without_d, &places);
    let at_home = Placed { key: f, cell: home(board, f).unwrap() };
    assert!(freed.contains(&at_home), "D hidden: F is back home");
}

/// With one key the user moved, no preset draws two keys on top of each other, and every key
/// that key does not push aside stays at home.
#[test]
fn one_moved_key_leaves_the_rest_at_home_through_preset_changes() {
    let board = support::board();
    let (d, f) = (key(KeyPos::D), key(KeyPos::F));
    let mut places = Vec::new();
    set_place(board, &mut places, d, home(board, f).unwrap());
    for name in SETS {
        let found = resolved(board, &set(name), &places);
        for (index, own) in found.iter().enumerate() {
            for other in &found[index + 1..] {
                assert!(!own.cell.overlaps(other.cell), "{name}: {own:?} on {other:?}");
            }
            let here = home(board, own.key);
            let pushed = found.iter().any(|other| other.key == d && here == Some(other.cell));
            if own.key != d && !pushed {
                assert_eq!(Some(own.cell), here, "{name}: {} at home", own.key.id(board));
            }
        }
    }
}

#[test]
fn the_mouse_sits_right_of_the_arrows_and_a_key_off_the_board_is_not_drawn() {
    let board = support::board();
    let piece = |id: &str, label: Option<&str>| Piece {
        id: id.to_owned(),
        label: label.map(str::to_owned),
    };
    let look = LayerLook {
        pieces: Some(vec![piece("k17", None), piece("left", Some("Fire")), piece("k71", None)]),
        ..on("minimal")
    };
    let shows = Shows::of(board, &look);
    let layout = arrange(board, shows.shown(), &shows.places);
    let found: Vec<At> = layout.pieces.iter().map(|own| at(&layout, own.key)).collect();
    assert_eq!(found, [(0, 0, 4, 4), (66, 0, 4, 4)], "the numpad's 7 has no place");
    assert_eq!((layout.pieces[0].key, layout.pieces[1].key), (key(KeyPos::W), mouse_cap("left")));
    assert_eq!(shows.shown()[1].label.as_deref(), Some("Fire"));
    assert_eq!((layout.width, layout.height), (70, 4));
    let every: Vec<Named> = (0..board.all.len()).map(PieceKey::new).map(Named::of).collect();
    assert_eq!(every.len(), 78 + 7, "the board's keys and the mouse's");
    let named = |id: &str| board.get(id).unwrap().chip.as_str();
    assert_eq!((named("k42"), named("k54")), ("L {key}", "R {key}"));
    assert_eq!((named("k32797"), named("k17")), ("R {key}", "{key}"));
    let whole = arrange(board, &every, &[]);
    assert_eq!((whole.width, whole.height), (88, 24), "the whole board");
}

/// What the user chose goes back into the look as it was, a label trimmed and cut.
#[test]
fn what_shows_is_written_as_it_was_read() {
    let board = support::board();
    let mut shows = Shows::of(board, &on("minimal"));
    let mut look = on("minimal");
    shows.clone().write(board, &mut look);
    assert_eq!(look, on("minimal"), "a set is none of the user's");
    let mut own = shows.shown().to_vec();
    own[0].label = Some("  forward and back ".to_owned());
    own.push(own[1].clone());
    shows.own = Some(own);
    set_place(board, &mut shows.places, key(KeyPos::W), home(board, key(KeyPos::E)).unwrap());
    shows.write(board, &mut look);
    let pieces = look.pieces.as_ref().unwrap();
    assert_eq!((pieces.len(), pieces[0].label.as_deref()), (4, Some("forward and")), "each once");
    let again = Shows::of(board, &look);
    assert_eq!(again.place_of(key(KeyPos::W)), home(board, key(KeyPos::E)));
}
