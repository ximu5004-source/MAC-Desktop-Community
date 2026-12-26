//! Common discovery path for the file browser and desktop search.
//! No shell hooks, network requests or background index on app startup.
mod catalog;
pub mod columns;
pub mod content;
pub mod item;
pub mod library;
pub mod preferences;
pub mod query;
pub mod scan;
pub use item::{Item, Kind};
pub use query::{Hit, Query};
pub use scan::{ScanControl, Scope, Search, Summary};

pub mod archives;
pub mod jobs;
pub mod names;
mod origin;
pub mod paste;
pub mod properties;

pub mod model;

pub mod listing;

pub mod menu_host;
pub mod native;

pub mod preview;

pub mod player;
pub mod remote;
