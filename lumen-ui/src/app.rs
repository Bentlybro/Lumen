use eframe::egui::{self, Key, RichText};
use log::{error, info};
use lumen_core::{Database, ItemType, SearchEngine, SearchResult};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const MAX_RESULTS: usize = 8;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Format a timestamp as relative time (e.g., "2 min ago")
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

/// Try to evaluate a math expression
fn try_eval_math(query: &str) -> Option<String> {
    // Skip if it looks like a search query (has letters that aren't math functions)
    let query_trimmed = query.trim();
    if query_trimmed.is_empty() {
        return None;
    }

    // Check if it contains math-like characters
    let has_math_chars = query_trimmed.chars().any(|c| {
        matches!(c, '+' | '-' | '*' | '/' | '^' | '(' | ')' | '.')
    }) || query_trimmed.contains("sqrt") || query_trimmed.contains("sin")
        || query_trimmed.contains("cos") || query_trimmed.contains("tan")
        || query_trimmed.contains("log") || query_trimmed.contains("ln")
        || query_trimmed.contains("pi") || query_trimmed.contains("abs");

    if !has_math_chars {
        return None;
    }

    // Try to evaluate
    match meval::eval_str(query_trimmed) {
        Ok(result) => {
            // Format nicely - avoid showing tiny floating point errors
            if (result - result.round()).abs() < 1e-10 {
                Some(format!("= {}", result.round() as i64))
            } else {
                Some(format!("= {:.6}", result).trim_end_matches('0').trim_end_matches('.').to_string())
            }
        }
        Err(_) => None,
    }
}

pub struct LumenApp {
    search_query: String,
    results: Vec<SearchResult>,
    selected_index: usize,
    db: Option<Database>,
    search_engine: SearchEngine,
    visible: Arc<AtomicBool>,
    toggle_requested: Arc<AtomicBool>,
    focus_search: bool,
    first_frame: bool,
    pending_launch: bool,
    pending_open_folder: bool,
    last_indexed_time: Option<i64>,
    last_status_check: std::time::Instant,
}

impl LumenApp {
    pub fn new(
        _cc: &eframe::CreationContext<'_>,
        visible: Arc<AtomicBool>,
        toggle_requested: Arc<AtomicBool>,
    ) -> Self {
        let db = match Database::open_default() {
            Ok(db) => {
                info!("Database opened successfully");
                Some(db)
            }
            Err(e) => {
                error!("Failed to open database: {}", e);
                None
            }
        };

        let last_indexed_time = db.as_ref().and_then(|db| db.get_last_indexed_time().ok().flatten());

        Self {
            search_query: String::new(),
            results: Vec::new(),
            selected_index: 0,
            db,
            search_engine: SearchEngine::new(),
            visible,
            toggle_requested,
            focus_search: true,
            first_frame: true,
            pending_launch: false,
            pending_open_folder: false,
            last_indexed_time,
            last_status_check: std::time::Instant::now(),
        }
    }

    fn refresh_last_indexed_time(&mut self) {
        if let Some(ref db) = self.db {
            if let Ok(Some(time)) = db.get_last_indexed_time() {
                self.last_indexed_time = Some(time);
            }
        }
    }

    fn perform_search(&mut self) {
        if let Some(ref db) = self.db {
            match db.get_all_items() {
                Ok(items) => {
                    self.results =
                        self.search_engine
                            .search(&self.search_query, &items, MAX_RESULTS);
                    self.selected_index = 0;
                }
                Err(e) => {
                    error!("Search error: {}", e);
                    self.results.clear();
                }
            }
        }
    }

    fn launch_selected(&mut self) {
        if let Some(result) = self.results.get(self.selected_index) {
            let path = result.item.path.clone();
            let name = result.item.name.clone();
            let item_type = result.item.item_type;

            info!("Launching: {}", path);

            // Record launch in database
            if let Some(ref db) = self.db {
                if let Err(e) = db.record_launch(&path) {
                    error!("Failed to record launch: {}", e);
                }
            }

            // For apps, try to focus existing window first
            #[cfg(windows)]
            {
                if item_type == ItemType::App {
                    if Self::try_focus_existing_window(&name) {
                        info!("Focused existing window for: {}", name);
                        self.hide();
                        return;
                    }
                }

                // Launch new instance
                let _ = Command::new("cmd")
                    .args(["/C", "start", "", &path])
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn();
            }

            #[cfg(not(windows))]
            {
                let _ = Command::new("xdg-open").arg(&path).spawn();
            }

            self.hide();
        }
    }

