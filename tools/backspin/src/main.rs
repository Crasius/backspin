//! `backspin`: the tool in an add-on author's hand.
//!
//! ```text
//! backspin new my-addon        a new add-on; asks what it is for
//! backspin dev                 builds on every save and gives it to the running Backspin
//! backspin test                its tests
//! backspin shot                pictures of the views its tests look at
//! backspin pack                the package others can install
//! ```
//!
//! Every command works on the add-on whose folder it is started in, or on the ones named behind
//! it. What goes wrong is one sentence with the place; the compiler's own words are passed on as
//! they are, because they are good.
//!
//! The release is packed on Linux, so [`pack`] builds there too; [`dev`] and [`shot`] need Windows.
//!
//! The parts: [`project`] finds the add-ons, [`build`] has cargo build them, [`pack`] asks a
//! module what it adds and writes the package, [`locales`] reads its languages, [`dev`] is the loop,
//! [`shot`] draws views, [`create`] makes a new one.

#![cfg_attr(not(windows), expect(dead_code, reason = "what `dev` and `shot` alone use"))]

mod build;
mod create;
#[cfg(windows)]
mod dev;
mod locales;
mod pack;
mod project;
#[cfg(windows)]
mod shot;

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

/// What went wrong, as the author reads it.
pub(crate) type Result<T = ()> = std::result::Result<T, String>;

const HELP: &str = "\
backspin: make add-ons for Backspin

  backspin new <name> [page|wall|clip|command|theme]
                                                  a new add-on in a folder of its name
  backspin dev [name]                             build on every save, in the running Backspin at once
  backspin test [name..]                          run its tests, without Backspin
  backspin shot [name..] [--light]                pictures of the views its tests show
  backspin pack [name..] [--all] [--to <folder>]  make its package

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
            // words last, where it is not lost above what cargo says.
            let tests = build::test(&projects);
            let languages = locales::test(&projects);
            tests.and(languages)
        }
        #[cfg(windows)]
        "shot" => shot::shot(&project::find(&asked.names, asked.all)?, asked.is_light),
        "pack" => pack::pack(&project::find(&asked.names, asked.all)?, asked.to.as_deref()),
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
    is_light: bool,
    to: Option<PathBuf>,
}

impl Asked {
    fn read(args: &[String]) -> Result<Self> {
        let mut asked = Self::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--all" => asked.all = true,
                "--light" => asked.is_light = true,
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
