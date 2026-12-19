//! Must-tests of the feed rule on synthetic masks (rule `testing`, Detector rules): the mark at
//! either end of a tile, and the shapes of its colour that are no mark. Then the entries' state
//! machine on sequences of readings (rule `testing`, State machines): an entry is one event
//! while it moves up the list, a second entry is a second event.

use bsp_model::detect::{ClassMasks, RegionSpec};
use bsp_model::event::Event;
use bsp_model::time::{TimeSpan, Timestamp};

use super::{Feed, FeedReading, FeedRule};
use crate::profile::{Badge, BarSpec, FeedList, FeedMark, FeedSpec, NoseSpec, Side, shipped};

const GRID: (u16, u16) = (80, 64);
const HEIGHT: u16 = 17;

/// The class of the marks and the class of the badge over a kill mark's nose.
const MARK: u8 = 0;
const BADGE: u8 = 1;

/// Three slots of 17 rows every 20 rows; kills marked left in columns 8 to 60, with a badge
/// of 12 cells at least in the six columns beside the bar on the rows 8 to 15, deaths right
/// in columns 66 to 72.
fn spec() -> FeedSpec {
    let mark = |event, side, columns, badge| {
        Some(FeedMark { event: shipped::kind("valorant", event), side, columns, badge })
    };
    let badge = Badge { class: BADGE, columns: [1, 6], rows: [8, 15], min_cells: 12 };
    FeedSpec {
        region: RegionSpec { x: 0.66, y: 0.088, w: 0.34, h: 0.12, grid_w: GRID.0, grid_h: GRID.1 },
        class: MARK,
        first_row: 2,
        pitch: 20,
        slots: 3,
        height: HEIGHT,
        bar: BarSpec { inset: 2, step: 2, min_rows: 5, cap: 2 },
        nose: NoseSpec {
            reach: 5,
            rows: [6, 10],
            min_cells: 8,
            corner_rows: 3,
            corner_columns: [2, 6],
            max_corner: 3,
            tip_columns: [6, 7],
            max_tip: 1,
        },
        marks: [
            mark("kill", Side::Left, [8, 60], Some(badge)),
            mark("death", Side::Right, [66, 72], None),
        ],
        drift: 2,
        fire_ticks: 2,
        gap_ticks: 3,
        wait_ticks: 3,
        life_ticks: 60,
        confidence: 90,
        pair: TimeSpan::from_millis(2000),
        late: TimeSpan::from_millis(5000),
        list: None,
    }
}

fn blank() -> ClassMasks {
    ClassMasks::new(GRID.0, GRID.1, 2)
}

fn fill(masks: &mut ClassMasks, columns: std::ops::Range<u16>, rows: std::ops::Range<u16>) {
    fill_class(masks, MARK, columns, rows);
}

fn fill_class(
    masks: &mut ClassMasks,
    class: u8,
    columns: std::ops::Range<u16>,
    rows: std::ops::Range<u16>,
) {
    for y in rows {
        for x in columns.clone() {
            masks.set(class, x, y);
        }
    }
}

/// A bar three columns thick whose outer column is `outer`, over the rows of the tile at `top`.
fn bar(masks: &mut ClassMasks, top: u16, outer: u16, side: Side) {
    let columns = match side {
        Side::Left => outer..outer + 3,
        Side::Right => outer - 2..outer + 1,
    };
    fill(masks, columns, top..top + HEIGHT);
}

/// The nose beside that bar: a triangle four columns long on the tile's rows 5 to 11.
fn nose(masks: &mut ClassMasks, top: u16, outer: u16, side: Side) {
    for (row, length) in (5..12).zip([1, 2, 3, 4, 3, 2, 1]) {
        let columns = match side {
            Side::Left => outer - length..outer,
            Side::Right => outer + 1..outer + 1 + length,
        };
        fill(masks, columns, top + row..top + row + 1);
    }
}

fn mark(masks: &mut ClassMasks, top: u16, outer: u16, side: Side) {
    bar(masks, top, outer, side);
    nose(masks, top, outer, side);
}

/// The slots that carry the kill mark and the death mark.
fn read(masks: &ClassMasks) -> [u16; 2] {
    FeedRule::new(&spec()).scan(masks).marks.map(|marked| marked.slots)
}

