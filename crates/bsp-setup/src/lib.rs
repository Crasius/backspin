//! `Backspin Setup.exe`: one program that installs Backspin for the current user,
//! with the add-ons the user picks, and, run again, changes the add-ons, updates the base or
//! uninstalls.
//!
//! # How it is built
//!
//! - **The payload** ([`payload`], [`payload::tar`]): the base and every add-on, laid out as `dist\`,
//!   appended to the setup's own file by the CI after the builds (`ci/pack-setup.sh`).
//! - **The engine**, plain functions without a window: [`plan`] (what a run changes),
//!   [`install`] and [`uninstall`] (the operations), [`swap`] (the folder changes whole or not at
//!   all), [`programs`] (the running programs stop first, the recorder starts again), [`registry`]
//!   (the Apps & Features entry). Everything outside the folder goes through [`host::Host`],
//!   whose real form is `platform::System`.
//! - **The window** ([`ui`]): the first-run page, the maintenance page, progress, done; the
//!   app's theme and widgets. It asks before it takes out a storage with clips that are nowhere else
//!   ([`ui::only_there`]). [`session`] reads the payload and the existing install and runs the
//!   headless mode ([`cli`]) the buttons also end in; a start of the copy in the install folder
//!   hands over to a copy in the temp folder first ([`handover`]).
//!
//! # Its language
//!
//! The window speaks the user's language ([`language`]), decided once before it opens: it has no
//! switch, so what is read for it (the add-ons' names, a failure) may be kept as finished words.
//! The headless mode speaks English, for the scripts that read it.
//!
//! # Where it installs
//!
//! Per user, without elevation: `%LOCALAPPDATA%\Programs\Backspin` by default, the Uninstall
//! entry and the Start menu shortcut under the user's own keys and folders ([`layout`]). The
//! user's settings, library data and clips are never touched.

bsp_i18n::catalog!("en", "de", "es");

pub mod cli;
pub mod handover;
pub mod host;
pub mod install;
pub mod language;
pub mod layout;
pub mod payload;
pub mod plan;
pub mod platform;
pub mod programs;
pub mod registry;
pub mod session;
pub mod swap;
pub mod ui;
pub mod uninstall;

#[cfg(test)]
mod test_dir;
