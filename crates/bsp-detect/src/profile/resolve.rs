//! Resolving the parsed `profile.json` ([`format`](mod@format)) into the checked specs of the
//! rules: class names to indices, masks decoded, event ids to their game's definitions, every
//! threshold within the range its rule handles. The banner, the dead-state rule, the kill
//! marker, the emblem ring, the disc row and the feed each have their resolver; the checks they
//! share stay in the parent module.

use bsp_model::detect::ColourClass;
use bsp_model::event::EventDef;
use bsp_model::time::TimeSpan;

use super::format::{self, DeadFile, DiscsFile, FeedFile, MarkerFile, ProfileFile, RingFile};
use super::{
    Action, Badge, BannerSpec, Confirmed, DeadCheck, DeadSpec, DiscCap, DiscKind, DiscSpec,
    FeedList, FeedMark, FeedSpec, Fuse, Layout, MAX_ACTIONS, MAX_BANDS, MAX_COLUMN_MIN_CELLS,
    MAX_DEAD_CHECKS, MAX_FEED_MARKS, MAX_FEED_SLOTS, MAX_LAYOUTS, MAX_MARKER_GRID, MAX_MASK_BYTES,
    MarkerSpec, Plate, ProfileError, RingSpec, TextMask, class_index, class_list, declared,
    invalid, range_ok, region_ok,
};

pub(super) fn resolve_banner<'a>(
    (file, b): (&ProfileFile, &format::BannerFile),
    events: &[&'static EventDef],
    read: &dyn Fn(&str) -> Result<&'a [u8], ProfileError>,
) -> Result<BannerSpec, ProfileError> {
    let r = b.region;
    if !region_ok(&r) {
        return Err(invalid(format!("banner region out of range: {r:?}")));
    }
    let band_ok = (1..=r.grid_h).contains(&b.band.rows)
        && range_ok(b.band.top, r.grid_h - b.band.rows)
        && (1..=MAX_BANDS).contains(&b.band.max_bands)
        && (1..=MAX_COLUMN_MIN_CELLS).contains(&b.column_min_cells)
        && u16::from(b.column_min_cells) <= b.band.rows;
    let layout_ok = range_ok(b.name.width, r.grid_w)
        && b.name.width[0] >= 1
        && b.word.search <= r.grid_w
        && (0.0..=1.0).contains(&b.centre.at)
        && b.centre.tolerance >= 0.0
        && (2..=256).contains(&b.signature_bins);
    if !band_ok || !layout_ok {
        return Err(invalid(format!("banner thresholds out of range: {b:?}")));
    }
    if b.actions.is_empty() || b.actions.len() > MAX_ACTIONS {
        return Err(invalid(format!("{} banner actions; 1 to {MAX_ACTIONS} fit", b.actions.len())));
    }
    if b.layouts.is_empty() || b.layouts.len() > MAX_LAYOUTS {
        return Err(invalid(format!("{} banner layouts; 1 to {MAX_LAYOUTS} fit", b.layouts.len())));
    }
    let layouts = b
        .layouts
        .iter()
        .map(|l| resolve_layout(l, &file.classes))
        .collect::<Result<Vec<_>, _>>()?;
    // A word that stands alone records the class of the first layout that reads it.
    let alone_class = layouts.iter().find(|l| l.alone()).map(|l| l.word_class);
    let actions = b
        .actions
        .iter()
        .map(|a| resolve_action(a, (&file.classes, events), b, alone_class, read))
        .collect::<Result<Vec<_>, _>>()?;
    let plate = match &b.plate {
        Some(p) if p.min_share > 0.0 && p.min_share <= 1.0 => {
            Some(Plate { class: class_index(&file.classes, &p.class)?, min_share: p.min_share })
        }
        Some(p) => {
            return Err(invalid(format!("plate min_share {} is not in (0, 1]", p.min_share)));
        }
        None => None,
    };
    let is_name = |class: u8| layouts.iter().any(|l| l.name_classes.contains(&class));
    if let Some(action) = actions.iter().find(|a| !a.alone && !is_name(a.name_class)) {
        return Err(invalid(format!("{}: its name class is not a name class", action.word)));
    }
    if let Some(layout) = b.layouts.iter().zip(&layouts).find_map(|(file, layout)| {
        (!actions.iter().any(|a| a.alone == layout.alone())).then_some(file)
    }) {
        return Err(invalid(format!("the layout of {} reads no action", layout.word_class)));
    }
    Ok(BannerSpec {
        region: r,
        layouts,
        band: b.band,
        column_min_cells: b.column_min_cells,
        name: b.name,
        word: b.word,
        centre: b.centre,
        signature_bins: b.signature_bins,
        plate,
        newest_on_top: b.newest_on_top,
        actions,
    })
}

