use anyhow::Result;
use log::info;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::Arc;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIconBuilder, TrayIconEvent};

/// Shared status for the tray
pub struct TrayStatus {
    pub indexed_count: AtomicUsize,
    pub is_indexing: AtomicBool,
    pub last_indexed_time: AtomicI64,
}

impl TrayStatus {
    pub fn new() -> Self {
        Self {
            indexed_count: AtomicUsize::new(0),
            is_indexing: AtomicBool::new(false),
            last_indexed_time: AtomicI64::new(0),
        }
    }

    /// Format a number with thousand separators (e.g., 38304 -> "38,304")
    pub fn format_number(n: usize) -> String {
        let s = n.to_string();
        let mut result = String::new();
        for (i, c) in s.chars().rev().enumerate() {
            if i > 0 && i % 3 == 0 {
                result.push(',');
            }
            result.push(c);
        }
        result.chars().rev().collect()
    }

    pub fn set_indexing(&self, indexing: bool) {
        self.is_indexing.store(indexing, Ordering::SeqCst);
    }

    pub fn set_count(&self, count: usize) {
        self.indexed_count.store(count, Ordering::SeqCst);
        self.last_indexed_time.store(chrono::Utc::now().timestamp(), Ordering::SeqCst);
    }

    fn format_relative_time(timestamp: i64) -> String {
        let now = chrono::Utc::now().timestamp();
        let diff = now - timestamp;

        if diff < 60 {
            "just now".to_string()
        } else if diff < 3600 {
            let mins = diff / 60;
            format!("{} min ago", mins)
        } else if diff < 86400 {
            let hours = diff / 3600;
            format!("{} hr ago", hours)
        } else {
            let days = diff / 86400;
            format!("{} day ago", days)
        }
    }

    pub fn get_tooltip(&self) -> String {
        let count = self.indexed_count.load(Ordering::SeqCst);
        let indexing = self.is_indexing.load(Ordering::SeqCst);
        let last_time = self.last_indexed_time.load(Ordering::SeqCst);
        let count_str = Self::format_number(count);

        if indexing {
            format!("Lumen - Indexing... ({} items)\nPress Ctrl+Space to search", count_str)
        } else if count > 0 {
            let time_str = if last_time > 0 {
                format!(" ({})", Self::format_relative_time(last_time))
            } else {
                String::new()
            };
            format!("Lumen - {} items indexed{}\nPress Ctrl+Space to search", count_str, time_str)
        } else {
            "Lumen - Press Ctrl+Space to search".to_string()
        }
    }
}

/// Create a simple icon (orange circle)
fn create_icon() -> Icon {
    let size = 32u32;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);

    for y in 0..size {
        for x in 0..size {
            let distance_from_center =
                (((x as f32 - size as f32 / 2.0).powi(2) + (y as f32 - size as f32 / 2.0).powi(2))
                    .sqrt()
                    / (size as f32 / 2.0))
                .min(1.0);

            if distance_from_center < 0.8 {
                rgba.push(255); // R
                rgba.push((180.0 + 75.0 * (1.0 - distance_from_center)) as u8); // G
                rgba.push(50); // B
                rgba.push(255); // A
            } else {
                rgba.push(0);
                rgba.push(0);
                rgba.push(0);
                rgba.push(0);
            }
        }
    }

    Icon::from_rgba(rgba, size, size).expect("Failed to create icon")
}

/// Kill lumen-ui processes
#[cfg(windows)]
fn kill_lumen_ui() {
    use std::process::Command;
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    let _ = Command::new("taskkill")
        .args(["/F", "/IM", "lumen-ui.exe"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

#[cfg(not(windows))]
fn kill_lumen_ui() {
    use std::process::Command;
    let _ = Command::new("pkill").arg("lumen-ui").output();
}

/// Check if Lumen is set to start with Windows
#[cfg(windows)]
fn is_startup_enabled() -> bool {
    use winreg::enums::*;
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) = hkcu.open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Run") {
        key.get_value::<String, _>("Lumen").is_ok()
    } else {
        false
    }
}

#[cfg(not(windows))]
fn is_startup_enabled() -> bool {
    false
}

/// Enable or disable starting with Windows
#[cfg(windows)]
fn set_startup_enabled(enabled: bool) {
    use winreg::enums::*;
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) = hkcu.open_subkey_with_flags(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
        KEY_SET_VALUE | KEY_QUERY_VALUE,
    ) {
        if enabled {
            // Get path to lumen-ui.exe
            if let Ok(exe_path) = std::env::current_exe() {
                if let Some(exe_dir) = exe_path.parent() {
                    let ui_path = exe_dir.join("lumen-ui.exe");
                    if ui_path.exists() {
                        let _ = key.set_value("Lumen", &ui_path.to_string_lossy().to_string());
                        info!("Added Lumen to startup");
                    }
                }
            }
        } else {
            let _ = key.delete_value("Lumen");
            info!("Removed Lumen from startup");
        }
    }
}

#[cfg(not(windows))]
fn set_startup_enabled(_enabled: bool) {
    // Not implemented for non-Windows
}

