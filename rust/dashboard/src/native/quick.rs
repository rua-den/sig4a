//! Quick popup (`claude-usage-dashboard --quick-tool <grammar|translation|ocr> [--native]`, launched by the tray
//! hotkeys with the selected text on stdin): the same tool widgets as the dashboard pages in a small borderless,
//! skip-taskbar window. Same behaviour as the WebView quick mode in main.rs:
//! - 420x315 popup, topmost; the OCR popup follows `ocr_popup_always_on_top`;
//! - Esc or the close button ends the process;
//! - Grammar/Translation auto-submit the selected text (Grammar runs Harper locally, Translation Local AI);
//! - OCR: the region picker runs before the window exists (Esc there: no popup at all), the popup opens next to the
//!   region and recognises it at once;
//! - a second launch hands its tool/text to the running popup through `WM_COPYDATA` (class `ClaudeUsageQuickPopup`).

use super::fonts;
use super::ocr_tool::OcrTool;
use super::text_tool::{Kind, TextTool};
use super::theme::{self, Accent, Theme};
use super::titlebar;
use super::tools::{Env, Popup};
use crate::api::Core;
use crate::{geom, region, win};
use cu_core::paths::Paths;
use egui::{Align, Layout, RichText};
use egui_phosphor::regular as ph;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const POPUP_W: f64 = 420.0;
const POPUP_H: f64 = 315.0;
const TOAST_TTL: Duration = Duration::from_millis(2500);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Grammar,
    Translation,
    Ocr,
}

impl Tool {
    pub fn parse(s: &str) -> Option<Tool> {
        match s {
            "grammar" => Some(Tool::Grammar),
            "translation" => Some(Tool::Translation),
            "ocr" => Some(Tool::Ocr),
            _ => None,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Tool::Grammar => "Grammar",
            Tool::Translation => "Translation",
            Tool::Ocr => "OCR",
        }
    }
}

/// `(tool, text)` pairs received from later launches (`WM_COPYDATA`), consumed by the UI thread.
static INBOX: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
static REPAINT: OnceLock<egui::Context> = OnceLock::new();

pub struct QuickApp {
    core: Core,
    theme: Theme,
    tool: Tool,
    grammar: TextTool,
    translation: TextTool,
    ocr: OcrTool,
    hwnd: isize,
    toasts: Vec<(String, Instant)>,
}

impl QuickApp {
    pub fn new(core: Core, hwnd: isize) -> Self {
        let theme = Theme::new(Accent::from_config(&core.cfg()));
        QuickApp {
            core,
            theme,
            tool: Tool::Grammar,
            grammar: TextTool::new(Kind::Grammar),
            translation: TextTool::new(Kind::Translation),
            ocr: OcrTool::default(),
            hwnd,
            toasts: Vec::new(),
        }
    }

    #[cfg(test)]
    pub fn tool(&self) -> Tool {
        self.tool
    }

    /// `openQuickTool(tool, text)`.
    pub fn open(&mut self, tool: Tool, text: &str) {
        self.tool = tool;
        match tool {
            Tool::Grammar => self.grammar.preload(text),
            Tool::Translation => self.translation.preload(text),
            Tool::Ocr => {
                if text.is_empty() {
                    self.ocr.request_capture();
                } else {
                    self.toast("Quick tool OCR cần ảnh; hãy dán hoặc chụp vùng màn hình");
                }
            }
        }
        if self.hwnd != 0 {
            win::set_topmost(self.hwnd, tool != Tool::Ocr || cu_core::config::ocr_popup_always_on_top(&self.core.cfg()));
        }
    }

    /// The region picked before the window existed.
    pub fn open_capture(&mut self, capture: Result<String, String>) {
        self.tool = Tool::Ocr;
        match capture {
            Ok(image) => self.ocr.quick_image(image),
            Err(e) => self.ocr.quick_error(&e),
        }
    }

    #[cfg(test)]
    pub fn ocr(&self) -> &OcrTool {
        &self.ocr
    }

