#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;

use anyhow::Result;
use app::LumenApp;
use eframe::egui;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use log::info;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;
#[cfg(windows)]
const DETACHED_PROCESS: u32 = 0x00000008;

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    info!("Lumen UI starting...");

    // Start lumen-service in the background
    start_service();

    // Set up global hotkey manager
    let hotkey_manager = GlobalHotKeyManager::new()?;

    // Register Ctrl+Space
    use global_hotkey::hotkey::{Code, HotKey, Modifiers};
    let hotkey = HotKey::new(Some(Modifiers::CONTROL), Code::Space);
    hotkey_manager.register(hotkey)?;
    info!("Registered hotkey: Ctrl+Space");

    // Visibility state shared between hotkey handler and app
    let visible = Arc::new(AtomicBool::new(false));
    let toggle_requested = Arc::new(AtomicBool::new(false));
    let toggle_for_handler = toggle_requested.clone();

    // Spawn hotkey listener thread
    std::thread::spawn(move || {
        let receiver = GlobalHotKeyEvent::receiver();
        loop {
            if let Ok(event) = receiver.recv() {
                if event.state == HotKeyState::Pressed {
                    info!("Hotkey pressed, toggling visibility");
                    toggle_for_handler.store(true, Ordering::SeqCst);
                }
            }
        }
    });

    // Configure eframe - start visible, app will minimize on first frame
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([700.0, 400.0])
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false),
        centered: true,
        ..Default::default()
    };

    // Run the app
    eframe::run_native(
        "Lumen",
        options,
        Box::new(move |cc| {
            // Set up custom fonts and style
            setup_style(&cc.egui_ctx);
            Ok(Box::new(LumenApp::new(cc, visible, toggle_requested)))
        }),
    )
    .map_err(|e| anyhow::anyhow!("eframe error: {}", e))?;

    Ok(())
}

fn setup_style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();

    // Dark theme base
    style.visuals = egui::Visuals::dark();

    // Make everything transparent - no borders
    style.visuals.window_fill = egui::Color32::TRANSPARENT;
    style.visuals.panel_fill = egui::Color32::TRANSPARENT;
    style.visuals.window_rounding = egui::Rounding::ZERO;
    style.visuals.window_stroke = egui::Stroke::NONE;
    style.visuals.window_shadow = egui::epaint::Shadow::NONE;

    // Selection colors
    style.visuals.selection.bg_fill = egui::Color32::from_rgb(0, 120, 212);
    style.visuals.selection.stroke = egui::Stroke::NONE;

    // Widget styling
    style.visuals.widgets.inactive.bg_fill = egui::Color32::from_gray(50);
    style.visuals.widgets.inactive.rounding = egui::Rounding::same(6.0);
    style.visuals.widgets.hovered.bg_fill = egui::Color32::from_gray(60);
    style.visuals.widgets.active.bg_fill = egui::Color32::from_gray(70);

    ctx.set_style(style);
}

/// Start lumen-service.exe in the background if not already running
fn start_service() {
    // Get the path to the current executable
    let current_exe = match std::env::current_exe() {
        Ok(path) => path,
        Err(e) => {
            info!("Could not get current exe path: {}", e);
            return;
        }
    };

    // Get the directory containing the executable
    let exe_dir = match current_exe.parent() {
        Some(dir) => dir,
        None => {
            info!("Could not get exe directory");
            return;
        }
    };

    // Build path to lumen-service
    let service_path = exe_dir.join("lumen-service.exe");

    if !service_path.exists() {
        info!("lumen-service.exe not found at {:?}", service_path);
        return;
    }

    info!("Starting lumen-service from {:?}", service_path);

    // Start the service in the background
    #[cfg(windows)]
    {
        match Command::new(&service_path)
            .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
            .spawn()
        {
            Ok(_) => info!("lumen-service started successfully"),
            Err(e) => info!("Failed to start lumen-service: {}", e),
        }
    }

    #[cfg(not(windows))]
    {
        match Command::new(&service_path).spawn() {
            Ok(_) => info!("lumen-service started successfully"),
            Err(e) => info!("Failed to start lumen-service: {}", e),
        }
    }
}
