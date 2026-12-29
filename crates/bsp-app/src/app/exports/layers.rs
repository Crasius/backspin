//! The layers add-ons draw over a clip, gathered for an export: the same lists of shapes the player
//! shows, written to a file the worker draws from without the add-ons (`bsp_draw::reel`).
//!
//! - **Who asks.** An export's thread asks when its turn has come ([`Layers::gather`]) and waits
//!   for the file, so a queue of exports holds no drawings while it waits.
//! - **Who answers.** The add-ons speak with the window's thread, which asks them stretch by
//!   stretch in every pass, also minimized ([`follow`]), and hands each on. An export
//!   takes the layers as they stand when it starts: their places, the settings, the colours worn.
//! - **Only the layers the clip shows** ([`bsp_model::settings::LayerSettings::of_clip`]).
//! - **The next stretches** ([`AHEAD`]) are asked for while one is painted. What is held at once is
//!   those and what the places keep of the last ones.
//! - **An add-on that is switched off, or stopped too often,** leaves its layer out from there on:
//!   an export never waits for one that says nothing any more.
//! - **No file** comes of a clip no layer draws anything over.
//! - **A cancel** ends the wait at once ([`Stop`]).
//! - **A video made outside the app** (a public link's) has the same layers: the host names the
//!   clip and a file ([`Places::take_to_draw`]), a thread of its own waits for them as an export's
//!   does, and the host hears whether anything is drawn. Each drawing brings its result over a
//!   channel of its own ([`ForHost`]): the next host numbers its asks from the start again, so the
//!   number alone does not say whose a late result is.

use std::fs::File;
use std::io::{self, BufWriter};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use backspin_contract::clip::ClipId;
use backspin_contract::drawing::Drawing;
use backspin_contract::encode;
use backspin_contract::link::Condition;
use backspin_contract::op::{Fault, FaultKind};
use backspin_contract::place::{Content, Place};
use bsp_draw::reel::{Reel, Stands, Stretch, Writer};
use bsp_i18n::t;
use bsp_model::clip::Trim;
use bsp_model::clip::overlay::Place as Stood;
use bsp_store::library::ClipEntry;
use bsp_store::library::input::input_path;
use egui::{Context, Rect, pos2};
use ui_editor::logic::layers::{STRETCH, Steps, part_rect, size_for, stand};
use ui_theme::theme::{self, Palette};
use ui_view::{Added, Places, drawing};

use super::worker::JobFile;
use crate::app::App;
use crate::app::host::{self, line::State};

/// The stretches asked for beyond the one that is waited for.
const AHEAD: u64 = 2;
/// The most stretches handed on in one pass: a long clip whose drawings are all there already
/// must not hold the window's frame.
const A_PASS: usize = 4;

/// What an export's thread hears.
enum Fed {
    Reel(Reel),
    Stretch(Stretch),
    End,
    Stop,
}

/// An export's thread that waits for the layers of a clip.
struct Wanted {
    source: PathBuf,
    range: Option<Trim>,
    to: Sender<Fed>,
}

/// Why there is no file of layers and no export either.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoLayers {
    Cancelled,
    /// The file could not be written; the log says why.
    NoFile,
}

/// Ends the wait of an export's thread, from any other.
pub struct Stop(Sender<Fed>);

impl Stop {
    pub fn now(&self) {
        // A thread that waits no more has what it wanted.
        let _ended = self.0.send(Fed::Stop);
    }
}

/// What the exports' threads and the window's share (module doc).
#[derive(Clone, Default)]
pub struct Layers(Arc<Shared>);

#[derive(Default)]
struct Shared {
    wanted: Mutex<Vec<Wanted>>,
    /// Wakes the window.
    ctx: OnceLock<Context>,
}

impl Layers {
    /// The window that gathers from here on.
    pub(super) fn wake_with(&self, ctx: &Context) {
        self.0.ctx.get_or_init(|| ctx.clone());
    }

