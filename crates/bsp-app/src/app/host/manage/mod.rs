//! The Add-ons page: [`list`] has every add-on and `details` what it shows of the one the user
//! opened, with its `rules`; [`uninstall`] is its question and what a yes does. [`others`] is what
//! add-ons have to do with each other, and [`updates`] their newer versions. [`values`] draws the
//! settings of an add-on that brings no page of its own.

mod details;
pub mod list;
pub mod others;
mod rules;
pub mod uninstall;
pub mod updates;
pub mod values;
