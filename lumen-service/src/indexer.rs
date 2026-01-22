use anyhow::Result;
use log::{debug, info};
use lumen_core::{Database, IndexedItem};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// File extensions to exclude from indexing
const EXCLUDED_EXTENSIONS: &[&str] = &[
    "dll", "sys", "ini", "log", "tmp", "bak", "cache", "dat", "db", "pdb", "lib", "obj", "o",
    "lock", "gitignore", "gitattributes", "DS_Store", "thumbs",
];

/// File extensions for applications
const APP_EXTENSIONS: &[&str] = &["exe", "lnk", "msc", "bat", "cmd", "ps1"];

/// Folders to skip during indexing
const EXCLUDED_FOLDERS: &[&str] = &[
    "node_modules", ".git", ".svn", "__pycache__", ".cache", "cache",
    "AppData", "Application Data", "$Recycle.Bin", "Windows",
    ".vscode", ".idea", "target", "build", "dist", "bin", "obj",
];

/// Run the indexer and return the number of items indexed
pub fn run_indexer(db: &Database) -> Result<usize> {
    let start_time = chrono::Utc::now().timestamp();
    let mut indexed_count = 0;

    // Index Start Menu shortcuts (apps)
    indexed_count += index_start_menu(db)?;

    // Index common app install locations
    indexed_count += index_installed_apps(db)?;

    // Index user directories (files)
    indexed_count += index_user_files(db)?;

    // Clean up stale items that weren't seen this run
    let stale_count = db.cleanup_stale_items(start_time)?;
    if stale_count > 0 {
        info!("Removed {} stale items", stale_count);
    }

    // Save the last indexed time
    let end_time = chrono::Utc::now().timestamp();
    let _ = db.set_last_indexed_time(end_time);

    Ok(indexed_count)
}

/// Index Start Menu shortcuts
fn index_start_menu(db: &Database) -> Result<usize> {
    let mut count = 0;
    let start_menu_paths = get_start_menu_paths();

    for start_menu in start_menu_paths {
        if !start_menu.exists() {
            continue;
        }
        debug!("Indexing Start Menu: {:?}", start_menu);

        for entry in WalkDir::new(&start_menu)
            .follow_links(true)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }

            if let Some(item) = process_start_menu_item(path) {
                if db.upsert_item(&item).is_ok() {
                    count += 1;
                }
            }
        }
    }

    info!("Indexed {} Start Menu items", count);
    Ok(count)
}

/// Get Start Menu paths
fn get_start_menu_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();

    // User Start Menu
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let user_start = PathBuf::from(appdata).join("Microsoft\\Windows\\Start Menu\\Programs");
        paths.push(user_start);
    }

    // System Start Menu
    if let Some(programdata) = std::env::var_os("PROGRAMDATA") {
        let system_start =
            PathBuf::from(programdata).join("Microsoft\\Windows\\Start Menu\\Programs");
        paths.push(system_start);
    }

    paths
}

/// Index installed applications in common locations
fn index_installed_apps(db: &Database) -> Result<usize> {
    let mut count = 0;

    // Common app install paths
    let app_paths: Vec<PathBuf> = vec![
        PathBuf::from("C:\\Program Files"),
        PathBuf::from("C:\\Program Files (x86)"),
    ];

    // Also check user's local app data
    if let Some(localappdata) = std::env::var_os("LOCALAPPDATA") {
        let local = PathBuf::from(&localappdata);

        // Common user-installed app locations
        let user_app_dirs = vec![
            local.join("Programs"),
            local.join("Discord"),
            local.join("Spotify"),
            local.join("slack"),
            local.join("Microsoft\\WindowsApps"),
        ];

        for dir in user_app_dirs {
            if dir.exists() {
                count += index_app_directory(db, &dir, 3)?;
            }
        }
    }

    // Scan Program Files (limited depth to find main executables)
    for app_path in app_paths {
        if app_path.exists() {
            count += index_app_directory(db, &app_path, 2)?;
        }
    }

    info!("Indexed {} installed apps", count);
    Ok(count)
}

/// Index executables in an app directory
fn index_app_directory(db: &Database, dir: &Path, max_depth: usize) -> Result<usize> {
    let mut count = 0;

    for entry in WalkDir::new(dir)
        .max_depth(max_depth)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            // Skip excluded folders
            if let Some(name) = e.file_name().to_str() {
                !EXCLUDED_FOLDERS.iter().any(|f| name.eq_ignore_ascii_case(f))
            } else {
                true
            }
        })
        .filter_map(|e| e.ok())
    {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }

        if let Some(ext) = path.extension() {
            let ext_str = ext.to_str().unwrap_or("").to_lowercase();
            if ext_str == "exe" {
                let name = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_string());

                if let Some(name) = name {
                    // Skip uninstallers and updaters
                    let name_lower = name.to_lowercase();
                    if name_lower.contains("uninstall")
                        || name_lower.contains("update")
                        || name_lower.contains("setup")
                        || name_lower.contains("installer")
                    {
                        continue;
                    }

                    let item = IndexedItem::new_app(name, path.to_string_lossy().to_string());
                    if db.upsert_item(&item).is_ok() {
                        count += 1;
                    }
                }
            }
        }
    }

    Ok(count)
}

