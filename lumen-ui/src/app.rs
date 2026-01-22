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
        // Search input
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            ui.label(RichText::new("\u{1F50D}").size(18.0));
            ui.add_space(8.0);

            let response = ui.add_sized(
                [ui.available_width() - 8.0, 32.0],
                egui::TextEdit::singleline(&mut self.search_query)
                    .font(egui::TextStyle::Heading)
                    .hint_text("Type to search...")
                    .frame(false),
            );

            if self.focus_search {
                response.request_focus();
                self.focus_search = false;
            }

            if response.changed() {
                self.perform_search();
            }
        });

        // Handle keyboard AFTER text edit - capture key states
        let (arrow_down, arrow_up, enter, tab, shift_tab) = ctx.input(|i| {
            (
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::Tab) && !i.modifiers.shift,
                i.key_pressed(Key::Tab) && i.modifiers.shift,
            )
        });

        // Apply navigation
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
        }

        ui.add_space(12.0);
        ui.add(egui::Separator::default().horizontal());
        ui.add_space(8.0);

        // Results list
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
                .auto_shrink([false, true])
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
    }
}

impl eframe::App for LumenApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(std::time::Duration::from_millis(16));

        if self.toggle_requested.swap(false, Ordering::SeqCst) {
            info!("Toggle requested");
            self.toggle_visibility();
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

        // Handle pending launch after UI is drawn
        if self.pending_launch {
            self.pending_launch = false;
            self.launch_selected();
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

            let text_pos = rect.min + egui::vec2(56.0, 8.0);
            ui.painter().text(
                text_pos,
                egui::Align2::LEFT_TOP,
                &item.name,
                egui::FontId::proportional(16.0),
                egui::Color32::WHITE,
            );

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
