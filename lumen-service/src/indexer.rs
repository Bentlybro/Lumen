use anyhow::Result;
use log::{debug, info, warn};
use lumen_core::{Database, IndexedItem};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use walkdir::WalkDir;

/// File extensions to exclude from indexing
const EXCLUDED_EXTENSIONS: &[&str] = &[
    "dll", "sys", "ini", "log", "tmp", "bak", "cache", "dat", "db", "pdb", "lib", "obj", "o",
    "lock", "gitignore", "gitattributes", "DS_Store", "thumbs", "etl", "evtx", "mui",
    "nls", "mof", "cat", "mum", "manifest", "wim", "efi", "msi", "cab", "msp",
];

/// File extensions for applications
const APP_EXTENSIONS: &[&str] = &["exe", "lnk", "msc", "bat", "cmd", "ps1"];

/// Folders to skip during indexing
const EXCLUDED_FOLDERS: &[&str] = &[
    // Dev folders
    "node_modules", ".git", ".svn", "__pycache__", ".cache", "cache",
    ".vscode", ".idea", "target", "build", "dist", "bin", "obj", ".npm", ".cargo",
    ".rustup", ".nuget", "packages", "vendor", ".gradle", ".m2",
    // Windows system folders
    "Windows", "$Recycle.Bin", "System Volume Information", "Recovery",
    "PerfLogs", "MSOCache", "$WinREAgent", "ProgramData", "Config.Msi",
    // App data (too much junk)
    "AppData", "Application Data", "Local Settings",
    // Other
    "All Users", "Default", "Default User", "Public",
];

/// Root folders to skip on drives (these are usually system folders)
const EXCLUDED_ROOT_FOLDERS: &[&str] = &[
    "Windows", "$Recycle.Bin", "System Volume Information", "Recovery",
    "PerfLogs", "MSOCache", "$WinREAgent", "ProgramData", "Config.Msi",
    "Program Files", "Program Files (x86)", "Users",
];

/// Run the indexer with optional live progress counter (incremental/smart mode)
pub fn run_indexer_with_progress(db: &Database, progress: Option<Arc<AtomicUsize>>) -> Result<usize> {
    let start_time = chrono::Utc::now().timestamp();

    // Start with existing count (don't reset to 0)
    let existing_count = db.count_items().unwrap_or(0);
    let counter = progress.unwrap_or_else(|| Arc::new(AtomicUsize::new(0)));
    counter.store(existing_count, Ordering::SeqCst);

    // Track stats
    let new_items = Arc::new(AtomicUsize::new(0));
    let updated_items = Arc::new(AtomicUsize::new(0));
    let skipped_items = Arc::new(AtomicUsize::new(0));

    // Index Start Menu shortcuts (apps)
    index_start_menu(db, &counter, &new_items, &updated_items, &skipped_items)?;

    // Index common app install locations
    index_installed_apps(db, &counter, &new_items, &updated_items, &skipped_items)?;

    // Index user directories (files)
    index_user_files(db, &counter, &new_items, &updated_items, &skipped_items)?;

    // Index all drives on the system
    index_all_drives(db, &counter, &new_items, &updated_items, &skipped_items)?;

    // Clean up stale items that weren't seen this run
    let stale_count = db.cleanup_stale_items(start_time)?;
    if stale_count > 0 {
        info!("Removed {} stale items", stale_count);
        // Update counter to reflect removals
        let current = counter.load(Ordering::SeqCst);
        counter.store(current.saturating_sub(stale_count), Ordering::SeqCst);
    }

    // Save the last indexed time
    let end_time = chrono::Utc::now().timestamp();
    let _ = db.set_last_indexed_time(end_time);

    let new = new_items.load(Ordering::Relaxed);
    let updated = updated_items.load(Ordering::Relaxed);
    let skipped = skipped_items.load(Ordering::Relaxed);

    info!(
        "Index complete: {} new, {} updated, {} skipped, {} removed",
        new, updated, skipped, stale_count
    );

    Ok(counter.load(Ordering::Relaxed))
}

