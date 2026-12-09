//! Hefest workspace services: the gitignore-aware file index, the debounced file watcher,
//! and parallel project search. All of these run off the UI thread.

pub mod index;
pub mod search;
pub mod watcher;

pub use index::{IgnoreFilter, scan, scan_dir};
pub use watcher::{FsBatch, FsChange, Watcher};