    fn open_selected_folder(&mut self) {
        if let Some(result) = self.results.get(self.selected_index) {
            let path = std::path::Path::new(&result.item.path);
            let folder = if path.is_file() {
                path.parent().map(|p| p.to_string_lossy().to_string())
            } else {
                Some(result.item.path.clone())
            };

            if let Some(folder_path) = folder {
                info!("Opening folder: {}", folder_path);

                #[cfg(windows)]
                {
                    let _ = Command::new("explorer")
                        .arg(&folder_path)
                        .spawn();
                }

                #[cfg(not(windows))]
                {
                    let _ = Command::new("xdg-open").arg(&folder_path).spawn();
                }

                self.hide();
            }
        }
    }

    fn copy_selected_path(&self, ctx: &egui::Context) {
        if let Some(result) = self.results.get(self.selected_index) {
            ctx.copy_text(result.item.path.clone());
            info!("Copied path to clipboard: {}", result.item.path);
        }
    }

    #[cfg(windows)]
    fn try_focus_existing_window(app_name: &str) -> bool {
        // Common app name mappings
        let search_terms: Vec<&str> = match app_name.to_lowercase().as_str() {
            "notepad" => vec!["Notepad"],
            "calculator" => vec!["Calculator"],
            "claude" => vec!["Claude"],
            "discord" => vec!["Discord"],
            "spotify" => vec!["Spotify"],
            "chrome" | "google chrome" => vec!["Chrome", "Google Chrome"],
            "firefox" => vec!["Firefox", "Mozilla Firefox"],
            "code" | "visual studio code" => vec!["Visual Studio Code"],
            "explorer" | "file explorer" => vec!["File Explorer"],
            _ => vec![app_name],
        };

        unsafe {
            use winapi::um::winuser::{
                EnumWindows, GetWindowTextW, IsWindowVisible, SetForegroundWindow,
                ShowWindow, SW_RESTORE,
            };
            use winapi::shared::windef::HWND;
            use winapi::shared::minwindef::{BOOL, LPARAM, TRUE, FALSE};

            struct SearchData {
                search_terms: Vec<String>,
                found_hwnd: HWND,
            }

            unsafe extern "system" fn enum_callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
                let data = &mut *(lparam as *mut SearchData);

                if IsWindowVisible(hwnd) == 0 {
                    return TRUE;
                }

                // Get window title
                let mut title: [u16; 512] = [0; 512];
                let len = GetWindowTextW(hwnd, title.as_mut_ptr(), 512);
                if len > 0 {
                    let title_str = String::from_utf16_lossy(&title[..len as usize]);
                    let title_lower = title_str.to_lowercase();

                    for term in &data.search_terms {
                        if title_lower.contains(&term.to_lowercase()) {
                            data.found_hwnd = hwnd;
                            return FALSE; // Stop enumeration
                        }
                    }
                }

                TRUE // Continue enumeration
            }

            let mut data = SearchData {
                search_terms: search_terms.iter().map(|s| s.to_string()).collect(),
                found_hwnd: std::ptr::null_mut(),
            };

            EnumWindows(Some(enum_callback), &mut data as *mut _ as LPARAM);

            if !data.found_hwnd.is_null() {
                ShowWindow(data.found_hwnd, SW_RESTORE);
                SetForegroundWindow(data.found_hwnd);
                return true;
            }
        }