/// Process a Start Menu item (shortcut)
fn process_start_menu_item(path: &Path) -> Option<IndexedItem> {
    let ext = path.extension()?.to_str()?.to_lowercase();

    if ext == "lnk" {
        // Parse .lnk shortcut
        if let Ok(lnk) = lnk::ShellLink::open(path) {
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.to_string())?;

            // Skip uninstallers
            if name.to_lowercase().contains("uninstall") {
                return None;
            }

            let target_path = lnk
                .link_info()
                .as_ref()
                .and_then(|info| info.local_base_path().as_ref())
                .map(|p| p.to_string())
                .unwrap_or_else(|| path.to_string_lossy().to_string());

            let mut item = IndexedItem::new_app(name, target_path);
            item.icon_path = Some(path.to_string_lossy().to_string());

            // Add keywords from path components
            if let Some(parent) = path.parent() {
                if let Some(folder_name) = parent.file_name() {
                    let folder = folder_name.to_string_lossy();
                    if folder != "Programs" && folder != "Start Menu" {
                        item.keywords = Some(folder.to_string());
                    }
                }
            }

            return Some(item);
        }
    } else if APP_EXTENSIONS.contains(&ext.as_str()) {
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string())?;

        // Skip uninstallers
        if name.to_lowercase().contains("uninstall") {
            return None;
        }

        let item = IndexedItem::new_app(name, path.to_string_lossy().to_string());
        return Some(item);
    }

    None
}

/// Index user files (Documents, Downloads, Desktop, and more)
fn index_user_files(db: &Database) -> Result<usize> {
    let mut count = 0;

    if let Some(userprofile) = std::env::var_os("USERPROFILE") {
        let userprofile = PathBuf::from(userprofile);

        // Desktop (excluding .lnk which are apps)
        count += index_directory(db, &userprofile.join("Desktop"), 2, &["lnk"])?;

        // Documents (deeper scan)
        count += index_directory(db, &userprofile.join("Documents"), 4, &[])?;

        // Downloads
        count += index_directory(db, &userprofile.join("Downloads"), 2, &[])?;

        // Pictures
        count += index_directory(db, &userprofile.join("Pictures"), 3, &[])?;

        // Videos
        count += index_directory(db, &userprofile.join("Videos"), 2, &[])?;

        // Music
        count += index_directory(db, &userprofile.join("Music"), 2, &[])?;

        // Common project directories
        for proj_dir in &["Projects", "Code", "Development", "dev", "repos", "src"] {
            let proj_path = userprofile.join(proj_dir);
            if proj_path.exists() {
                count += index_directory(db, &proj_path, 3, &[])?;
            }
        }
    }

    info!("Indexed {} user files", count);
    Ok(count)
}

/// Index a directory up to a certain depth
fn index_directory(
    db: &Database,
    dir: &Path,
    max_depth: usize,
    exclude_extensions: &[&str],
) -> Result<usize> {
    if !dir.exists() {
        return Ok(0);
    }

    let mut count = 0;
    let exclude_set: HashSet<&str> = exclude_extensions.iter().copied().collect();

    for entry in WalkDir::new(dir)
        .max_depth(max_depth)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            // Skip excluded folders
            if let Some(name) = e.file_name().to_str() {
                !EXCLUDED_FOLDERS.iter().any(|f| name.eq_ignore_ascii_case(f))
            } else {
                true
            }
        })
        .filter_map(|e| e.ok())
    {
        let path = entry.path();

        // Skip directories
        if !path.is_file() {
            continue;
        }

        // Skip hidden files
        if let Some(name) = path.file_name() {
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
        }

        // Check extension
        if let Some(ext) = path.extension() {
            let ext_str = ext.to_str().unwrap_or("").to_lowercase();

            // Skip excluded extensions
            if EXCLUDED_EXTENSIONS.contains(&ext_str.as_str()) {
                continue;
            }
            if exclude_set.contains(ext_str.as_str()) {
                continue;
            }
        }

        // Create file item
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string());

        if let Some(name) = name {
            let item = IndexedItem::new_file(name, path.to_string_lossy().to_string());
            if db.upsert_item(&item).is_ok() {
                count += 1;
            }
        }
    }

    Ok(count)
}
