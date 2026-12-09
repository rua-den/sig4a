//! Native egui/eframe dashboard (`claude-usage-dashboard --native`). The default path (no flag) is still the
//! WebView2 UI; the two never share a process (tao and winit cannot both own the event loop).
//!
//! Renderer: eframe glow (OpenGL via glutin). The wgpu backend was tried first but wgpu-hal 30.0.2 (DX12) fails to
//! compile against the only published gpu-allocator (0.28 on `windows` 0.61 vs wgpu-hal on 0.62); Vulkan-only wgpu
//! would need a GPU Vulkan driver, so glow it is. No accesskit/x11/wayland in the shipped binary.

mod app;
mod controller;
mod fonts;
mod instance;
mod nav;
mod ocr_tool;
mod pages;
mod quick;
mod term_state;
mod text_tool;
mod theme;
mod titlebar;
mod tools;
mod workspace_data;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tool_tests;

pub use app::NativeApp;
pub use controller::{Controller, NativeWindow};
pub use instance::activate_existing;
pub use quick::run as run_quick;

use crate::api::Core;
use crate::geom::{self, MIN_H, MIN_W};
use crate::win;
use cu_core::paths::Paths;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

fn hwnd_of(cc: &eframe::CreationContext<'_>) -> isize {
    match cc.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

fn options(core: &Core) -> eframe::NativeOptions {
    let scale = win::system_scale();
    let n_profiles = core.cfg().get("profiles").and_then(|v| v.as_array()).map_or(0, Vec::len);
    let width = geom::initial_width(n_profiles, f64::from(win::screen().0) / scale);
    // IME: egui-winit calls `Window::set_ime_allowed(true)` itself whenever a TextEdit has focus, so no builder
    // switch is needed for Telex/VNI composition.
    let viewport = egui::ViewportBuilder::default()
        .with_title(titlebar::TITLE)
        .with_decorations(false)
        .with_inner_size([width as f32, 640.0])
        .with_min_inner_size([(f64::from(MIN_W) / scale) as f32, (f64::from(MIN_H) / scale) as f32]);
    eframe::NativeOptions { viewport, ..Default::default() }
}

/// Run the native dashboard until its window closes.
pub fn run(paths: Paths) {
    let open_live = std::env::args().skip(1).any(|a| a == "--live-translate");
    // Same hand-off as the WebView dashboard: an open dashboard is focused instead of starting another.
    if let Some(existing) = win::find_existing(win::CLASS) {
        if !instance::activate_existing(existing, open_live) {
            win::focus(existing);
        }
        return;
    }
    let guard = instance::claim();
    if guard.is_none() && instance::wait_and_activate(open_live) {
        return;
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let core = Core::new(
        paths,
        cu_core::paths::home_dir(),
        exe.with_file_name("claude-usage.exe"),
        !cfg!(debug_assertions) && std::env::var_os("CU_NO_AUTOSTART").is_none(),
    );
    let log_paths = core.paths.clone();
    let options = options(&core);
    instance::create_stub_window();
    let mut core = Some(core);
    let result = eframe::run_native(
        "claude-usage-dashboard",
        options,
        Box::new(move |cc| {
            let core = core.take().ok_or("core already taken")?;
            fonts::install(&cc.egui_ctx);
            let hwnd = hwnd_of(cc);
            let mut app = NativeApp::new(Controller::new(core, NativeWindow { hwnd }));
            app.theme().apply(&cc.egui_ctx);
            // Manual test hook for the hide-on-close path (alive terminals force it on anyway).
            app.hide_on_close = std::env::var_os("CU_NATIVE_HIDE_ON_CLOSE").is_some();
            if open_live {
                app.select("live");
            }
            instance::attach(hwnd, cc.egui_ctx.clone());
            Ok(Box::new(app))
        }),
    );
    let _owner = guard; // mutex held until here
    if let Err(e) = result {
        cu_core::log::log(&log_paths, &format!("native dashboard: {e}"));
        win::message_box(&format!("Không mở được giao diện native: {e}"));
        std::process::exit(1);
    }
}
