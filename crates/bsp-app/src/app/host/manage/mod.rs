//! The Add-ons page: [`list`] has every add-on and `details` what it shows of the one the user
//! opened, with its `rules`; [`uninstall`] is its question and what a yes does, and [`arrivals`]
//! installs one from a file. [`others`] is what add-ons have to do with each other. [`values`]
//! draws the settings of an add-on that brings no page of its own.

pub mod arrivals;
mod details;
pub mod list;
pub mod others;
mod rules;
pub mod uninstall;
pub mod values;