    /// The layers over `range` of the clip `source` as a file in `dir`, or none when nothing is
    /// drawn over it. It waits for the add-ons, so it is for an export's own thread; `stops` gets
    /// what ends the wait.
    pub(super) fn gather(
        &self,
        (source, range): (&Path, Option<Trim>),
        dir: &Path,
        stops: impl FnOnce(Stop),
    ) -> Result<Option<JobFile>, NoLayers> {
        let Some((stop, asked)) = self.ask(source, range) else { return Ok(None) };
        stops(stop);
        asked.write(dir)
    }

    /// Asks the window for the layers, and does not wait for them; `None` without a window.
    pub(in crate::app) fn ask(
        &self,
        source: &Path,
        range: Option<Trim>,
    ) -> Option<(Stop, AskedFor)> {
        let ctx = self.0.ctx.get()?;
        let (to, from) = mpsc::channel();
        let stop = Stop(to.clone());
        let wanted = Wanted { source: source.to_path_buf(), range, to };
        self.0.wanted.lock().unwrap_or_else(PoisonError::into_inner).push(wanted);
        ctx.request_repaint();
        Some((stop, AskedFor(from)))
    }
}

/// Layers on their way to an export's thread.
pub(in crate::app) struct AskedFor(Receiver<Fed>);

impl AskedFor {
    /// Waits for them and writes them into a file in `dir`.
    pub fn write(&self, dir: &Path) -> Result<Option<JobFile>, NoLayers> {
        self.write_into(|| JobFile::named(dir, "export-layers", "bin"))
    }

    /// Waits for them and writes them into the file `named` gives.
    fn write_into(
        &self,
        named: impl Fn() -> io::Result<JobFile>,
    ) -> Result<Option<JobFile>, NoLayers> {
        write(&self.0, named).unwrap_or_else(|error| {
            tracing::warn!(%error, "export: the layers of the add-ons were not written");
            Err(NoLayers::NoFile)
        })
    }
}

/// Writes what comes to its end; the file is made with the first stretch.
fn write(
    from: &Receiver<Fed>,
    named: impl Fn() -> io::Result<JobFile>,
) -> io::Result<Result<Option<JobFile>, NoLayers>> {
    let mut reel = Reel::default();
    let mut made: Option<(JobFile, Writer<BufWriter<File>>)> = None;
    loop {
        match from.recv() {
            Ok(Fed::Reel(own)) => reel = own,
            Ok(Fed::Stretch(stretch)) => {
                if let Some((_, writer)) = &mut made {
                    writer.add(&stretch)?;
                    continue;
                }
                let file = named()?;
                let out = BufWriter::new(File::create(file.path())?);
                let mut writer = Writer::new(out, &reel)?;
                writer.add(&stretch)?;
                made = Some((file, writer));
            }
            Ok(Fed::End) => {
                let Some((file, writer)) = made else { return Ok(Ok(None)) };
                writer.finish()?;
                return Ok(Ok(Some(file)));
            }
            Ok(Fed::Stop) | Err(_) => return Ok(Err(NoLayers::Cancelled)),
        }
    }
}

/// The window's side: what is being gathered.
pub(super) struct Gatherer {
    pub layers: Layers,
    runs: Vec<Run>,
    for_host: Vec<ForHost>,
}

/// A file the host there is asked for (module doc). Dropped, it is cancelled, and what its thread
/// still brings goes nowhere, its file with it.
struct ForHost {
    ask: u64,
    stop: Stop,
    made: Receiver<Made>,
}

type Made = Result<Option<JobFile>, NoLayers>;

impl Drop for ForHost {
    fn drop(&mut self) {
        self.stop.now();
    }
}

impl Gatherer {
    pub fn new(layers: Layers) -> Self {
        Self { layers, runs: Vec::new(), for_host: Vec::new() }
    }

    /// The host waits no longer for the answer to `ask`.
    pub fn stop(&mut self, ask: u64) {
        self.for_host.retain(|drawing| drawing.ask != ask);
    }

    /// The host that asked is gone.
    pub fn forget_host(&mut self) {
        self.for_host.clear();
    }

    #[cfg(test)]
    pub fn wait_for_drawing(&mut self) {
        let [drawing] = self.for_host.as_mut_slice() else { panic!("one is under way") };
        let made = drawing.made.recv().unwrap();
        let (tell, told) = mpsc::channel();
        tell.send(made).unwrap();
        drawing.made = told;
    }
}

