use anyhow::Result;
use log::info;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, TrayIconBuilder};

/// Create a simple icon (16x16 orange square for visibility)
fn create_icon() -> Icon {
    let size = 32u32;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);

    for y in 0..size {
        for x in 0..size {
            // Create a simple gradient icon (orange/yellow)
            let distance_from_center =
                (((x as f32 - size as f32 / 2.0).powi(2) + (y as f32 - size as f32 / 2.0).powi(2))
                    .sqrt()
                    / (size as f32 / 2.0))
                .min(1.0);

            if distance_from_center < 0.8 {
                // Orange color with slight gradient
                rgba.push(255); // R
                rgba.push((180.0 + 75.0 * (1.0 - distance_from_center)) as u8); // G
                rgba.push(50); // B
                rgba.push(255); // A
            } else {
                // Transparent
                rgba.push(0);
                rgba.push(0);
                rgba.push(0);
                rgba.push(0);
            }
        }
    }

    Icon::from_rgba(rgba, size, size).expect("Failed to create icon")
}

/// Run the system tray
pub fn run_tray(running: Arc<AtomicBool>) -> Result<()> {
    // Create menu
    let menu = Menu::new();

    let reindex_item = MenuItem::new("Reindex Now", true, None);
    let quit_item = MenuItem::new("Quit", true, None);

    menu.append(&reindex_item)?;
    menu.append(&quit_item)?;

    let reindex_id = reindex_item.id().clone();
    let quit_id = quit_item.id().clone();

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

    loop {
        if let Ok(event) = menu_channel.recv_timeout(std::time::Duration::from_millis(100)) {
            if event.id == reindex_id {
                info!("Reindex requested");
                if let Ok(db) = lumen_core::Database::open_default() {
                    match crate::indexer::run_indexer(&db) {
                        Ok(count) => info!("Reindexed {} items", count),
                        Err(e) => log::error!("Reindex error: {}", e),
                    }
                }
            } else if event.id == quit_id {
                info!("Quit requested");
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