#[test]
fn a_mark_reads_at_its_slot_and_names_its_end() {
    let spec = spec();
    for slot in 0..3 {
        for outer in [8, 31, 60] {
            let mut masks = blank();
            mark(&mut masks, spec.tile_top(slot), outer, Side::Left);
            assert_eq!(read(&masks), [1 << slot, 0], "slot {slot}, column {outer}");
        }
        let mut masks = blank();
        mark(&mut masks, spec.tile_top(slot), 70, Side::Right);
        assert_eq!(read(&masks), [0, 1 << slot], "slot {slot}");
    }
}

/// A list shows the player's kill above the player's death, and other tiles between them.
#[test]
fn every_marked_tile_of_a_tick_is_read() {
    let spec = spec();
    let mut masks = blank();
    mark(&mut masks, spec.tile_top(0), 40, Side::Left);
    mark(&mut masks, spec.tile_top(2), 22, Side::Left);
    mark(&mut masks, spec.tile_top(1), 70, Side::Right);
    assert_eq!(read(&masks), [0b101, 0b010]);
}

/// Regression (the third kill of a streak): the badge of the streak's count lies over the nose and
/// the bar's lower rows, and the mark still reads; at the other end, whose mark names no badge, and
/// without the badge's cells it does not.
#[test]
fn a_badge_over_the_nose_stands_for_it() {
    let spec = spec();
    let top = spec.tile_top(1);
    let mut masks = blank();
    fill(&mut masks, 40..42, top..top + 12);
    assert_eq!(read(&masks), [0, 0], "a bar alone");
    fill_class(&mut masks, BADGE, 34..40, top + 10..top + 16);
    assert_eq!(read(&masks), [0b10, 0]);
    let mut few = blank();
    fill(&mut few, 40..42, top..top + 12);
    fill_class(&mut few, BADGE, 34..40, top + 15..top + 16);
    assert_eq!(read(&few), [0, 0], "fewer cells than a badge");
    let mut right = blank();
    fill(&mut right, 69..71, top..top + 12);
    fill_class(&mut right, BADGE, 71..77, top + 10..top + 16);
    assert_eq!(read(&right), [0, 0], "the death mark names no badge");
}

/// Regression: an agent that revives itself is listed as the player acting on the player, marked at
/// both ends, and is neither a kill nor a death.
#[test]
fn a_tile_marked_at_both_ends_reads_as_no_mark() {
    let spec = spec();
    let mut masks = blank();
    mark(&mut masks, spec.tile_top(1), 40, Side::Left);
    mark(&mut masks, spec.tile_top(1), 70, Side::Right);
    mark(&mut masks, spec.tile_top(2), 40, Side::Left);
    assert_eq!(read(&masks), [0b100, 0]);
}

/// The frame the game draws round the player's portrait puts more of the colour behind the
/// bar; the mark is the bar's outer edge and its nose.
#[test]
fn colour_behind_the_bar_leaves_the_mark() {
    let top = spec().tile_top(1);
    let mut masks = blank();
    mark(&mut masks, top, 30, Side::Left);
    fill(&mut masks, 33..52, top..top + HEIGHT);
    assert_eq!(read(&masks), [0b010, 0]);
}

/// A tile sits a row off its slot from one footage to the next.
#[test]
fn a_mark_a_row_off_its_slot_reads() {
    let top = spec().tile_top(1);
    for off in [top - 1, top + 1] {
        let mut masks = blank();
        mark(&mut masks, off, 30, Side::Left);
        assert_eq!(read(&masks), [0b010, 0], "tile at row {off}");
    }
}