fn resolve_layout(
    layout: &format::LayoutFile,
    classes: &[ColourClass],
) -> Result<Layout, ProfileError> {
    let word_class = class_index(classes, &layout.word_class)?;
    if layout.name_classes.is_empty() {
        return Ok(Layout { word_class, name_classes: Vec::new() });
    }
    let name_classes = class_list(classes, &layout.name_classes, "banner name classes")?;
    // Colours cannot tell a word from a name of its own class; a contrast class leaves it to
    // the gap between them.
    let by_contrast = classes.get(usize::from(word_class)).is_some_and(|c| c.contrast.is_some());
    if name_classes.contains(&word_class) && !by_contrast {
        return Err(invalid(format!("{} is the word's class and a name's", layout.word_class)));
    }
    Ok(Layout { word_class, name_classes })
}

fn resolve_action<'a>(
    action: &format::ActionFile,
    (classes, events): (&[ColourClass], &[&'static EventDef]),
    banner: &format::BannerFile,
    alone_class: Option<u8>,
    read: &dyn Fn(&str) -> Result<&'a [u8], ProfileError>,
) -> Result<Action, ProfileError> {
    let (grid_w, bins) = (banner.region.grid_w, banner.signature_bins);
    let event = declared(events, &action.event, &action.word)?;
    let (name_class, gap) = match (action.alone, alone_class, action.gap) {
        (false, _, Some(gap)) => (class_index(classes, &action.name_class)?, gap),
        (true, Some(class), None) if action.name_class.is_empty() => (class, [0, 0]),
        _ => {
            let reason = format!(
                "{}: a word has a name beside it (name_class, gap) or stands alone, read by a \
                 layout without name classes",
                action.word
            );
            return Err(invalid(reason));
        }
    };
    let ranges_ok = range_ok(action.width, grid_w)
        && action.width[0] >= 1
        && range_ok(gap, grid_w)
        && action.name_width.is_none_or(|width| !action.alone && range_ok(width, grid_w))
        && action.word_gap.is_none_or(|gap| !action.alone && gap < grid_w)
        && !(action.name_class_only && action.alone)
        && (-1.0..=1.0).contains(&action.min_score);
    if !ranges_ok {
        return Err(invalid(format!("{}: thresholds out of range", action.word)));
    }
    let bytes = read(&action.mask)?;
    if bytes.len() > MAX_MASK_BYTES {
        return Err(ProfileError::MaskTooLarge { file: action.mask.clone(), size: bytes.len() });
    }
    let mask_error = |reason: String| ProfileError::Mask { file: action.mask.clone(), reason };
    let mask = TextMask::from_png(bytes).map_err(mask_error)?;
    if crate::banner::mask_signature(&mask, bins).is_none() {
        return Err(mask_error("holds no word to correlate with".to_owned()));
    }
    Ok(Action {
        word: action.word.clone(),
        event,
        alone: action.alone,
        rank: action.rank,
        name_class,
        name_class_only: action.name_class_only,
        width: action.width,
        gap,
        name_width: action.name_width,
        word_gap: action.word_gap,
        min_score: action.min_score,
        mask,
    })
}

pub(super) fn resolve_dead(
    dead: &DeadFile,
    classes: &[ColourClass],
) -> Result<DeadSpec, ProfileError> {
    let count = dead.checks.len();
    if count == 0 || count > MAX_DEAD_CHECKS {
        return Err(invalid(format!("{count} dead-state checks; 1 to {MAX_DEAD_CHECKS} fit")));
    }
    let combine_ok = dead.hold_checks >= 1
        && dead.hold_checks <= dead.enter_checks
        && usize::from(dead.enter_checks) <= count
        && dead.mixed_ticks >= 1
        && dead.release_ticks >= 1;
    if !combine_ok {
        return Err(invalid(format!(
            "dead state: enter on {} (after {} ticks in mixed classes), hold on {}, release after \
             {} ticks does not fit {count} checks",
            dead.enter_checks, dead.mixed_ticks, dead.hold_checks, dead.release_ticks
        )));
    }
    let checks = dead
        .checks
        .iter()
        .map(|c| {
            let r = c.region;
            let last_row = r.grid_h.saturating_sub(1);
            let apart = c.lit_rows[1] < c.clear_rows[0] || c.clear_rows[1] < c.lit_rows[0];
            let ok = region_ok(&r)
                && range_ok(c.lit_rows, last_row)
                && range_ok(c.clear_rows, last_row)
                && apart
                && c.min_lit > 0.0
                && c.min_lit <= 1.0
                && (0.0..1.0).contains(&c.max_clear);
            if !ok {
                return Err(invalid(format!("dead-state check {}: out of range: {c:?}", c.name)));
            }
            Ok(DeadCheck {
                name: c.name.clone(),
                region: r,
                lit_rows: c.lit_rows,
                clear_rows: c.clear_rows,
                min_lit: c.min_lit,
                max_clear: c.max_clear,
                stay_ticks: c.stay_ticks,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(DeadSpec {
        classes: class_list(classes, &dead.classes, "dead-state classes")?,
        checks,
        enter_checks: dead.enter_checks,
        mixed_ticks: dead.mixed_ticks,
        hold_checks: dead.hold_checks,
        release_ticks: dead.release_ticks,
        settle_ticks: dead.settle_ticks,
    })
}

pub(super) fn resolve_marker(
    marker: &MarkerFile,
    classes: &[ColourClass],
    (events, actions): (&[&'static EventDef], &[Action]),
) -> Result<MarkerSpec, ProfileError> {
    let r = marker.region;
    // Half a side, the radii a stroke can have.
    let reach = r.grid_w / 2;
    let square = r.grid_w == r.grid_h && (2..=MAX_MARKER_GRID).contains(&r.grid_w);
    let strokes_ok = marker.stroke < marker.beside[0]
        && range_ok(marker.beside, reach)
        && range_ok(marker.length, reach)
        && marker.length[0] >= 2
        && (0.0..1.0).contains(&marker.max_beside);
    if !region_ok(&r) || !square || !strokes_ok || marker.confidence > 100 {
        return Err(invalid(format!("kill marker out of range: {marker:?}")));
    }
    let event = declared(events, &marker.event, "kill marker")?;
    let confirms = Confirmed::of(event.def(), actions, events);
    if confirms.is_empty() {
        return Err(invalid(format!(
            "kill marker: no banner action reports `{}` or a kind that counts as it",
            marker.event
        )));
    }
    Ok(MarkerSpec {
        region: r,
        class: class_index(classes, &marker.class)?,
        event,
        confirms,
        stroke: marker.stroke,
        beside: marker.beside,
        length: marker.length,
        max_beside: marker.max_beside,
        debounce: TimeSpan::from_millis(i64::from(marker.debounce_ms)),
        lookback: TimeSpan::from_millis(i64::from(marker.lookback_ms)),
        confidence: marker.confidence,
    })
}

pub(super) fn resolve_ring(
    ring: &RingFile,
    classes: &[ColourClass],
    events: &[&'static EventDef],
) -> Result<RingSpec, ProfileError> {
    let r = ring.region;
    let reach = r.grid_w / 2;
    let square = r.grid_w == r.grid_h && (2..=MAX_MARKER_GRID).contains(&r.grid_w);
    let radii = usize::from(ring.radius[1].saturating_sub(ring.radius[0])) + 1;
    let shape_ok = range_ok(ring.radius, reach)
        && ring.radius[0] > ring.clear[1]
        && ring.radius[1] + ring.clear[1] <= reach
        && radii <= crate::ring::MAX_RADII
        && ring.width < ring.clear[0]
        && ring.clear[0] <= ring.clear[1]
        && (8..=64).contains(&ring.sectors)
        && (1..=ring.sectors).contains(&ring.min_sectors)
        && (0.0..1.0).contains(&ring.max_clear);
    if !region_ok(&r) || !square || !shape_ok {
        return Err(invalid(format!("emblem ring out of range: {ring:?}")));
    }
    Ok(RingSpec {
        region: r,
        class: class_index(classes, &ring.class)?,
        event: declared(events, &ring.event, "emblem ring")?,
        rank: ring.rank,
        radius: ring.radius,
        width: ring.width,
        sectors: ring.sectors,
        min_sectors: ring.min_sectors,
        clear: ring.clear,
        max_clear: ring.max_clear,
    })
}

/// The most centre rows and radii a disc row tries: our own bound, 16 shapes a centre.
const MAX_DISC_SHAPES: usize = 4;

/// The disc row of `file`, which stands only beside a banner whose words a tally counts.
pub(super) fn resolve_discs(
    file: &ProfileFile,
    banner: Option<&BannerSpec>,
    fuse: Option<&Fuse>,
    events: &[&'static EventDef],
) -> Result<Option<DiscSpec>, ProfileError> {
    match (&file.discs, banner, fuse) {
        (None, ..) => Ok(None),
        (Some(discs), Some(banner), Some(Fuse::Tally(_))) => {
            resolve_disc_row(discs, (&file.classes, events), banner).map(Some)
        }
        (Some(_), ..) => {
            Err(invalid("discs: only beside a banner whose words a tally counts".to_owned()))
        }
    }
}

fn resolve_disc_row(
    discs: &DiscsFile,
    (classes, events): (&[ColourClass], &[&'static EventDef]),
    banner: &BannerSpec,
) -> Result<DiscSpec, ProfileError> {
    let r = discs.region;
    let largest = discs.radii.iter().copied().max().unwrap_or(0);
    let smallest = discs.radii.iter().copied().min().unwrap_or(0);
    let reach = u32::from(largest) + u32::from(discs.outside[1]) + 1;
    let unit = |share: f32| (0.0..=1.0).contains(&share);
    let shape_ok = (1..=MAX_DISC_SHAPES).contains(&discs.rows.len())
        && (1..=MAX_DISC_SHAPES).contains(&discs.radii.len())
        && discs.rows.iter().all(|&row| row < r.grid_h)
        && smallest > discs.fill_inset.max(discs.text_inset)
        && discs.rim_width > 0.0
        && discs.rim_width < f32::from(discs.outside[0])
        && discs.outside[0] <= discs.outside[1]
        && 2 * reach < u32::from(r.grid_w)
        && (8..=64).contains(&discs.sectors)
        && (1..=discs.sectors).contains(&discs.min_sectors);
    let scan_ok = (1..=crate::disc::MAX_STEP).contains(&discs.step)
        && (1..=r.grid_w).contains(&discs.candidate.width)
        && discs.candidate.from_row < r.grid_h
        && [discs.min_fill, discs.min_quarter_fill, discs.max_outside_quarter, discs.max_outside]
            .into_iter()
            .all(unit)
        && discs.kinds.len() <= crate::disc::MAX_KINDS;
    if !region_ok(&r) || r.grid_h > crate::disc::MAX_GRID_ROWS || !shape_ok || !scan_ok {
        return Err(invalid(format!("disc row out of range: {discs:?}")));
    }
    let cap = discs
        .cap
        .as_ref()
        .map(|cap| {
            class_index(classes, &cap.class)
                .map(|class| DiscCap { class, max_cells: cap.max_cells })
        })
        .transpose()?;
    let kinds = discs
        .kinds
        .iter()
        .map(|kind| {
            let event = declared(events, &kind.event, "disc kind")?;
            if !banner.actions.iter().any(|action| action.event == event) {
                return Err(invalid(format!(
                    "disc kind `{}`: no banner action reports it, so the tally has no count of it",
                    kind.event
                )));
            }
            let class = class_index(classes, &kind.class)?;
            Ok(DiscKind { class, min_cells: kind.min_cells, event })
        })
        .collect::<Result<Vec<_>, _>>()?;
    // A banner cell's column as a fraction of the frame, then as a column of the disc grid.
    let b = banner.region;
    let scale = b.w / f32::from(b.grid_w) * f32::from(r.grid_w) / r.w;
    let offset = (b.x - r.x) / r.w * f32::from(r.grid_w);
    Ok(DiscSpec {
        region: r,
        rim: class_index(classes, &discs.rim_class)?,
        fill: class_index(classes, &discs.fill_class)?,
        rows: discs.rows.clone(),
        radii: discs.radii.clone(),
        rim_width: discs.rim_width,
        sectors: discs.sectors,
        min_sectors: discs.min_sectors,
        fill_inset: discs.fill_inset,
        text_inset: discs.text_inset,
        outside: discs.outside,
        step: discs.step,
        candidate: discs.candidate,
        min_fill: discs.min_fill,
        min_quarter_fill: discs.min_quarter_fill,
        outside_quarters: discs.outside_quarters,
        max_outside_quarter: discs.max_outside_quarter,
        max_outside: discs.max_outside,
        cap,
        min_apart: discs.min_apart,
        word_reach: discs.word_reach,
        kinds,
        word_map: [scale, offset],
    })
}

pub(super) fn resolve_feed(
    feed: &FeedFile,
    classes: &[ColourClass],
    events: &[&'static EventDef],
) -> Result<FeedSpec, ProfileError> {
    let r = feed.region;
    let (bar, nose) = (feed.bar, feed.nose);
    // The rows the list takes: every slot's tile lies inside the grid, with the rows above the
    // first and below the last in which a bar must end.
    let rows = u32::from(feed.first_row)
        + u32::from(feed.slots.saturating_sub(1)) * u32::from(feed.pitch)
        + u32::from(feed.height)
        + u32::from(bar.cap);
    let list_ok = (1..=MAX_FEED_SLOTS).contains(&feed.slots)
        && feed.height >= 4
        && feed.pitch >= feed.height
        && feed.first_row >= bar.cap
        && bar.cap <= feed.height / 2
        && rows <= u32::from(r.grid_h);
    let tested =
        u32::from(feed.height.saturating_sub(2 * bar.inset)).div_ceil(bar.step.max(1).into());
    let bar_ok = bar.step >= 1
        && (1..=crate::banner::bits::MAX_PLANES).contains(&usize::from(bar.min_rows))
        && u32::from(bar.min_rows) <= tested;
    let [nose_first, nose_last] = nose.rows;
    let ([corner_near, corner_far], [tip_near, tip_far]) = (nose.corner_columns, nose.tip_columns);
    let nose_ok = nose.reach >= 1
        && range_ok(nose.rows, feed.height.saturating_sub(1))
        && nose.corner_rows >= 1
        && nose.corner_rows <= nose_first
        && nose_last < feed.height.saturating_sub(nose.corner_rows)
        && (1..=corner_far).contains(&corner_near)
        && (nose.reach + 1..=tip_far).contains(&tip_near)
        && nose.min_cells >= 1;
    let counts_ok = feed.fire_ticks >= 1
        && feed.life_ticks > feed.gap_ticks
        && feed.life_ticks > feed.wait_ticks
        && feed.late_ms >= feed.pair_ms;
    if !region_ok(&r) || !list_ok || !bar_ok || !nose_ok || !counts_ok || feed.confidence > 100 {
        return Err(invalid(format!("feed out of range: {feed:?}")));
    }
    if feed.marks.is_empty() || feed.marks.len() > MAX_FEED_MARKS {
        return Err(invalid(format!("{} feed marks; 1 to {MAX_FEED_MARKS} fit", feed.marks.len())));
    }
    let mut marks = [None; MAX_FEED_MARKS];
    for (slot, mark) in marks.iter_mut().zip(&feed.marks) {
        let twice = feed.marks.iter().filter(|other| other.side == mark.side).count() > 1;
        if twice {
            return Err(invalid(format!("feed mark's side named twice: {mark:?}")));
        }
        *slot = Some(resolve_feed_mark(feed, mark, classes, events)?);
    }
    let list = feed.list.as_ref().map(|list| resolve_feed_list(feed, list, classes)).transpose()?;
    Ok(FeedSpec {
        region: r,
        class: class_index(classes, &feed.class)?,
        first_row: feed.first_row,
        pitch: feed.pitch,
        slots: feed.slots,
        height: feed.height,
        bar,
        nose,
        marks,
        drift: feed.drift,
        fire_ticks: feed.fire_ticks,
        gap_ticks: feed.gap_ticks,
        wait_ticks: feed.wait_ticks,
        life_ticks: feed.life_ticks,
        confidence: feed.confidence,
        pair: TimeSpan::from_millis(i64::from(feed.pair_ms)),
        late: TimeSpan::from_millis(i64::from(feed.late_ms)),
        list,
    })
}

/// The list test of `feed`: its columns inside the grid, and no more cells than it tests (the
/// bar's rows of a slot in its columns).
fn resolve_feed_list(
    feed: &FeedFile,
    list: &format::ListFile,
    classes: &[ColourClass],
) -> Result<FeedList, ProfileError> {
    let rows = u32::from(feed.height.saturating_sub(2 * feed.bar.inset));
    let cells = u32::from(list.columns[1].saturating_sub(list.columns[0]) + 1)
        * rows.div_ceil(feed.bar.step.max(1).into());
    let ok = range_ok(list.columns, feed.region.grid_w.saturating_sub(1))
        && (1..=cells).contains(&u32::from(list.min_cells));
    if !ok {
        return Err(invalid(format!("feed list out of range: {list:?}")));
    }
    Ok(FeedList {
        class: class_index(classes, &list.class)?,
        columns: list.columns,
        min_cells: list.min_cells,
    })
}

/// One mark of `feed`: its nose, its clear corners and its badge lie inside the grid on the
/// mark's side, and the badge on the tile's rows.
fn resolve_feed_mark(
    feed: &FeedFile,
    mark: &format::FeedMarkFile,
    classes: &[ColourClass],
    events: &[&'static EventDef],
) -> Result<FeedMark, ProfileError> {
    let grid_w = feed.region.grid_w;
    let badge = match &mark.badge {
        None => None,
        Some(badge) => {
            let [near, far] = badge.columns;
            let cells = u32::from(far.saturating_sub(near) + 1)
                * u32::from(badge.rows[1].saturating_sub(badge.rows[0]) + 1);
            let ok = (1..=far).contains(&near)
                && range_ok(badge.rows, feed.height.saturating_sub(1))
                && (1..=cells).contains(&u32::from(badge.min_cells));
            if !ok {
                return Err(invalid(format!("feed badge out of range: {badge:?}")));
            }
            Some(Badge {
                class: class_index(classes, &badge.class)?,
                columns: badge.columns,
                rows: badge.rows,
                min_cells: badge.min_cells,
            })
        }
    };
    let beside = feed.nose.corner_columns[1]
        .max(feed.nose.tip_columns[1])
        .max(badge.map_or(0, |badge| badge.columns[1]));
    let inside = range_ok(mark.columns, grid_w.saturating_sub(1))
        && match mark.side {
            format::Side::Left => mark.columns[0] >= beside,
            format::Side::Right => {
                u32::from(mark.columns[1]) + u32::from(beside) < u32::from(grid_w)
            }
        };
    if !inside {
        return Err(invalid(format!("feed mark out of range: {mark:?}")));
    }
    Ok(FeedMark {
        event: declared(events, &mark.event, "feed mark")?,
        side: mark.side,
        columns: mark.columns,
        badge,
    })
}
