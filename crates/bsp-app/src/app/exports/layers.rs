//! What lies over a clip, gathered for an export: the lists of shapes add-ons draw for the player too, and which
//! films the user laid there, written to a file the worker works from without the add-ons (`bsp_draw::reel`).
//!
//! - **Who asks.** An export's thread asks when its turn has come ([`Layers::gather`]) and waits
//!   for the file, so a queue of exports holds no drawings while it waits.
//! - **Who answers.** The add-ons speak with the window's thread, which asks them stretch by
//!   stretch in every pass, also minimized ([`follow`]), and hands each on. An export
//!   takes the layers as they stand when it starts.
//! - **The overlay** whose layers are burnt in is the one the export was asked for with, as the clip
//!   showed it then. Each layer is drawn for the clip's own pixels at the times of its own frames
//!   (`ui_overlay::drawn::on_frames`): a smaller video is made from the finished picture.
//! - **The films** ([`bsp_model::clip::Films`]) are the user's own, so they are there also with the overlay off or
//!   without a track. They stand in the file's head, as the clip had them when the export was asked for,
//!   between the drawn layers in the user's order. Their files are the clip's as it is called now. One that is
//!   gone is the worker's to say.
//! - **What the clip's track holds** is read on the thread that asks: it reads the whole file.
//! - **The next stretches** ([`AHEAD`]) are asked for while one is painted. What is held at once is
//!   those and what the places keep of the last ones.
//! - **An add-on that is switched off, or stopped too often,** leaves its layer out from there on:
//!   an export never waits for one that says nothing any more.
//! - **No file** comes of a clip nothing lies over.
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
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use backspin_contract::clip::ClipId;
use backspin_contract::input::About as Input;
use backspin_contract::link::{About, Condition};
use backspin_contract::op::{Fault, FaultKind};
use backspin_contract::place::Content;
use backspin_contract::{Blob, encode};
use bsp_draw::reel::{self, Reel, Stands, Stretch, Writer};
use bsp_i18n::t;
use bsp_input::shared::Recorded;
use bsp_model::clip::Trim;
use bsp_model::clip::overlay::InputOverlay;
use bsp_model::clip::overlay::films::{Film, FilmId, Over, Source};
use bsp_model::ids::ClipId as StoredId;
use bsp_model::settings::OverlaySettings;
use bsp_model::time::TimeSpan;
use bsp_store::library::ClipEntry;
use bsp_store::library::films::shelf::Shelf;
use bsp_store::library::input::input_path;
use egui::{Context, Pos2, Rect, Vec2, vec2};
use ui_overlay::drawn::{OnFrames, on_frames};
use ui_overlay::frames::Steps;
use ui_overlay::layers::{LayerOf, Layers as Shown};
use ui_overlay::rules;
use ui_theme::theme::{self, Palette};
use ui_view::{Added, Places, drawing};

use crate::app::App;
use crate::app::host::{self, line::State};

/// The stretches asked for beyond the one that is waited for.
const AHEAD: u64 = 2;
/// The most stretches handed on in one pass: a long clip whose drawings are all there already
/// must not hold the window's frame.
const A_PASS: usize = 4;

/// The file of the layers of one export, removed when the export has ended.
pub struct LayerFile(PathBuf);

impl LayerFile {
    /// A name in `dir` no other export has, also none of a second app (a shot start).
    fn new(dir: &Path) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::fs::create_dir_all(dir)?;
        let count = NEXT.fetch_add(1, Ordering::Relaxed);
        Ok(Self(dir.join(format!("export-layers-{}-{count}.bin", std::process::id()))))
    }

    /// The file at `path`, which somebody else named.
    const fn at(path: PathBuf) -> Self {
        Self(path)
    }

    /// It is somebody else's from here on.
    fn keep(mut self) {
        self.0 = PathBuf::new();
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for LayerFile {
    fn drop(&mut self) {
        if self.0.as_os_str().is_empty() {
            return;
        }
        if let Err(error) = std::fs::remove_file(&self.0)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(%error, "export: a file of it stays in the data folder");
        }
    }
}

/// What an export's thread hears.
enum Fed {
    Reel(Reel),
    Stretch(Stretch),
    End,
    /// The layers draw from the clip's track, which does not read.
    NoInput,
    Stop,
}

/// An export's thread that waits for the layers of a clip.
struct Wanted {
    clip: ForClip,
    /// What the clip's track holds, where it has one that reads.
    input: Option<Input>,
    to: Sender<Fed>,
}

