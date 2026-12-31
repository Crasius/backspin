//! `backspin`: the tool in an add-on author's hand.
//!
//! ```text
//! backspin new my-addon        a new add-on; asks what it is for
//! backspin dev                 builds on every save and gives it to the running Backspin
//! backspin test                its tests
//! backspin preview             the views its tests look at, in a window, new on every save
//! backspin shot                pictures of them
//! backspin check               what is wrong with it, and what it adds
//! backspin pack                the file others can install
//! ```
//!
//! Every command works on the add-on whose folder it is started in, or on the ones named behind
//! it. What goes wrong is one sentence with the place; the compiler's own words are passed on as
//! they are, because they are good.
//!
//! The release is packed on Linux, so [`pack`] builds there too; [`dev`], [`preview`] and [`shot`] need
//! Windows.
//!
//! The parts: [`project`] finds the add-ons, [`build`] has cargo build them, [`pack`] asks a
//! module what it adds and writes the package, [`others`] knows the add-ons it names, [`locales`]
//! reads its languages, [`saves`] tells of every save, [`dev`] is the loop with the running Backspin, [`preview`] the window, [`shot`] draws
//! into files, both on a [`stand`], and [`create`] makes a new add-on.

#![cfg_attr(not(windows), expect(dead_code, reason = "what `dev`, `preview` and `shot` alone use"))]

mod build;
mod create;
#[cfg(windows)]
mod dev;
mod locales;
mod others;
mod pack;
#[cfg(windows)]
mod preview;
mod project;
#[cfg(windows)]
mod saves;
#[cfg(windows)]
mod shot;
#[cfg(windows)]
mod stand;

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

/// What went wrong, as the author reads it.
pub(crate) type Result<T = ()> = std::result::Result<T, String>;

const HELP: &str = "\
backspin: make add-ons for Backspin

  backspin new <name> [page|wall|clip|command|theme] [--title \"My title\"]
                                                  a new add-on in a folder of its name; the title is
                                                  what the user reads
  backspin dev [name]                             build on every save, in the running Backspin at once
  backspin test [name..]                          run its tests, without Backspin
  backspin preview [name..] [--light]             a window with the views its tests show and the kit's
                                                  components, new on every save
  backspin shot [name..] [--light] [--states hover,focus] [--widths 380,1100]
                                                  pictures of the views its tests show; `--states all`
                                                  for every state that changes one
  backspin check [name..] [--all]                 say what is wrong and what it adds, make nothing
  backspin pack [name..] [--all] [--to <folder>]  make the file others install; `--folders` makes
                                                  folders, as they lie beside Backspin's programs

Without a name it is the add-on whose folder you are in.
";

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // `cargo backspin new` hands on its own name first.
    if args.first().is_some_and(|first| first == "backspin") {
        args.remove(0);
    }
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            complain(&error);
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result {
    let (command, rest) = args.split_first().map_or(("help", args), |(own, rest)| (own, rest));
    if rest.iter().any(|own| own == "--help" || own == "-h") {
        say(HELP);
        return Ok(());
    }
    if command == "new" {
        return create::create(rest);
    }
    let asked = Asked::read(rest)?;
    match command {
        #[cfg(windows)]
        "dev" => dev::dev(&asked.names),
        "test" => {
            let projects = project::find(&asked.names, asked.all)?;
            // Both are told, so nobody mends the one to hear of the other; what is wrong with the
            // words last, where it is not lost above what cargo says. Code that does not compile says
            // half of its words, and what the compiler says of it stands last then.
            let tests = build::test(&projects);
            if tests.as_ref().is_err_and(|error| error == build::NO_BUILD) {
                return tests;
            }
            let languages = locales::test(&projects);
            tests.and(languages)
        }
        #[cfg(windows)]
        "preview" => preview::preview(&asked.names, asked.pictures.is_light),
        #[cfg(windows)]
        "shot" => shot::shot(&project::find(&asked.names, asked.all)?, &asked.pictures),
        "check" => pack::check(&project::find(&asked.names, asked.all)?),
        "pack" => {
            let how = if asked.is_folders { pack::As::Folder } else { pack::As::File };
            pack::pack(&project::find(&asked.names, asked.all)?, asked.to.as_deref(), how)
        }
        "help" | "--help" | "-h" => {
            say(HELP);
            Ok(())
        }
        other => Err(format!("there is no command `{other}`\n\n{HELP}")),
    }
}

/// What stands behind the command.
#[derive(Default)]
struct Asked {
    names: Vec<String>,
    all: bool,
    to: Option<PathBuf>,
    is_folders: bool,
    #[cfg(windows)]
    pictures: shot::Wanted,
}

impl Asked {
    fn read(args: &[String]) -> Result<Self> {
        let mut asked = Self::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--all" => asked.all = true,
                "--folders" => asked.is_folders = true,
                #[cfg(windows)]
                "--light" => asked.pictures.is_light = true,
                #[cfg(windows)]
                "--states" => {
                    let states =
                        args.next().ok_or("`--states` needs states behind it: `hover,focus`")?;
                    asked.pictures.states = shot::read_states(states)?;
                }
                #[cfg(windows)]
                "--widths" => {
                    let widths =
                        args.next().ok_or("`--widths` needs widths behind it: `380,1100`")?;
                    asked.pictures.widths = shot::read_widths(widths)?;
                }
                "--to" => {
                    let folder = args.next().ok_or("`--to` needs a folder behind it")?;
                    asked.to = Some(folder.into());
                }
                option if option.starts_with('-') => {
                    return Err(format!("there is no option `{option}`\n\n{HELP}"));
                }
                name => asked.names.push(name.to_owned()),
            }
        }
        Ok(asked)
    }
}

/// A line for the author. Nobody is left to tell when the terminal is gone.
pub(crate) fn say(line: impl std::fmt::Display) {
    let _gone = writeln!(std::io::stdout(), "{line}");
}

pub(crate) fn complain(line: impl std::fmt::Display) {
    let _gone = writeln!(std::io::stderr(), "error: {line}");
}