#[test]
fn shapes_of_the_colour_that_are_no_mark_read_nothing() {
    type Draw = fn(&mut ClassMasks, u16);
    let top = spec().tile_top(1);
    let draw: [(&str, Draw); 9] = [
        ("a bar without a nose", |masks, top| bar(masks, top, 30, Side::Left)),
        ("a nose without a bar", |masks, top| nose(masks, top, 30, Side::Left)),
        ("a surface beside the bar", |masks, top| {
            bar(masks, top, 30, Side::Left);
            fill(masks, 20..30, top..top + HEIGHT);
        }),
        ("a nose with the colour above and below it", |masks, top| {
            mark(masks, top, 30, Side::Left);
            fill(masks, 24..30, top..top + 4);
            fill(masks, 24..30, top + 13..top + HEIGHT);
        }),
        ("a nose longer than a mark's", |masks, top| {
            mark(masks, top, 30, Side::Left);
            fill(masks, 22..30, top + 7..top + 10);
        }),
        ("a bar taller than the tile", |masks, top| {
            mark(masks, top, 30, Side::Left);
            fill(masks, 30..33, top - 3..top + HEIGHT + 3);
        }),
        ("a bar half the tile's height", |masks, top| {
            fill(masks, 30..33, top..top + 8);
            nose(masks, top, 30, Side::Left);
        }),
        ("a left mark right of its columns", |masks, top| mark(masks, top, 63, Side::Left)),
        ("a right mark left of its columns", |masks, top| mark(masks, top, 40, Side::Right)),
    ];
    for (name, draw) in draw {
        let mut masks = blank();
        draw(&mut masks, top);
        assert_eq!(read(&masks), [0, 0], "{name}");
    }
}

/// A mark between two slots, as an entry moves up, reads at neither or at one of them, never
/// at both.
#[test]
fn a_mark_between_two_slots_reads_at_one_slot_at_most() {
    let spec = spec();
    for top in spec.tile_top(0)..=spec.tile_top(1) {
        let mut masks = blank();
        mark(&mut masks, top, 30, Side::Left);
        let [kills, deaths] = read(&masks);
        assert!(kills.count_ones() <= 1 && deaths == 0, "tile at row {top}: {kills:b}");
    }
}

#[test]
fn masks_of_another_grid_read_nothing() {
    let mut masks = ClassMasks::new(GRID.0 + 8, GRID.1, 1);
    mark(&mut masks, spec().tile_top(1), 30, Side::Left);
    assert_eq!(read(&masks), [0, 0]);
}

fn at(tick: usize) -> Timestamp {
    Timestamp::default() + TimeSpan::from_millis(100 * i64::try_from(tick).unwrap())
}

/// The reading with the kill mark at `kills` and the death mark at `deaths`, each a slot and
/// its bar's column.
fn reading(kills: &[(u8, u16)], deaths: &[(u8, u16)]) -> FeedReading {
    let mut reading = FeedReading::default();
    for (marked, marks) in reading.marks.iter_mut().zip([kills, deaths]) {
        for &(slot, column) in marks {
            marked.slots |= 1 << slot;
            marked.columns[usize::from(slot)] = column;
        }
    }
    reading
}

/// Steps a fresh machine through `ticks`. Returns the events with the tick each left on.
fn steps(ticks: &[FeedReading]) -> Vec<(usize, Event)> {
    steps_with(&spec(), ticks)
}

fn steps_with(spec: &FeedSpec, ticks: &[FeedReading]) -> Vec<(usize, Event)> {
    let mut feed = Feed::new(spec);
    let mut events = Vec::new();
    for (tick, reading) in ticks.iter().enumerate() {
        events.extend(feed.step(at(tick), reading).map(|event| (tick, event)));
    }
    while let Some(event) = feed.finish() {
        events.push((ticks.len(), event));
    }
    events
}

/// The same on the slots that carry the kill mark and the death mark on each tick, every bar
/// in column 30.
fn run(ticks: &[[u16; 2]]) -> Vec<(usize, Event)> {
    let marks = |slots: u16| -> Vec<(u8, u16)> {
        (0..16).filter(|slot| slots >> slot & 1 == 1).map(|slot| (slot, 30)).collect()
    };
    let ticks: Vec<_> = ticks.iter().map(|&[k, d]| reading(&marks(k), &marks(d))).collect();
    steps(&ticks)
}

/// The ticks the events of `ticks` left on and the ticks their times name.
fn fired(ticks: &[[u16; 2]]) -> Vec<(usize, Timestamp)> {
    run(ticks).into_iter().map(|(tick, event)| (tick, event.time)).collect()
}

const NONE: [u16; 2] = [0, 0];

fn kills(slots: u16) -> [u16; 2] {
    [slots, 0]
}