    fn toast(&mut self, text: &str) {
        self.toasts.push((text.to_owned(), Instant::now()));
    }

    fn open_dashboard() {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).arg("--native").spawn();
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let inbox: Vec<(String, String)> = INBOX.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default();
        for (tool, text) in inbox {
            if let Some(tool) = Tool::parse(&tool) {
                self.open(tool, &text);
            }
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !self.ocr.capturing() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        let theme = self.theme;
        egui::Panel::top("quick-header")
            .exact_size(30.0)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::symmetric(10, 4)))
            .show(ui, |ui| {
                let bar = ui.max_rect();
                let drag = ui.interact(bar, egui::Id::unique("quick-drag"), egui::Sense::click_and_drag());
                if drag.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(ph::X).on_hover_text("Đóng (Esc)").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.label(RichText::new(self.tool.title()).strong().color(theme.accent));
                    });
                });
            });

        let QuickApp { core, grammar, translation, ocr, tool, hwnd, .. } = self;
        let settings = || core.local_ai_settings();
        let topmost = cu_core::config::ocr_popup_always_on_top(&core.cfg());
        let mut env = Env::new(&ctx, &theme, &settings, *hwnd);
        env.popup = Some(Popup { topmost });
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::symmetric(12, 6))).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match tool {
                Tool::Grammar => grammar.ui(ui, &mut env),
                Tool::Translation => translation.ui(ui, &mut env),
                Tool::Ocr => ocr.ui(ui, &mut env),
            });
        });
        let (toasts, open_settings) = (std::mem::take(&mut env.toasts), env.open_ai_settings);
        for t in toasts {
            self.toast(&t);
        }
        if open_settings {
            Self::open_dashboard();
            self.toast("Mở Cài đặt Local AI trong dashboard");
        }
        self.toasts.retain(|(_, at)| at.elapsed() < TOAST_TTL);
        if !self.toasts.is_empty() {
            let live: Vec<String> = self.toasts.iter().map(|(t, _)| t.clone()).collect();
            egui::Area::new(egui::Id::unique("quick-toasts")).order(egui::Order::Tooltip).anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -10.0)).interactable(false).show(&ctx, |ui| {
                for t in &live {
                    egui::Frame::new().fill(theme::PANEL).stroke(egui::Stroke::new(1.0, theme.accent)).corner_radius(4.0).inner_margin(egui::Margin::symmetric(10, 4)).show(ui, |ui| {
                        ui.label(RichText::new(t).color(theme.accent));
                    });
                }
            });
            ctx.request_repaint_after(Duration::from_millis(300));
        }
        titlebar::frame_and_resize(&ctx, false);
    }
}

impl eframe::App for QuickApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::BG.to_normalized_gamma_f32()
    }
}

// -------------------------------------------------------------------------------------------------------------
// Process entry

unsafe extern "system" fn stub_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_COPYDATA && lp != 0 {
        // SAFETY: WM_COPYDATA's lParam is a COPYDATASTRUCT that stays valid during the call.
        let cds = unsafe { &*(lp as *const COPYDATASTRUCT) };
        if cds.dwData == 0x4b5442 && cds.cbData <= 32 * 1024 && !cds.lpData.is_null() {
            let bytes = unsafe { std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize) };
            if let Ok(v) = serde_json::from_slice::<[String; 2]>(bytes) {
                if v[0].len() <= 32 && v[1].len() <= 32 * 1024 && Tool::parse(&v[0]).is_some() {
                    if let Ok(mut q) = INBOX.lock() {
                        q.push((v[0].clone(), v[1].clone()));
                    }
                    if let Some(ctx) = REPAINT.get() {
                        ctx.request_repaint();
                    }
                    return 1;
                }
            }
        }
    }
    // SAFETY: default handling of a message for our own window.
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