/// The clip whose layers an export takes: its video, the part of it and what it shows over it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForClip {
    /// It may be called something else by the time the export starts.
    pub clip: StoredId,
    pub source: PathBuf,
    pub range: Option<Trim>,
    pub overlay: InputOverlay,
}

impl ForClip {
    /// The one of `entry` as it is now, where `looks` are the overlays of the settings.
    pub fn of(entry: &ClipEntry, range: Option<Trim>, looks: &OverlaySettings) -> Self {
        let sidecar = &entry.sidecar;
        let overlay = looks.of_clip(sidecar).clone();
        Self { clip: entry.id, source: entry.video_path.clone(), range, overlay }
    }

    /// Whether anything may lie over it.
    pub fn has_any(&self) -> bool {
        self.overlay.on || self.overlay.films.iter().any(|film| film.on)
    }
}

/// Why there is no file of layers and no export either.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoLayers {
    Cancelled,
    /// The clip's track is gone or does not read, and every layer draws from it.
    NoInput,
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

    /// The layers over `clip` as a file in `dir`, or none when nothing is drawn over it. It waits for
    /// the add-ons, so it is for an export's own thread; `stops` gets what ends the wait.
    pub(super) fn gather(
        &self,
        clip: ForClip,
        dir: &Path,
        stops: impl FnOnce(Stop),
    ) -> Result<Option<LayerFile>, NoLayers> {
        let (stop, asked) = self.ask(clip);
        stops(stop);
        asked.write(dir)
    }

    /// The layers over `clip`, to be waited for on another thread ([`AskedFor::write`]).
    pub(in crate::app) fn ask(&self, clip: ForClip) -> (Stop, AskedFor) {
        let (to, from) = mpsc::channel();
        (Stop(to.clone()), AskedFor { layers: self.clone(), clip, to, from })
    }
}

/// Layers an export's thread is about to wait for.
pub(in crate::app) struct AskedFor {
    layers: Layers,
    clip: ForClip,
    to: Sender<Fed>,
    from: Receiver<Fed>,
}

impl AskedFor {
    /// Waits for them and writes them into a file in `dir`; none without a window.
    pub fn write(self, dir: &Path) -> Result<Option<LayerFile>, NoLayers> {
        self.write_into(|| LayerFile::new(dir))
    }

    /// Waits for them and writes them into the file `named` gives.
    fn write_into(
        self,
        named: impl Fn() -> io::Result<LayerFile>,
    ) -> Result<Option<LayerFile>, NoLayers> {
        let Self { layers, clip, to, from } = self;
        let Some(ctx) = layers.0.ctx.get().filter(|_| clip.has_any()) else { return Ok(None) };
        let reads = || Recorded::open(&input_path(&clip.source)).ok();
        let input = clip.overlay.on.then(reads).flatten();
        let wanted = Wanted { clip, input: input.map(|own| own.about().clone()), to };
        layers.0.wanted.lock().unwrap_or_else(PoisonError::into_inner).push(wanted);
        ctx.request_repaint();
        write(&from, named).unwrap_or_else(|error| {
            tracing::warn!(%error, "export: the layers of the add-ons were not written");
            Err(NoLayers::NoFile)
        })
    }
}

/// Writes what comes to its end; the file is made with the first stretch, or for the films in its head.
fn write(
    from: &Receiver<Fed>,
    named: impl Fn() -> io::Result<LayerFile>,
) -> io::Result<Result<Option<LayerFile>, NoLayers>> {
    let mut reel = Reel::default();
    let mut made = None;
    loop {
        match from.recv() {
            Ok(Fed::Reel(own)) => {
                reel = own;
                if !reel.films.is_empty() {
                    made = Some(begun(named()?, &reel)?);
                }
            }
            Ok(Fed::Stretch(stretch)) => {
                if made.is_none() {
                    made = Some(begun(named()?, &reel)?);
                }
                if let Some((_, writer)) = &mut made {
                    writer.add(&stretch)?;
                }
            }
            Ok(Fed::End) => {
                let Some((file, writer)) = made else { return Ok(Ok(None)) };
                writer.finish()?;
                return Ok(Ok(Some(file)));
            }
            Ok(Fed::NoInput) => return Ok(Err(NoLayers::NoInput)),
            Ok(Fed::Stop) | Err(_) => return Ok(Err(NoLayers::Cancelled)),
        }
    }
}