#[test]
fn an_entry_fires_once_with_the_time_it_was_first_read() {
    let mut ticks = vec![NONE; 3];
    ticks.extend([kills(0b100); 50]);
    ticks.extend([NONE; 20]);
    assert_eq!(fired(&ticks), [(4, at(3))]);
    let events = run(&ticks);
    assert_eq!(events[0].1.kind, shipped::kind("valorant", "kill"));
    assert_eq!(events[0].1.confidence.as_percent(), 90);
}

#[test]
fn one_view_fires_nothing() {
    let mut ticks = vec![NONE; 3];
    ticks.push(kills(0b100));
    ticks.extend([NONE; 20]);
    assert_eq!(fired(&ticks), []);
}

/// The entry moves up as older entries leave, and reads at no slot on the ticks between.
#[test]
fn an_entry_that_moves_up_the_list_stays_one_event() {
    let mut ticks = vec![kills(0b100); 10];
    ticks.extend([NONE; 2]);
    ticks.extend([kills(0b010); 10]);
    ticks.push(NONE);
    ticks.extend([kills(0b001); 10]);
    assert_eq!(fired(&ticks), [(1, at(0))]);
}

/// Two kills 0.3 s apart: the second tile comes below the first.
#[test]
fn a_second_entry_below_the_first_is_a_second_event() {
    let mut ticks = vec![kills(0b010); 3];
    ticks.extend([kills(0b110); 20]);
    // An older tile leaves: both move up.
    ticks.extend([kills(0b011); 20]);
    assert_eq!(fired(&ticks), [(1, at(0)), (4, at(3))]);
}

/// Both tiles moved up between two ticks and a third kill came below them.
#[test]
fn a_new_entry_on_the_tick_the_others_move_up_is_told_from_them() {
    let mut ticks = vec![kills(0b110); 10];
    ticks.extend([kills(0b111); 10]);
    assert_eq!(fired(&ticks), [(1, at(0)), (2, at(0)), (11, at(10))]);
}

/// A menu covers the list for seconds while the game still shows the entry: the mark that
/// returns is told no second time.
#[test]
fn an_entry_that_fired_is_known_for_the_time_the_game_shows_it() {
    let mut ticks = vec![kills(0b010); 5];
    ticks.extend([NONE; 40]);
    ticks.extend([kills(0b001); 10]);
    assert_eq!(fired(&ticks), [(1, at(0))]);
}

/// The game showed the entry for its whole time and took it away; the next kill of the same
/// width comes at the same slot four ticks later.
#[test]
fn an_entry_older_than_the_game_shows_one_ends_after_the_gap() {
    let after = |gap: usize| {
        let mut ticks = vec![kills(0b001); 60];
        ticks.extend(vec![NONE; gap]);
        ticks.extend([kills(0b001); 5]);
        fired(&ticks).len()
    };
    assert_eq!(after(3), 1);
    assert_eq!(after(4), 2);
}

/// Scenery passes the rule on single ticks as the view turns, here and there in the list.
#[test]
fn single_views_apart_fire_nothing() {
    let mut ticks = Vec::new();
    for _ in 0..10 {
        ticks.push(kills(0b010));
        ticks.extend([NONE; 4]);
    }
    assert_eq!(fired(&ticks), []);
}

/// A second kill's tile takes the slot of the first, which left, while the first is still
/// known: its bar stands in another column, since the victim's name is longer.
#[test]
fn a_mark_in_another_column_is_another_entry() {
    let mut ticks = vec![reading(&[(1, 30)], &[]); 10];
    ticks.extend(vec![reading(&[(1, 44)], &[]); 10]);
    // The second tile's mark, read two columns off as it moves up, is still the second.
    ticks.extend(vec![reading(&[(0, 46)], &[]); 10]);
    let times: Vec<_> = steps(&ticks).into_iter().map(|(tick, event)| (tick, event.time)).collect();
    assert_eq!(times, [(1, at(0)), (11, at(10))]);
}

