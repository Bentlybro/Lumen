pub mod db;
pub mod search;
pub mod types;

pub use db::Database;
pub use search::SearchEngine;
pub use types::{IndexedItem, ItemType, SearchResult};

use std::path::PathBuf;

/// Get the path for the "show UI" signal file
pub fn get_show_signal_path() -> Option<PathBuf> {
    let dirs = directories::ProjectDirs::from("com", "lumen", "Lumen")?;
    let data_dir = dirs.data_dir();
    Some(data_dir.join("show_ui.signal"))
}

/// Signal the UI to show itself (called by service)
pub fn signal_show_ui() -> bool {
    if let Some(path) = get_show_signal_path() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&path, "show").is_ok()
    } else {
        false
    }
}

/// Check if there's a signal to show the UI (called by UI)
pub fn check_show_signal() -> bool {
    if let Some(path) = get_show_signal_path() {
        if path.exists() {
            let _ = std::fs::remove_file(&path);
            return true;
        }
    }
    false
}
