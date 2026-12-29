//! The Add-ons page: [`list`] has every add-on and `details` what it shows of the one the user
//! opened, with its `rules`; [`uninstall`] is its question and what a yes does. [`values`] draws
//! the settings of an add-on that brings no page of its own.

mod details;
pub mod list;
mod rules;
pub mod uninstall;
pub mod values;
