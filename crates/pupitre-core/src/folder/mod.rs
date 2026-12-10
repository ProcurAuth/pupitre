// SPDX-License-Identifier: MIT OR Apache-2.0
//! The folder model and its reader (2.1 to 2.7, 2.30). The module is pure: it reads
//! no file. The store gives it the bytes.
//!
//! | File | Content |
//! | --- | --- |
//! | `model.rs` | The names, the classes, the file map and the model (frozen) |
//! | `classify.rs` | The class of a file (2.3) and the shape of an inventory path (2.2) |
//! | `read.rs` | `folder::read`: the files to the model, the refused files and the limits (2.7, 2.30) |
//! | `ini.rs`, `yaml_inventory.rs`, `builder.rs` | The two formats of a hosts file and the merge of their parts |
//! | `vars.rs` | The files of `group_vars` and `host_vars` |
//! | `cfg.rs` | The rows of `ansible.cfg` |
//! | `refuse.rs` | The problems of a refused file and the text check of 2.4 |

mod builder;
pub(crate) mod cfg;
pub(crate) mod classify;
mod ini;
pub mod model;
mod read;
mod refuse;
pub(crate) mod vars;
mod yaml_inventory;

pub use model::{FileClass, FileEntry, FileMap, FolderError, FolderLimits, FolderModel, Layout, RelPath};

/// Give a file its class from its path and its bytes (2.3). The first row of the table of 2.3
/// that matches gives the class.
pub fn classify(path: &RelPath, bytes: &[u8], layout: &Layout) -> FileClass {
    classify::classify(path, bytes, layout)
}

/// Read the files of a volume into the model of the folder (2.2 to 2.7, 2.30). A file that breaks
/// a rule of 2.7 is in `FolderModel::refused` with its problems. A count above a limit of 2.30
/// gives `FolderError`, and the caller keeps its last good model.
///
/// The function gives the class of each file again with [`classify`]: it does not trust
/// `FileEntry::class`. It never reads a file in a folder of `Layout::excluded_dirs`. The refused
/// files that this function finds are the files of the rules `F3`, `F4` and `F5` of 9.3, and the
/// hosts files of an inventory that has more than one. The caller adds the rules of part 9. The
/// caller also sets `RefusedFile::stale`, because the function has no earlier model.
pub fn read(files: &FileMap, limits: &FolderLimits) -> Result<FolderModel, FolderError> {
    read::read(files, limits)
}