/// `file` with its head.
fn begun(file: LayerFile, reel: &Reel) -> io::Result<(LayerFile, Writer<BufWriter<File>>)> {
    let out = BufWriter::new(File::create(file.path())?);
    Ok((file, Writer::new(out, reel)?))
}

/// The window's side: what is being gathered.
pub(super) struct Gatherer {
    pub layers: Layers,
    runs: Vec<Run>,
    for_host: Vec<ForHost>,
    /// The clips taken from the exports' threads so far.
    #[cfg(test)]
    pub taken: usize,
}

/// A file the host there is asked for (module doc). Dropped, it is cancelled, and what its thread
/// still brings goes nowhere, its file with it.
struct ForHost {
    ask: u64,
    stop: Stop,
    made: Receiver<Made>,
}

type Made = Result<Option<LayerFile>, NoLayers>;

impl Drop for ForHost {
    fn drop(&mut self) {
        self.stop.now();
    }
}

impl Gatherer {
    pub fn new(layers: Layers) -> Self {
        Self {
            layers,
            runs: Vec::new(),
            for_host: Vec::new(),
            #[cfg(test)]
            taken: 0,
        }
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
    steps: Steps,
    /// The stretch to hand on next, and the last one.
    next: u64,
    last: u64,
    /// The lowest first; none over a clip that has films alone.
    layers: Vec<Own>,
}

/// One layer of it.
struct Own {
    added: Rc<Added>,
    drawn: Blob,
    stands: Stands,
}

/// Takes the clips the host wants the layers of, and tells it of those that are done (module doc).
fn serve_host(app: &mut App, ctx: &Context) {
    for (ask, clip, file) in app.host.places.take_to_draw() {
        let gatherer = &mut app.exports.gatherer;
        let entry = host::library_id(clip).and_then(|clip| app.library.entry(clip));
        let Some(entry) = entry else {
            app.host.places.answer(ask, Ok(encode(&false)));
            continue;
        };
        let clip = ForClip::of(entry, None, &app.settings.settings().overlay);
        let (stop, asked) = gatherer.layers.ask(clip);
        let ((tell, made), ctx) = (mpsc::channel(), ctx.clone());
        let work = move || {
            // The file goes when nobody waits for it any more.
            let _unwanted = tell.send(asked.write_into(|| Ok(LayerFile::at(file.clone()))));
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
            // Nothing to draw from is nothing drawn, as in the player.
            Ok(Err(NoLayers::NoInput)) => Ok(None),
            Ok(made) => made,
        };
        let result = made.map(|made| encode(&made.map(LayerFile::keep).is_some()));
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
        #[cfg(test)]
        {
            app.exports.gatherer.taken += wanted.len();
        }
        for wanted in wanted {
            let to = wanted.to.clone();
            match begin(app, wanted) {
                Ok(run) => app.exports.gatherer.runs.push(run),
                // A thread that waits no more was cancelled.
                Err(end) => drop(to.send(end)),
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

/// The run for `wanted`, or what its thread hears when nothing lies over its clip.
fn begin(app: &App, wanted: Wanted) -> Result<Run, Fed> {
    let Wanted { clip: ForClip { clip, range, overlay, .. }, input, to } = wanted;
    let entry = app.library.entry(clip).ok_or(Fed::End)?;
    let sidecar = &entry.sidecar;
    let clip = host::contract_id(entry.id);
    let video = &sidecar.video;
    #[expect(clippy::cast_precision_loss, reason = "a video's sides, a few thousand")]
    let size = vec2(video.width as f32, video.height as f32);
    let part = range.map_or([TimeSpan::ZERO, sidecar.duration], |range| [range.start, range.end]);
    let shown = Shown::of(&app.host.places, Some(sidecar.game.as_str()));
    let films = &overlay.films;
    let laid = films.shown(part, |addon| shown.hides(addon)).map(|film| film.id);
    let laid: Vec<FilmId> = laid.collect();
    let is_on = |layer: &&LayerOf| overlay.on && layer.look(&overlay).on;
    let mut on: Vec<_> = shown.iter().filter(is_on).collect();
    let input = input.as_ref().filter(|_| !sidecar.input_removed);
    let can_draw = |added: &Added| input.is_some() || !added.contribution.needs_input;
    if laid.is_empty() && !on.is_empty() && !on.iter().any(|layer| can_draw(&layer.added)) {
        return Err(Fed::NoInput);
    }
    on.retain(|layer| can_draw(&layer.added));
    let nothing = Input::default();
    let about = input.unwrap_or(&nothing);
    let names: Vec<&str> = on.iter().map(|layer| layer.name.as_str()).collect();
    let (mut layers, mut under) = (Vec::new(), Vec::new());
    let shelf = Shelf::of(&app.paths);
    for over in films.stack(&names) {
        match over {
            Over::Drawn(at) => {
                let Some(layer) = on.get(at) else { continue };
                let OnFrames { drawn, rect } =
                    on_frames(layer, layer.look(&overlay), (clip, about), size);
                let stands = stands(rect, size);
                layers.push(Own { added: Rc::clone(&layer.added), drawn, stands });
            }
            Over::Film(film) if laid.contains(&film.id) => {
                let over = u32::try_from(layers.len()).unwrap_or(u32::MAX);
                let path = shelf.film(&entry.video_path, film.id);
                under.push(in_reel(film, over, path, size));
            }
            Over::Film(_) => {}
        }
    }
    if layers.is_empty() && under.is_empty() {
        return Err(Fed::End);
    }
    let steps = Steps::every(video.frame_rate);
    let count = u32::try_from(layers.len()).unwrap_or(u32::MAX);
    let reel = Reel { size: size.into(), rate: steps.rate(), layers: count, films: under };
    to.send(Fed::Reel(reel)).map_err(|_| Fed::Stop)?;
    if layers.is_empty() {
        return Err(Fed::End);
    }
    let stretch = |at| steps.at(at) / u64::from(steps.stretch());
    let [next, last] = part.map(stretch);
    Ok(Run { to, clip, steps, next, last, layers })
}

fn stands(rect: Rect, size: Vec2) -> Stands {
    let middle = [rect.center().x / size.x, rect.center().y / size.y];
    Stands { middle, size: rect.size().into() }
}

/// `film` out of the file at `path` over a picture of this `size`, with `over` drawn layers under it.
fn in_reel(film: &Film, over: u32, path: PathBuf, size: Vec2) -> reel::Film {
    let rect = rules::film_rect(film, Rect::from_min_size(Pos2::ZERO, size));
    reel::Film {
        over,
        id: film.id.as_u32(),
        file: path,
        source: match film.source {
            Source::Picture {} => reel::Source::Picture,
            Source::Video { start, .. } => reel::Source::Video { start: start.as_hns() },
        },
        shown: film.shown.map(|shown| shown.map(TimeSpan::as_hns)),
        stands: stands(rect, size),
        round: rules::film_radius(film, rect),
    }
}

impl Run {
    /// Hands the next stretch on when every layer's is there, and asks for the ones after it;
    /// whether it did.
    fn step(&mut self, places: &Places, palette: &Palette) -> bool {
        let mut made = Vec::new();
        let mut is_whole = true;
        for (at, own) in (0..).zip(&self.layers) {
            if !is_there(places, &own.added) {
                continue;
            }
            for ahead in (self.next + 1..=self.next + AHEAD).filter(|own| *own <= self.last) {
                places.show(&own.added, self.about(own, ahead));
            }
            let Some(content) = places.show(&own.added, self.about(own, self.next)) else {
                is_whole = false;
                continue;
            };
            if let Content::Frames(frames) = &*content {
                // Nothing is drawn on them: the file leaves them out.
                if frames.iter().any(|drawing| !drawing.shapes.is_empty()) {
                    let settled = frames.iter().map(|drawing| drawing::settled(drawing, palette));
                    let first = self.next * u64::from(self.steps.stretch());
                    let (stands, frames) = (own.stands, settled.collect());
                    made.push(Stretch { layer: at, stands, first, frames });
                }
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

    fn about(&self, own: &Own, stretch: u64) -> About {
        let count = self.steps.stretch();
        About::Frames {
            clip: self.clip,
            from: self.steps.from(stretch * u64::from(count)),
            step_us: self.steps.us(),
            count,
            surface: 0,
            drawn: own.drawn.clone(),
        }
    }
}

/// Whether the layer's add-on is on and has not stopped too often.
fn is_there(places: &Places, added: &Added) -> bool {
    let addons = places.addons();
    let own = addons.iter().find(|own| own.package.id == added.addon && own.is_on);
    own.is_some_and(|own| !matches!(own.condition, Condition::Paused(_) | Condition::Cannot(_)))
}