/// One clip's layers on their way.
struct Run {
    to: Sender<Fed>,
    clip: ClipId,
    size: [u32; 2],
    steps: Steps,
    /// The stretch to hand on next, and the last one.
    next: u64,
    last: u64,
    /// The lowest first, each with the place the user gave it.
    layers: Vec<(Arc<str>, Arc<str>, Option<Stood>)>,
}

/// Takes the clips the host wants the layers of, and tells it of those that are done (module doc).
fn serve_host(app: &mut App, ctx: &Context) {
    for (ask, clip, file) in app.host.places.take_to_draw() {
        let gatherer = &mut app.exports.gatherer;
        let entry = host::library_id(clip).and_then(|clip| app.library.entry(clip));
        let asked = entry.and_then(|entry| gatherer.layers.ask(&entry.video_path, None));
        let Some((stop, asked)) = asked else {
            app.host.places.answer(ask, Ok(encode(&false)));
            continue;
        };
        let ((tell, made), ctx) = (mpsc::channel(), ctx.clone());
        let work = move || {
            // The file goes when nobody waits for it any more.
            let _unwanted = tell.send(asked.write_into(|| Ok(JobFile::at(file.clone()))));
            ctx.request_repaint();
        };
        match std::thread::Builder::new().name("host-layers".to_owned()).spawn(work) {
            Ok(_) => gatherer.for_host.push(ForHost { ask, stop, made }),
            Err(error) => app.host.places.answer(ask, Err(not_drawn(error.to_string()))),
        }
    }
    let places = &app.host.places;
    app.exports.gatherer.for_host.retain(|drawing| {
        let made = match drawing.made.try_recv() {
            Err(TryRecvError::Empty) => return true,
            Err(TryRecvError::Disconnected) => Err(NoLayers::NoFile),
            Ok(made) => made,
        };
        let result = made.map(|made| encode(&made.map(JobFile::keep).is_some()));
        places.answer(drawing.ask, result.map_err(|_| not_drawn(t!("ask.not_drawn"))));
        false
    });
}

fn not_drawn(text: impl Into<String>) -> Fault {
    Fault { kind: FaultKind::Failed, text: text.into() }
}

/// Every pass, after the host's messages were taken (module doc, Who answers).
pub(super) fn follow(app: &mut App, ctx: &Context) {
    serve_host(app, ctx);
    let waits = !app.host.places.is_known() && matches!(app.host.state(), State::Starting);
    if !waits {
        let shared = Arc::clone(&app.exports.gatherer.layers.0);
        let wanted =
            std::mem::take(&mut *shared.wanted.lock().unwrap_or_else(PoisonError::into_inner));
        for wanted in wanted {
            let to = wanted.to.clone();
            match begin(app, wanted) {
                Some(run) => app.exports.gatherer.runs.push(run),
                // A thread that waits no more was cancelled.
                None => drop(to.send(Fed::End)),
            }
        }
    }
    if app.exports.gatherer.runs.is_empty() {
        return;
    }
    let palette = theme::on_picture(ctx);
    let places = &app.host.places;
    app.exports.gatherer.runs.retain_mut(|run| {
        let mut handed = 0;
        while handed < A_PASS && run.step(places, &palette) {
            handed += 1;
            if run.next > run.last {
                drop(run.to.send(Fed::End));
                return false;
            }
        }
        if handed > 0 {
            ctx.request_repaint();
        }
        true
    });
}

/// The layers of add-ons that can stand over the clip of `entry`.
pub(super) fn over(app: &App, entry: &ClipEntry) -> Vec<Rc<Added>> {
    let mut all = app.host.places.at(&Place::Overlay, Some(entry.sidecar.game.as_str()));
    all.retain(|added| !added.contribution.needs_input || input_path(&entry.video_path).is_file());
    all
}