/// Hidden window of class `ClaudeUsageQuickPopup` that receives later launches' text.
fn create_stub_window() -> bool {
    // SAFETY: registers a window class and creates an invisible window owned by this thread (winit pumps it).
    unsafe {
        let class = win::wide(win::QUICK_CLASS);
        let hinstance = GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(stub_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
        };
        if RegisterClassW(&wc) == 0 {
            return false;
        }
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            win::wide("Kane's Tool Box (quick)").as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        );
        !hwnd.is_null()
    }
}

/// Popup rectangle (physical pixels) for a text tool: horizontally centred, upper third of the work area.
fn text_popup_rect(area: [i32; 4], scale: f64) -> [i32; 4] {
    let (w, h) = ((POPUP_W * scale) as i32, (POPUP_H * scale) as i32);
    [area[0] + (area[2] - w).max(0) / 2, area[1] + (area[3] - h).max(0) / 3, w, h]
}

/// Run the native quick popup until it closes.
pub fn run(paths: Paths, tool: String, text: String) {
    let Some(tool) = Tool::parse(&tool) else { return };
    let payload = serde_json::to_vec(&[tool_name(tool), text.as_str()]).unwrap_or_default();
    if let Some(existing) = win::find_existing(win::QUICK_CLASS) {
        // A popup is already open: give it this request instead of starting another.
        let _ = win::send_quick(existing, &payload);
        return;
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let core = Core::new(paths, cu_core::paths::home_dir(), exe.with_file_name("claude-usage.exe"), false);
    let log_paths = core.paths.clone();
    // Cold OCR: pick the region first, before any window exists. Esc: no popup at all.
    let capture = if tool == Tool::Ocr {
        match region::capture() {
            Ok(None) => return,
            Ok(Some(c)) => Some((Ok(c.image), Some(c.bounds))),
            Err(e) => Some((Err(e), None)),
        }
    } else {
        None
    };
    create_stub_window();
    let scale = win::system_scale();
    let bounds = capture.as_ref().and_then(|(_, b)| *b);
    let rect = match bounds {
        Some(b) => geom::capture_popup(b, win::capture_work_area(b, 0), scale),
        None => text_popup_rect(win::work_area(0), scale),
    };
    let viewport = egui::ViewportBuilder::default()
        .with_title("Kane's Tool Box")
        .with_decorations(false)
        .with_taskbar(false)
        .with_inner_size([POPUP_W as f32, POPUP_H as f32])
        .with_min_inner_size([240.0, 160.0])
        .with_position([(f64::from(rect[0]) / scale) as f32, (f64::from(rect[1]) / scale) as f32]);
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    let mut core = Some(core);
    let mut capture = capture;
    let result = eframe::run_native(
        "claude-usage-quick",
        options,
        Box::new(move |cc| {
            let core = core.take().ok_or("core already taken")?;
            fonts::install(&cc.egui_ctx);
            let hwnd = match cc.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
                _ => 0,
            };
            let topmost = tool != Tool::Ocr || cu_core::config::ocr_popup_always_on_top(&core.cfg());
            let mut app = QuickApp::new(core, hwnd);
            app.theme.apply(&cc.egui_ctx);
            let _ = REPAINT.set(cc.egui_ctx.clone());
            if hwnd != 0 {
                match bounds {
                    Some(b) => crate::anchor_capture(hwnd, b),
                    None => {
                        let scale = win::window_scale(hwnd);
                        win::place(hwnd, text_popup_rect(win::work_area(hwnd), scale));
                    }
                }
                win::set_topmost(hwnd, topmost);
            }
            match capture.take() {
                Some((image, _)) => app.open_capture(image),
                None => app.open(tool, &text),
            }
            Ok(Box::new(app))
        }),
    );
    if let Err(e) = result {
        cu_core::log::log(&log_paths, &format!("native quick popup: {e}"));
    }
}

fn tool_name(tool: Tool) -> &'static str {
    match tool {
        Tool::Grammar => "grammar",
        Tool::Translation => "translation",
        Tool::Ocr => "ocr",
    }
}

#[cfg(test)]
pub fn push_inbox(tool: &str, text: &str) {
    INBOX.lock().unwrap().push((tool.to_owned(), text.to_owned()));
}