/// More marks than the machine keeps entries for: the ones that never fired give way.
#[test]
fn entries_that_never_fired_give_way_to_new_ones() {
    let mut ticks = Vec::new();
    // Single views in ever new columns fill every place within the gap.
    for column in 0..40 {
        let marks: Vec<(u8, u16)> =
            (0..10).map(|slot| (slot, 60 + 5 * column + 40 * u16::from(slot))).collect();
        ticks.push(reading(&marks, &[]));
    }
    ticks.extend(vec![reading(&[(1, 30)], &[]); 5]);
    let times: Vec<_> = steps(&ticks).into_iter().map(|(tick, event)| (tick, event.time)).collect();
    assert_eq!(times, [(41, at(40))]);
}

/// The player's kill and the player's death are entries of their own marks.
#[test]
fn each_mark_has_its_own_entries_and_names_its_event() {
    let mut ticks = vec![[0b001, 0]; 5];
    ticks.extend([[0b001, 0b010]; 5]);
    let events = run(&ticks);
    let kinds: Vec<_> = events.iter().map(|(_, event)| event.kind.id()).collect();
    assert_eq!(kinds, ["kill", "death"]);
    assert_eq!(events[1].1.time, at(5));
}

/// Two entries that fire on one tick leave one a tick.
#[test]
fn the_events_of_one_tick_leave_one_a_tick() {
    let ticks = vec![kills(0b011); 5];
    assert_eq!(fired(&ticks), [(1, at(0)), (2, at(0))]);
}

/// The list test of [`spec`]: the badge's class in the columns 74 to 78 of the tested rows.
fn listed_spec() -> FeedSpec {
    FeedSpec { list: Some(FeedList { class: BADGE, columns: [74, 78], min_cells: 20 }), ..spec() }
}

/// A tile's colour where every tile has it; at the slots of `slots`.
fn tiles(masks: &mut ClassMasks, slots: u16) {
    let spec = spec();
    for slot in (0..3).filter(|slot| slots >> slot & 1 == 1) {
        let top = spec.tile_top(slot);
        fill_class(masks, BADGE, 74..79, top..top + HEIGHT);
    }
}

#[test]
fn a_scan_names_the_slots_that_hold_a_tile() {
    let mut masks = blank();
    tiles(&mut masks, 0b011);
    let top = spec().tile_top(2);
    // Fewer cells than a tile's: three rows.
    fill_class(&mut masks, BADGE, 74..79, top + 2..top + 7);
    assert_eq!(FeedRule::new(&listed_spec()).scan(&masks).tiles, 0b011);
    assert_eq!(FeedRule::new(&spec()).scan(&masks).tiles, 0, "no list test");
}

/// Regression (tuning set): a marked player card or the death report
/// below the list, or scenery beside it, starts no entry; a tile stacked from the top does,
/// where a marked slot above may read no tile of its own.
#[test]
fn a_new_entry_starts_only_on_a_tile_stacked_from_the_top() {
    let fires = |tiles: u16, deaths: &[(u8, u16)]| {
        let reading = FeedReading { tiles, ..reading(&[(2, 30)], deaths) };
        steps_with(&listed_spec(), &[reading; 5])
            .iter()
            .filter(|(_, e)| e.kind.id() == "kill")
            .count()
    };
    assert_eq!(fires(0b111, &[]), 1);
    assert_eq!(fires(0b011, &[]), 0, "no tile at the mark");
    assert_eq!(fires(0b101, &[]), 0, "a gap above");
    assert_eq!(fires(0b100, &[(1, 70)]), 0, "a gap above the marked slot");
    assert_eq!(fires(0b110, &[(0, 70)]), 1, "a marked slot above");
}

/// Regression (tuning set: 6 deaths more with the longer wait): the
/// picture darkens for most of a second as the player's death comes; the mark that returns is
/// the entry first read before, with its first time, where the gap would have forgotten it.
#[test]
fn an_entry_not_fired_yet_waits_through_a_dark_second() {
    let dark = |wait_ticks: u16| {
        let mut ticks = vec![reading(&[], &[(1, 70)])];
        ticks.extend([reading(&[], &[]); 5]);
        ticks.extend([reading(&[], &[(1, 70)]); 5]);
        let spec = FeedSpec { wait_ticks, ..spec() };
        let times: Vec<_> = steps_with(&spec, &ticks).into_iter().map(|(_, e)| e.time).collect();
        times
    };
    assert_eq!(dark(6), [at(0)]);
    assert_eq!(dark(3), [at(6)]);
}