/// The run for `wanted`; `None` when no layer stands over its clip.
fn begin(app: &App, wanted: Wanted) -> Option<Run> {
    let Wanted { source, range, to } = wanted;
    let entry = app.library.entries().iter().find(|entry| entry.video_path == source)?;
    let sidecar = &entry.sidecar;
    let shown = app.settings.settings().layers.of_clip(sidecar);
    let layers: Vec<_> = over(app, entry)
        .iter()
        .filter(|added| shown.shows(&added.addon, &added.contribution.id))
        .map(|added| {
            let name = (added.addon.clone(), added.contribution.id.clone());
            let kept = app.ui_state.layers.iter().find(|(own, _)| *own == name);
            (name.0.into(), name.1.into(), kept.map(|(_, place)| *place))
        })
        .collect();
    let steps = Steps::of(sidecar.video.frame_rate);
    let size = size_for((sidecar.video.width, sidecar.video.height));
    let count = u32::try_from(layers.len()).ok().filter(|count| *count > 0)?;
    #[expect(clippy::cast_precision_loss, reason = "at most 16,384")]
    let points = size.map(|side| side as f32);
    to.send(Fed::Reel(Reel { size: points, step_us: steps.us(), layers: count })).ok()?;
    let stretch = |at| steps.at(at) / u64::from(STRETCH);
    Some(Run {
        to,
        clip: host::contract_id(entry.id),
        size,
        steps,
        next: range.map_or(0, |range| stretch(range.start)),
        last: stretch(range.map_or(sidecar.duration, |range| range.end)),
        layers,
    })
}

impl Run {
    /// Hands the next stretch on when every layer's is there, and asks for the ones after it;
    /// whether it did.
    fn step(&mut self, places: &Places, palette: &Palette) -> bool {
        let mut made = Vec::new();
        let mut is_whole = true;
        for (at, (addon, contribution, kept)) in (0..).zip(&self.layers) {
            let Some(added) = there(places, (addon, contribution)) else { continue };
            for ahead in (self.next + 1..=self.next + AHEAD).filter(|own| *own <= self.last) {
                places.show(&added, self.about(ahead));
            }
            let Some(content) = places.show(&added, self.about(self.next)) else {
                is_whole = false;
                continue;
            };
            if let Content::Frames(frames) = &*content {
                let first = self.next * u64::from(STRETCH);
                made.extend(self.stretch((at, first), (&added, frames, *kept), palette));
            }
        }
        if !is_whole {
            return false;
        }
        for stretch in made {
            // A thread that waits no more was cancelled: the run goes on to its end in no time.
            if self.to.send(Fed::Stretch(stretch)).is_err() {
                self.next = self.last;
                break;
            }
        }
        self.next += 1;
        true
    }

    fn about(&self, stretch: u64) -> backspin_contract::link::About {
        self.steps.about(self.clip, self.size, (stretch * u64::from(STRETCH), STRETCH))
    }

    /// The `frames` of a layer for the file; `None` when nothing is drawn on them.
    fn stretch(
        &self,
        (layer, first): (u32, u64),
        (added, frames, kept): (&Added, &[Drawing], Option<Stood>),
        palette: &Palette,
    ) -> Option<Stretch> {
        let drawn = frames.iter().find(|drawing| !drawing.shapes.is_empty())?;
        #[expect(clippy::cast_precision_loss, reason = "at most 16,384")]
        let [width, height] = self.size.map(|side| side as f32);
        let picture = Rect::from_min_max(pos2(0.0, 0.0), pos2(width, height));
        let stood = stand((&added.contribution, drawn), self.size, kept, picture);
        let stands = stood.map_or_else(Stands::default, |(place, extent)| {
            let rect = part_rect(place, extent, picture);
            let middle = [rect.center().x / width, rect.center().y / height];
            Stands { middle, point: rect.height() / drawn.size[1].max(1.0) / height }
        });
        let frames = frames.iter().map(|drawing| drawing::settled(drawing, palette)).collect();
        Some(Stretch { layer, stands, first, frames })
    }
}

/// The layer while its add-on is on and has not stopped too often.
fn there(places: &Places, (addon, contribution): (&str, &str)) -> Option<Added> {
    let addons = places.addons();
    let own = addons.iter().find(|own| own.package.id == addon && own.is_on)?;
    if matches!(own.condition, Condition::Paused(_) | Condition::Cannot(_)) {
        return None;
    }
    let all = &own.package.setup.contributions;
    let contribution = all.iter().find(|own| own.id == contribution)?.clone();
    Some(Added { addon: addon.to_owned(), addon_name: own.package.name.clone(), contribution })
}
