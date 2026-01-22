#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod indexer;
mod tray;

use anyhow::Result;
use log::{error, info};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    info!("Lumen Service starting...");

    // Open database
    let db = lumen_core::Database::open_default()?;
    info!("Database opened at {:?}", lumen_core::Database::default_path()?);

    // Run initial index
    info!("Running initial index...");
    match indexer::run_indexer(&db) {
        Ok(count) => info!("Indexed {} items", count),
        Err(e) => error!("Indexing error: {}", e),
    }

    // Set up shutdown signal
    let running = Arc::new(AtomicBool::new(true));
    let running_clone = running.clone();

    // Start periodic re-indexer in background
    let db_path = lumen_core::Database::default_path()?;
    let indexer_handle = thread::spawn(move || {
        let reindex_interval = Duration::from_secs(5 * 60); // 5 minutes
        while running_clone.load(Ordering::Relaxed) {
            thread::sleep(reindex_interval);
            if !running_clone.load(Ordering::Relaxed) {
                break;
            }
            info!("Running periodic re-index...");
            if let Ok(db) = lumen_core::Database::open(&db_path) {
                match indexer::run_indexer(&db) {
                    Ok(count) => info!("Re-indexed {} items", count),
                    Err(e) => error!("Re-indexing error: {}", e),
                }
            }
        }
    });

    // Run system tray (blocks until quit)
    info!("Starting system tray...");
    tray::run_tray(running)?;

    // Wait for indexer thread to finish
    let _ = indexer_handle.join();

    info!("Lumen Service stopped.");
    Ok(())
}
