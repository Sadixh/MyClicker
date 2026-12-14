//! MyClicker core: everything that does not touch the operating system.
//!
//! * [`units`]: exact decimal input and interval/duration units.
//! * [`model`]: click settings, validation and the engine plan.
//! * [`hotkey`]: shortcut parsing, display and safety rules.
//! * [`profiles`]: named profiles and their operations.
//! * [`store`]: the settings file, import and export.
//! * [`runner`]: the click scheduler, driven through a [`runner::Backend`].
//! * [`stats`]: timing statistics.
//! * [`logo`]: the vector logo shared by the app and the icon generator.
//!
//! This crate forbids `unsafe` code and builds on any platform, so its tests
//! run in CI on Linux as well as Windows.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod hotkey;
pub mod logo;
pub mod model;
pub mod profiles;
pub mod runner;
pub mod stats;
pub mod store;
pub mod units;