        false
    }

    fn hide(&mut self) {
        info!("Hiding window");
        self.visible.store(false, Ordering::SeqCst);
        self.search_query.clear();
        self.results.clear();
        self.selected_index = 0;
    }

    fn show(&mut self) {
        info!("Showing window");
        self.visible.store(true, Ordering::SeqCst);
        self.focus_search = true;
        self.perform_search();
    }

    fn toggle_visibility(&mut self) {
        if self.visible.load(Ordering::SeqCst) {
            self.hide();
        } else {
            self.show();
        }
    }

    fn draw_content(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        // Calculate available height for scroll area
        let total_height = ui.available_height();
        let hints_height = 24.0; // Space for hints at bottom
        let header_height = 60.0; // Search bar + separator
        let scroll_height = total_height - hints_height - header_height;

        // Search input row with status
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            ui.label(RichText::new("\u{1F50D}").size(18.0));
            ui.add_space(8.0);

            let response = ui.add_sized(
                [ui.available_width() - 100.0, 32.0],
                egui::TextEdit::singleline(&mut self.search_query)
                    .font(egui::TextStyle::Heading)
                    .hint_text("Type to search...")
                    .frame(false),
            );

            // Show last indexed time on the right
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(time) = self.last_indexed_time {
                    ui.label(
                        RichText::new(format_relative_time(time))
                            .color(egui::Color32::from_gray(100))
                            .size(11.0),
                    );
                }
            });

            if self.focus_search {
                response.request_focus();
                self.focus_search = false;
            }

            if response.changed() {
                self.perform_search();
            }
        });

        // Show calculator result if applicable
        if let Some(calc_result) = try_eval_math(&self.search_query) {
            ui.horizontal(|ui| {
                ui.add_space(36.0);
                ui.label(
                    RichText::new(calc_result)
                        .color(egui::Color32::from_rgb(100, 200, 100))
                        .size(16.0),
                );
            });
        }

        // Handle keyboard AFTER text edit - capture key states
        let (arrow_down, arrow_up, enter, ctrl_enter, ctrl_c, tab, shift_tab) = ctx.input(|i| {
            (
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::Enter) && !i.modifiers.ctrl,
                i.key_pressed(Key::Enter) && i.modifiers.ctrl,
                i.key_pressed(Key::C) && i.modifiers.ctrl,
                i.key_pressed(Key::Tab) && !i.modifiers.shift,
                i.key_pressed(Key::Tab) && i.modifiers.shift,
            )
        });

        // Apply navigation and actions
        if !self.results.is_empty() {
            if arrow_down || tab {
                self.selected_index = (self.selected_index + 1).min(self.results.len() - 1);
            }
            if arrow_up || shift_tab {
                self.selected_index = self.selected_index.saturating_sub(1);
            }
            if enter {
                self.pending_launch = true;
            }
            if ctrl_enter {
                self.pending_open_folder = true;
            }
            if ctrl_c {
                self.copy_selected_path(ctx);
            }
        }

        ui.add_space(8.0);
        ui.add(egui::Separator::default().horizontal());
        ui.add_space(4.0);

        // Results list with fixed height
        if self.results.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(40.0);
                let text = if self.search_query.is_empty() {
                    "Type to search for apps and files"
                } else {
                    "No results found"
                };
                ui.label(
                    RichText::new(text)
                        .color(egui::Color32::from_gray(120))
                        .size(14.0),
                );
            });
        } else {
            let mut clicked_index: Option<usize> = None;
            let mut hovered_index: Option<usize> = None;

            egui::ScrollArea::vertical()
                .max_height(scroll_height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (index, result) in self.results.iter().enumerate() {
                        let is_selected = index == self.selected_index;
                        let response = ui.add(ResultItem::new(result, is_selected));

                        // Scroll to selected item when navigating with keyboard
                        if is_selected {
                            response.scroll_to_me(Some(egui::Align::Center));
                        }

                        if response.clicked() {
                            clicked_index = Some(index);
                        }
                        if response.hovered() && !is_selected {
                            hovered_index = Some(index);
                        }
                    }
                });

            if let Some(index) = clicked_index {
                self.selected_index = index;
                self.pending_launch = true;
            } else if let Some(index) = hovered_index {
                self.selected_index = index;
            }
        }

        // Keyboard hints at the very bottom
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
            ui.label(
                RichText::new("Up/Down Navigate  |  Enter Open  |  Ctrl+Enter Folder  |  Ctrl+C Copy  |  Esc Close")
                    .color(egui::Color32::from_gray(90))
                    .size(10.0),
            );
        });
    }
}

