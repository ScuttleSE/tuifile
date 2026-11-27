//! Shared code for tuifile and tuifile-view.
//!
//! This crate has the entry type, the location type, the sort code and
//! the VFS trait with its local implementation, the themes and the config.

pub mod archive;
pub mod clipfiles;
pub mod columns;
pub mod compare;
pub mod config;
pub mod dir_size;
pub mod display;
pub mod entry;
pub mod filegroup;
pub mod find;
pub mod git;
pub mod icon;
pub mod icon_lsd;
pub mod instance;
pub mod ipc;
pub mod location;
pub mod ops;
pub mod owner;
pub mod remote;
pub mod rename;
pub mod safe_fs;
pub mod size;
pub mod sort;
pub mod sync;
pub mod theme;
pub mod vfs;

pub use archive::ArchiveVfs;
pub use entry::{Entry, EntryKind};
pub use location::Location;
pub use sort::{SortCache, SortKey, SortOrder, natural_cmp, sort_indices};
pub use vfs::{
    DEFAULT_BATCH, LocalVfs, SearchState, SearchVfs, Vfs, VfsError, VfsResult, VfsWriter,
};
