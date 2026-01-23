#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod indexer;
mod tray;

use anyhow::Result;
use log::{error, info};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use tray::TrayStatus;

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    info!("Lumen Service starting...");

    // Create shared status for tray
    let status = Arc::new(TrayStatus::new());
    let running = Arc::new(AtomicBool::new(true));

    // Clone for indexer thread
    let status_clone = status.clone();
    let running_clone = running.clone();

    // Start indexer in background thread so tray appears immediately
    let indexer_handle = thread::spawn(move || {
        // Open database
        let db_path = match lumen_core::Database::default_path() {
            Ok(p) => p,
            Err(e) => {
                error!("Failed to get database path: {}", e);
                return;
            }
        };

        let db = match lumen_core::Database::open(&db_path) {
            Ok(db) => {
                info!("Database opened at {:?}", db_path);
                db
            }
            Err(e) => {
                error!("Failed to open database: {}", e);
                return;
            }
        };

        // Run initial index with live progress
        info!("Running initial index...");
        status_clone.set_indexing(true);

        // Create progress counter that updates status live
        let progress = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let progress_for_updater = progress.clone();
        let status_for_updater = status_clone.clone();

        // Spawn updater thread
        let updater = thread::spawn(move || {
            while status_for_updater.is_indexing.load(Ordering::SeqCst) {
                let count = progress_for_updater.load(Ordering::Relaxed);
                status_for_updater.indexed_count.store(count, Ordering::SeqCst);
                thread::sleep(Duration::from_millis(250));
            }
        });

        match indexer::run_indexer_with_progress(&db, Some(progress)) {
            Ok(count) => {
                info!("Indexed {} items", count);
                status_clone.set_count(count);
            }
            Err(e) => error!("Indexing error: {}", e),
        }
        status_clone.set_indexing(false);
        let _ = updater.join();

        // Periodic re-indexing loop
        let reindex_interval = Duration::from_secs(5 * 60); // 5 minutes
        while running_clone.load(Ordering::Relaxed) {
            thread::sleep(reindex_interval);
            if !running_clone.load(Ordering::Relaxed) {
                break;
            }
            info!("Running periodic re-index...");
            status_clone.set_indexing(true);
            status_clone.indexed_count.store(0, Ordering::SeqCst);

            let progress = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let progress_for_updater = progress.clone();
            let status_for_updater = status_clone.clone();

            let updater = thread::spawn(move || {
                while status_for_updater.is_indexing.load(Ordering::SeqCst) {
                    let count = progress_for_updater.load(Ordering::Relaxed);
                    status_for_updater.indexed_count.store(count, Ordering::SeqCst);
                    thread::sleep(Duration::from_millis(250));
                }
            });

            match indexer::run_indexer_with_progress(&db, Some(progress)) {
                Ok(count) => {
                    info!("Re-indexed {} items", count);
                    status_clone.set_count(count);
                }
                Err(e) => error!("Re-indexing error: {}", e),
            }
            status_clone.set_indexing(false);
            let _ = updater.join();
        }
    });

    // Run system tray immediately (blocks until quit)
    info!("Starting system tray...");
    tray::run_tray(running, status)?;

    // Wait for indexer thread to finish
    let _ = indexer_handle.join();

    info!("Lumen Service stopped.");
    Ok(())
}