/// Get file modification time as unix timestamp
fn get_file_mtime(path: &Path) -> Option<i64> {
    path.metadata()
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
}

/// Smart upsert - only update if file is new or modified
fn smart_upsert(
    db: &Database,
    item: &IndexedItem,
    counter: &Arc<AtomicUsize>,
    new_items: &Arc<AtomicUsize>,
    updated_items: &Arc<AtomicUsize>,
    skipped_items: &Arc<AtomicUsize>,
) -> bool {
    let path = Path::new(&item.path);
    let file_mtime = get_file_mtime(path).unwrap_or(0);

    match db.needs_reindex(&item.path, file_mtime) {
        Ok(true) => {
            // File is new or modified
            let is_new = db.get_item_indexed_time(&item.path).ok().flatten().is_none();
            if db.upsert_item(item).is_ok() {
                if is_new {
                    new_items.fetch_add(1, Ordering::Relaxed);
                    counter.fetch_add(1, Ordering::Relaxed);
                } else {
                    updated_items.fetch_add(1, Ordering::Relaxed);
                }
                return true;
            }
        }
        Ok(false) => {
            // File unchanged, but touch it so it doesn't get cleaned up
            skipped_items.fetch_add(1, Ordering::Relaxed);
            // Update last_indexed timestamp to prevent cleanup
            let mut updated_item = item.clone();
            updated_item.last_indexed = chrono::Utc::now().timestamp();
            let _ = db.upsert_item(&updated_item);
        }
        Err(_) => {}
    }
    false
}

/// Get all available drives on Windows
#[cfg(windows)]
fn get_all_drives() -> Vec<PathBuf> {
    let mut drives = Vec::new();

    // Check drives A-Z
    for letter in b'A'..=b'Z' {
        let drive_path = format!("{}:\\", letter as char);
        let path = PathBuf::from(&drive_path);

        // Check if drive exists and is accessible
        if path.exists() {
            drives.push(path);
        }
    }

    drives
}

#[cfg(not(windows))]
fn get_all_drives() -> Vec<PathBuf> {
    // On Unix, just return common mount points
    vec![
        PathBuf::from("/home"),
        PathBuf::from("/mnt"),
        PathBuf::from("/media"),
    ]
}

/// Index all drives on the system
fn index_all_drives(
    db: &Database,
    counter: &Arc<AtomicUsize>,
    new_items: &Arc<AtomicUsize>,
    updated_items: &Arc<AtomicUsize>,
    skipped_items: &Arc<AtomicUsize>,
) -> Result<()> {
    let drives = get_all_drives();

    info!("Found {} drives to index", drives.len());

    for drive in drives {
        debug!("Indexing drive: {:?}", drive);
        index_drive(db, &drive, counter, new_items, updated_items, skipped_items)?;
    }

    Ok(())
}

/// Index a single drive
fn index_drive(
    db: &Database,
    drive: &Path,
    counter: &Arc<AtomicUsize>,
    new_items: &Arc<AtomicUsize>,
    updated_items: &Arc<AtomicUsize>,
    skipped_items: &Arc<AtomicUsize>,
) -> Result<()> {
    // Get immediate subdirectories of the drive
    let entries = match std::fs::read_dir(drive) {
        Ok(entries) => entries,
        Err(e) => {
            warn!("Cannot read drive {:?}: {}", drive, e);
            return Ok(());
        }
    };

    for entry in entries.filter_map(|e| e.ok()) {
        let path = entry.path();

        // Skip if not a directory
        if !path.is_dir() {
            continue;
        }

        // Get folder name
        let folder_name = match path.file_name().and_then(|n| n.to_str()) {
            Some(name) => name,
            None => continue,
        };

        // Skip excluded root folders
        if EXCLUDED_ROOT_FOLDERS.iter().any(|f| folder_name.eq_ignore_ascii_case(f)) {
            continue;
        }

        // Skip hidden folders (starting with $)
        if folder_name.starts_with('$') || folder_name.starts_with('.') {
            continue;
        }

        // Index this directory with deep depth for thorough scanning
        index_directory(db, &path, 15, &[], counter, new_items, updated_items, skipped_items)?;
    }

    Ok(())
}