impl eframe::App for LumenApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(std::time::Duration::from_millis(16));

        if self.toggle_requested.swap(false, Ordering::SeqCst) {
            info!("Toggle requested");
            self.toggle_visibility();
        }

        // Check for external signal to show UI (from tray double-click)
        if lumen_core::check_show_signal() {
            info!("Show signal received from tray");
            self.show();
        }

        // Periodically refresh the last indexed time (every 30 seconds)
        if self.last_status_check.elapsed() > std::time::Duration::from_secs(30) {
            self.refresh_last_indexed_time();
            self.last_status_check = std::time::Instant::now();
        }

        let is_visible = self.visible.load(Ordering::SeqCst);

        if self.first_frame {
            self.first_frame = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            return;
        }

        if is_visible {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            return;
        }

        // Handle Escape
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.hide();
            return;
        }

        // Main panel
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(egui::Color32::from_rgba_unmultiplied(25, 25, 30, 210))
                    .inner_margin(20.0)
                    .rounding(0.0),
            )
            .show(ctx, |ui| {
                self.draw_content(ui, ctx);
            });

        // Handle pending actions after UI is drawn
        if self.pending_launch {
            self.pending_launch = false;
            self.launch_selected();
        }
        if self.pending_open_folder {
            self.pending_open_folder = false;
            self.open_selected_folder();
        }
    }
}

struct ResultItem<'a> {
    result: &'a SearchResult,
    selected: bool,
}

impl<'a> ResultItem<'a> {
    fn new(result: &'a SearchResult, selected: bool) -> Self {
        Self { result, selected }
    }
}

impl egui::Widget for ResultItem<'_> {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        let item = &self.result.item;
        let match_indices = &self.result.match_indices;
        let desired_size = egui::vec2(ui.available_width(), 48.0);
        let (rect, response) = ui.allocate_exact_size(desired_size, egui::Sense::click());

        if ui.is_rect_visible(rect) {
            let bg_color = if self.selected {
                egui::Color32::from_rgba_unmultiplied(0, 100, 180, 200)
            } else if response.hovered() {
                egui::Color32::from_rgba_unmultiplied(60, 60, 60, 150)
            } else {
                egui::Color32::TRANSPARENT
            };

            ui.painter()
                .rect_filled(rect, egui::Rounding::same(8.0), bg_color);

            let icon = match item.item_type {
                lumen_core::ItemType::App => "\u{1F4BB}",
                lumen_core::ItemType::File => "\u{1F4C4}",
            };

            let icon_rect = egui::Rect::from_min_size(
                rect.min + egui::vec2(12.0, 8.0),
                egui::vec2(32.0, 32.0),
            );

            ui.painter().text(
                icon_rect.center(),
                egui::Align2::CENTER_CENTER,
                icon,
                egui::FontId::proportional(20.0),
                egui::Color32::WHITE,
            );

            // Draw name with highlighted matches
            let font_id = egui::FontId::proportional(16.0);
            let normal_color = egui::Color32::WHITE;
            let highlight_color = egui::Color32::from_rgb(255, 200, 100); // Orange/yellow highlight

            let mut x_offset = 56.0;
            let text_y = rect.min.y + 8.0;

            for (i, ch) in item.name.chars().enumerate() {
                let color = if match_indices.contains(&i) {
                    highlight_color
                } else {
                    normal_color
                };

                let char_str = ch.to_string();
                let galley = ui.painter().layout_no_wrap(char_str.clone(), font_id.clone(), color);
                let char_width = galley.rect.width();

                ui.painter().galley(
                    egui::pos2(rect.min.x + x_offset, text_y),
                    galley,
                    color,
                );

                x_offset += char_width;
            }

            let path_display = if item.path.len() > 70 {
                format!("...{}", &item.path[item.path.len() - 67..])
            } else {
                item.path.clone()
            };

            let path_pos = rect.min + egui::vec2(56.0, 28.0);
            ui.painter().text(
                path_pos,
                egui::Align2::LEFT_TOP,
                path_display,
                egui::FontId::proportional(11.0),
                egui::Color32::from_gray(140),
            );
        }

        response
    }
}