/// Launch lumen-ui
#[cfg(windows)]
fn launch_lumen_ui() {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    const DETACHED_PROCESS: u32 = 0x00000008;

    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            let ui_path = exe_dir.join("lumen-ui.exe");
            if ui_path.exists() {
                let _ = Command::new(&ui_path)
                    .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
                    .spawn();
                info!("Launched lumen-ui");
            }
        }
    }
}

#[cfg(not(windows))]
fn launch_lumen_ui() {
    use std::process::Command;
    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            let ui_path = exe_dir.join("lumen-ui");
            if ui_path.exists() {
                let _ = Command::new(&ui_path).spawn();
            }
        }
    }
}

/// Pump Windows messages (required for tray menu to work)
#[cfg(windows)]
fn pump_windows_messages() {
    use winapi::um::winuser::{DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE};
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(not(windows))]
fn pump_windows_messages() {
    // No-op on non-Windows
}

/// Run the system tray
pub fn run_tray(running: Arc<AtomicBool>, status: Arc<TrayStatus>) -> Result<()> {
    // Create menu
    let menu = Menu::new();

    let status_item = MenuItem::new("Status: Starting...", false, None);
    menu.append(&status_item)?;
    menu.append(&PredefinedMenuItem::separator())?;

    let reindex_item = MenuItem::new("Reindex Now", true, None);
    let startup_item = CheckMenuItem::new("Start with Windows", true, is_startup_enabled(), None);
    let quit_all_item = MenuItem::new("Quit Lumen", true, None);

    menu.append(&reindex_item)?;
    menu.append(&startup_item)?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&quit_all_item)?;

    let reindex_id = reindex_item.id().clone();
    let startup_id = startup_item.id().clone();
    let quit_all_id = quit_all_item.id().clone();

    // Create tray icon
    let icon = create_icon();
    let _tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("Lumen - Press Ctrl+Space to search")
        .with_icon(icon)
        .build()?;

    info!("Tray icon created");

    // Event loop
    let menu_channel = MenuEvent::receiver();
    let tray_channel = TrayIconEvent::receiver();
    let mut last_tooltip = String::new();

    loop {
        // Pump Windows messages - required for tray menu to work!
        pump_windows_messages();

        // Update tooltip if status changed
        let new_tooltip = status.get_tooltip();
        if new_tooltip != last_tooltip {
            let _ = _tray.set_tooltip(Some(&new_tooltip));

            // Update status menu item text
            let count = status.indexed_count.load(Ordering::SeqCst);
            let indexing = status.is_indexing.load(Ordering::SeqCst);
            let count_str = TrayStatus::format_number(count);
            let status_text = if indexing {
                format!("Indexing... ({} items)", count_str)
            } else {
                format!("{} items indexed", count_str)
            };
            status_item.set_text(&status_text);

            last_tooltip = new_tooltip;
        }

        // Handle tray icon double-click
        if let Ok(event) = tray_channel.try_recv() {
            if let TrayIconEvent::DoubleClick { .. } = event {
                info!("Tray double-clicked, launching UI");
                launch_lumen_ui();
            }
        }

        // Handle menu events
        if let Ok(event) = menu_channel.try_recv() {
            if event.id == reindex_id {
                info!("Reindex requested");
                // Run reindex in background thread so tray stays responsive
                if !status.is_indexing.load(Ordering::SeqCst) {
                    let status_bg = status.clone();
                    std::thread::spawn(move || {
                        status_bg.set_indexing(true);
                        status_bg.indexed_count.store(0, Ordering::SeqCst); // Reset counter
                        if let Ok(db) = lumen_core::Database::open_default() {
                            // Use the status counter directly for live updates
                            let progress = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
                            let progress_clone = progress.clone();
                            let status_updater = status_bg.clone();

                            // Spawn a thread to update status periodically
                            let updater_handle = std::thread::spawn(move || {
                                while status_updater.is_indexing.load(Ordering::SeqCst) {
                                    let count = progress_clone.load(Ordering::Relaxed);
                                    status_updater.indexed_count.store(count, Ordering::SeqCst);
                                    std::thread::sleep(std::time::Duration::from_millis(250));
                                }
                            });

                            match crate::indexer::run_indexer_with_progress(&db, Some(progress)) {
                                Ok(count) => {
                                    info!("Reindexed {} items", count);
                                    status_bg.set_count(count);
                                }
                                Err(e) => log::error!("Reindex error: {}", e),
                            }
                            status_bg.set_indexing(false);
                            let _ = updater_handle.join();
                        } else {
                            status_bg.set_indexing(false);
                        }
                    });
                } else {
                    info!("Reindex already in progress, skipping");
                }
            } else if event.id == startup_id {
                let new_state = startup_item.is_checked();
                info!("Startup toggled: {}", new_state);
                set_startup_enabled(new_state);
            } else if event.id == quit_all_id {
                info!("Quit All requested");
                kill_lumen_ui();
                running.store(false, Ordering::Relaxed);
                break;
            }
        }

        if !running.load(Ordering::Relaxed) {
            break;
        }

        // Small sleep to avoid busy-waiting
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    Ok(())
}
