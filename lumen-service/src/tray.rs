use anyhow::Result;
use log::info;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::Arc;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIconBuilder};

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

        if indexing {
            format!("Lumen - Indexing... ({} items)\nPress Ctrl+Space to search", count)
        } else if count > 0 {
            let time_str = if last_time > 0 {
                format!(" ({})", Self::format_relative_time(last_time))
            } else {
                String::new()
            };
            format!("Lumen - {} items indexed{}\nPress Ctrl+Space to search", count, time_str)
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

/// Run the system tray
pub fn run_tray(running: Arc<AtomicBool>, status: Arc<TrayStatus>) -> Result<()> {
    // Create menu
    let menu = Menu::new();

    let status_item = MenuItem::new("Status: Starting...", false, None);
    menu.append(&status_item)?;
    menu.append(&PredefinedMenuItem::separator())?;

    let reindex_item = MenuItem::new("Reindex Now", true, None);
    let quit_all_item = MenuItem::new("Quit Lumen", true, None);

    menu.append(&reindex_item)?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&quit_all_item)?;

    let reindex_id = reindex_item.id().clone();
    let quit_all_id = quit_all_item.id().clone();

    // Create tray icon
    let icon = create_icon();
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("Lumen - Press Ctrl+Space to search")
        .with_icon(icon)
        .build()?;

    info!("Tray icon created");

    // Event loop
    let menu_channel = MenuEvent::receiver();
    let mut last_tooltip = String::new();

    loop {
        // Update tooltip if status changed
        let new_tooltip = status.get_tooltip();
        if new_tooltip != last_tooltip {
            let _ = tray.set_tooltip(Some(&new_tooltip));

            // Update status menu item text
            let count = status.indexed_count.load(Ordering::SeqCst);
            let indexing = status.is_indexing.load(Ordering::SeqCst);
            let status_text = if indexing {
                format!("Indexing... ({} items)", count)
            } else {
                format!("{} items indexed", count)
            };
            status_item.set_text(&status_text);

            last_tooltip = new_tooltip;
        }

        if let Ok(event) = menu_channel.recv_timeout(std::time::Duration::from_millis(100)) {
            if event.id == reindex_id {
                info!("Reindex requested");
                status.set_indexing(true);
                if let Ok(db) = lumen_core::Database::open_default() {
                    match crate::indexer::run_indexer(&db) {
                        Ok(count) => {
                            info!("Reindexed {} items", count);
                            status.set_count(count);
                        }
                        Err(e) => log::error!("Reindex error: {}", e),
                    }
                }
                status.set_indexing(false);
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
    }

    Ok(())
}
