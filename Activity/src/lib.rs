//! Local activity sampling and management. OS operations stay independent
//! of window rendering; snapshots are immutable once sent to a view.
pub mod types;
pub use types::*;
pub mod native;
pub mod window_list;

pub mod sample;

pub mod outline;

pub mod operate;

pub mod inspect;

pub mod locks;

pub mod connections;

pub mod services;

pub mod startup;

pub mod history;

pub mod hardware;

pub mod prefs;
pub mod worker;