/// Index Start Menu shortcuts
fn index_start_menu(
    db: &Database,
    counter: &Arc<AtomicUsize>,
    new_items: &Arc<AtomicUsize>,
    updated_items: &Arc<AtomicUsize>,
    skipped_items: &Arc<AtomicUsize>,
) -> Result<()> {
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
                smart_upsert(db, &item, counter, new_items, updated_items, skipped_items);
            }
        }
    }

    info!("Indexed Start Menu items");
    Ok(())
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
fn index_installed_apps(
    db: &Database,
    counter: &Arc<AtomicUsize>,
    new_items: &Arc<AtomicUsize>,
    updated_items: &Arc<AtomicUsize>,
    skipped_items: &Arc<AtomicUsize>,
) -> Result<()> {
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
                index_app_directory(db, &dir, 3, counter, new_items, updated_items, skipped_items)?;
            }
        }
    }

    // Scan Program Files (limited depth to find main executables)
    for app_path in app_paths {
        if app_path.exists() {
            index_app_directory(db, &app_path, 2, counter, new_items, updated_items, skipped_items)?;
        }
    }

    info!("Indexed installed apps");
    Ok(())
}

/// Index executables in an app directory
fn index_app_directory(
    db: &Database,
    dir: &Path,
    max_depth: usize,
    counter: &Arc<AtomicUsize>,
    new_items: &Arc<AtomicUsize>,
    updated_items: &Arc<AtomicUsize>,
    skipped_items: &Arc<AtomicUsize>,
) -> Result<()> {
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
                    smart_upsert(db, &item, counter, new_items, updated_items, skipped_items);
                }
            }
        }
    }

    Ok(())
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
fn index_user_files(
    db: &Database,
    counter: &Arc<AtomicUsize>,
    new_items: &Arc<AtomicUsize>,
    updated_items: &Arc<AtomicUsize>,
    skipped_items: &Arc<AtomicUsize>,
) -> Result<()> {
    if let Some(userprofile) = std::env::var_os("USERPROFILE") {
        let userprofile = PathBuf::from(userprofile);

        // Desktop (excluding .lnk which are apps)
        index_directory(db, &userprofile.join("Desktop"), 10, &["lnk"], counter, new_items, updated_items, skipped_items)?;

        // Documents (deep scan)
        index_directory(db, &userprofile.join("Documents"), 10, &[], counter, new_items, updated_items, skipped_items)?;

        // Downloads
        index_directory(db, &userprofile.join("Downloads"), 5, &[], counter, new_items, updated_items, skipped_items)?;

        // Pictures
        index_directory(db, &userprofile.join("Pictures"), 8, &[], counter, new_items, updated_items, skipped_items)?;

        // Videos
        index_directory(db, &userprofile.join("Videos"), 5, &[], counter, new_items, updated_items, skipped_items)?;

        // Music
        index_directory(db, &userprofile.join("Music"), 5, &[], counter, new_items, updated_items, skipped_items)?;

        // Common project directories
        for proj_dir in &["Projects", "Code", "Development", "dev", "repos", "src"] {
            let proj_path = userprofile.join(proj_dir);
            if proj_path.exists() {
                index_directory(db, &proj_path, 10, &[], counter, new_items, updated_items, skipped_items)?;
            }
        }
    }

    info!("Indexed user files");
    Ok(())
}

/// Index a directory up to a certain depth
fn index_directory(
    db: &Database,
    dir: &Path,
    max_depth: usize,
    exclude_extensions: &[&str],
    counter: &Arc<AtomicUsize>,
    new_items: &Arc<AtomicUsize>,
    updated_items: &Arc<AtomicUsize>,
    skipped_items: &Arc<AtomicUsize>,
) -> Result<()> {
    if !dir.exists() {
        return Ok(());
    }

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
            smart_upsert(db, &item, counter, new_items, updated_items, skipped_items);
        }
    }

    Ok(())
}
