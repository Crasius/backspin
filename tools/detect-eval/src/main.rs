//! `detect-eval`: runs the `bsp-detect` code on recorded clips and measures it (rule `detect`,
//! DT-06), and maintains a profile's masks and manifest (DT-08). A development tool: it runs
//! under the resource guard, never inside the recorder (DT-11), and writes only into the dataset
//! folder and the profile folder it is given.
//!
//! ```text
//! detect-eval --profile <game[/language]|dir> --clips <dir> --labels <dir> --out <run dir>
//!             [--warm-up <s>] [--fps <n>] [--tolerance <s>] [--cache <dir>] [--sheets none]
//! detect-eval cut-mask --profile <dir> --word <WORD> --clip <file> --time <s> [--row <band top>]
//! detect-eval manifest --profile <dir> [--eval <run dir>]
//! detect-eval probe --profile <dir> --clip <file> --time <s>
//! ```
//!
//! `--profile` names a game's shipped HUD profile by its id (`the-finals`, its first HUD
//! language) or its id and a language (`the-finals/en`), or a profile folder (a development copy,
//! or the shipped one, `addons/the-finals/game/hud/en`); the maintenance commands need the
//! folder. Every clip of `--clips` with a label file is
//! evaluated over the label file's window. Defaults: a warm-up of 3 s, 10 frames per second (the
//! detector rate), a match within 1.5 s. `--sheets none` writes no contact sheets: a tuning run
//! from the mask cache then decodes nothing.

mod clip;
mod eval;
mod labels;
mod numbers;
mod platform;
mod profile_tools;
mod report;
mod sheets;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use bsp_detect::profile::{MANIFEST_FILE, Manifest, Profile};
use bsp_model::game::GameId;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match dispatch(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            say(&format!("detect-eval: {e}"));
            ExitCode::from(2)
        }
    }
}

/// The tool's progress and result lines, on stderr.
pub fn say(line: &str) {
    #[expect(clippy::print_stderr, reason = "the CLI's progress and result lines")]
    {
        eprintln!("{line}");
    }
}

/// `--name value` pairs after an optional command word.
struct Flags<'a>(&'a [String]);

impl Flags<'_> {
    fn get(&self, name: &str) -> Option<&str> {
        self.0.windows(2).find(|pair| pair[0] == name).map(|pair| pair[1].as_str())
    }

    fn require(&self, name: &str) -> Result<&str, String> {
        self.get(name).ok_or_else(|| format!("{name} is required"))
    }

    fn number(&self, name: &str, default: f64) -> Result<f64, String> {
        self.get(name).map_or(Ok(default), |v| v.parse().map_err(|e| format!("{name} {v}: {e}")))
    }
}

fn dispatch(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("cut-mask") => {
            let flags = Flags(&args[1..]);
            let dir = PathBuf::from(flags.require("--profile")?);
            let profile = load_dir(&dir)?;
            let time_s = flags.number("--time", f64::NAN)?;
            let clip = PathBuf::from(flags.require("--clip")?);
            let row = flags.get("--row").map(str::parse).transpose();
            let row = row.map_err(|e| format!("--row: {e}"))?;
            profile_tools::cut_mask(&dir, &profile, flags.require("--word")?, &clip, (time_s, row))
        }
        Some("probe") => {
            let flags = Flags(&args[1..]);
            let profile = load_dir(Path::new(flags.require("--profile")?))?;
            let time_s = flags.number("--time", f64::NAN)?;
            profile_tools::probe(&profile, Path::new(flags.require("--clip")?), time_s)
        }
        Some("manifest") => {
            let flags = Flags(&args[1..]);
            let dir = PathBuf::from(flags.require("--profile")?);
            profile_tools::rewrite_manifest(&dir, flags.get("--eval").map(Path::new))
        }
        _ => evaluate(&Flags(args)),
    }
}

fn evaluate(flags: &Flags<'_>) -> Result<(), String> {
    let source = flags.require("--profile")?;
    let profile =
        if Path::new(source).is_dir() { load_dir(Path::new(source))? } else { shipped(source)? };
    let fps = flags.number("--fps", 10.0)?;
    let run = eval::Run {
        profile,
        profile_source: source.to_owned(),
        clips: PathBuf::from(flags.require("--clips")?),
        labels: PathBuf::from(flags.require("--labels")?),
        out: PathBuf::from(flags.require("--out")?),
        warm_up_s: flags.number("--warm-up", 3.0)?,
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 1..=60"
        )]
        fps: fps.clamp(1.0, 60.0) as u32,
        tolerance_s: flags.number("--tolerance", 1.5)?,
        cache: flags.get("--cache").map(PathBuf::from),
        decoder: Mutex::default(),
        stop: AtomicBool::default(),
        kept: Mutex::default(),
        sheets: match flags.get("--sheets") {
            None => true,
            Some("none") => false,
            Some(other) => return Err(format!("--sheets {other}: the one value is `none`")),
        },
    };
    let report = eval::run(&run)?;
    for total in &report.totals {
        let percent =
            |v: Option<f64>| v.map_or_else(|| "-".to_owned(), |v| format!("{:.1} %", v * 100.0));
        let s = &total.score;
        say(&format!(
            "{}: labelled {}, detected {}, matched {}, precision {}, recall {}; {} timed by a \
             marker; {} of {} labelled kill times within {} s, worst {}",
            s.kind,
            s.labelled,
            s.detected,
            s.matched,
            percent(total.precision),
            percent(total.recall),
            total.marked,
            total.on_time,
            total.timed,
            report::ON_TIME_S,
            total.worst_s.map_or_else(|| "-".to_owned(), |worst| format!("{worst:.2} s")),
        ));
    }
    if let Some(numbers::Tally { right, wrong, unread, told_wrong }) = report.numbers {
        say(&format!(
            "numbers: {right} ticks right, {wrong} wrong, {unread} unread; {told_wrong} wrong \
             numbers told to the game's code"
        ));
    }
    say(&format!("{} frames; report in {}", report.frames, run.out.join("report.json").display()));
    Ok(())
}

/// A game's shipped HUD profile by `<game id>` or `<game id>/<language code>` (module doc).
fn shipped(source: &str) -> Result<Profile, String> {
    let (id, language) =
        source.split_once('/').map_or((source, None), |(id, code)| (id, Some(code)));
    let game =
        bsp_games::by_id(&GameId::new(id)).ok_or_else(|| format!("{id}: no game of that id"))?;
    Profile::for_game(game, language).map_err(|e| e.to_string())
}

/// A profile from a folder: every file in it, through the shipped loader's checks, its kinds
/// resolved against those of the game its manifest names.
fn load_dir(dir: &Path) -> Result<Profile, String> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_file() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned();
            files.push((
                name,
                std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?,
            ));
        }
    }
    let view: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    let manifest = view.iter().find(|(name, _)| *name == MANIFEST_FILE);
    let manifest = manifest.ok_or_else(|| format!("{}: no {MANIFEST_FILE}", dir.display()))?;
    let manifest: Manifest = serde_json::from_slice(manifest.1)
        .map_err(|e| format!("{}: {MANIFEST_FILE}: {e}", dir.display()))?;
    let game = bsp_games::by_id(&GameId::new(&manifest.game))
        .ok_or_else(|| format!("{}: no game of the id {}", dir.display(), manifest.game))?;
    Profile::from_files(&view, game.events).map_err(|e| format!("{}: {e}", dir.display()))
}
