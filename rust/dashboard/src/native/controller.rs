//! Backend handle for native pages: the same `App::call` dispatcher the JSON bridge uses (without any WebView),
//! plus a cached snapshot of `state()` so pages never hit the disk every frame.

use crate::api::Core;
use crate::window_ops::WindowOps;
use crate::{win, App, Geo};
use serde_json::{json, Map, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How old the cached snapshot may get before [`Controller::tick`] re-reads it.
pub const SNAPSHOT_MAX_AGE: Duration = Duration::from_secs(2);

/// [`WindowOps`] for the egui window (plain Win32 on its HWND; `hwnd == 0` in tests).
pub struct NativeWindow {
    pub hwnd: isize,
}

impl WindowOps for NativeWindow {
    fn hwnd(&self) -> isize {
        self.hwnd
    }

    fn set_topmost(&self, on: bool) {
        if self.hwnd != 0 {
            win::set_topmost(self.hwnd, on);
        }
    }

    fn minimize(&self) {
        if self.hwnd != 0 {
            // SAFETY: plain call on our own window.
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::ShowWindowAsync(
                    self.hwnd as _,
                    windows_sys::Win32::UI::WindowsAndMessaging::SW_MINIMIZE,
                );
            }
        }
    }

    fn scale_factor(&self) -> f64 {
        if self.hwnd == 0 { 1.0 } else { win::window_scale(self.hwnd) }
    }
}

pub struct Controller {
    app: App,
    #[allow(dead_code)] // read by `call`
    window: NativeWindow,
    snapshot: Arc<Value>,
    taken: Option<Instant>,
    #[cfg(test)]
    visible_override: Option<bool>,
}

impl Controller {
    pub fn new(core: Core, window: NativeWindow) -> Self {
        let app = App {
            hwnd: window.hwnd(),
            core,
            quick_mode: false,
            anchored: false,
            geo: Geo { user_sized: false, maximized: false, normal: None, persist_at: None },
            ready: true,
            live: crate::live::Live::default(),
            model_setup: crate::model_setup::ModelSetup::default(),
            qc: crate::quick_check::View::default(),
            live_page: None,
            live_heartbeat: None,
            live_pending: false,
            quick_pending: None,
            #[cfg(any(debug_assertions, feature = "e2e"))]
            e2e_out: None,
        };
        Controller {
            app,
            window,
            snapshot: Arc::new(Value::Null),
            taken: None,
            #[cfg(test)]
            visible_override: None,
        }
    }

    /// Native window handle (0 in tests).
    pub fn hwnd(&self) -> isize {
        self.window.hwnd
    }

    #[allow(dead_code)] // for pages that need direct `Core` access
    pub fn core(&self) -> &Core {
        &self.app.core
    }

    /// The JSON-bridge dispatcher (`state`, `save`, `cleaner_scan`, `local_ai_settings`, ...), unchanged.
    /// `hide` is refused: closing/hiding is the shell's decision, not a page's.
    #[allow(dead_code)] // for pages added later
    pub fn call(&mut self, method: &str, args: &[Value]) -> Result<Value, String> {
        if method == "hide" {
            return Err("hide is owned by the shell".into());
        }
        self.app.call(&self.window, method, args)
    }

    /// Re-read `state()` when the snapshot is older than [`SNAPSHOT_MAX_AGE`]. Cheap to call every frame.
    pub fn tick(&mut self) {
        if self.taken.is_none_or(|t| t.elapsed() >= SNAPSHOT_MAX_AGE) {
            self.refresh();
        }
    }

    pub fn refresh(&mut self) {
        self.snapshot = Arc::new(self.app.core.state());
        self.taken = Some(Instant::now());
    }

    /// Latest `state()`: `cfg`, `cache`, `shortcuts`, `usage_hooks`, `version`, ... (as the WebView `apply(s)` gets it).
    pub fn state(&self) -> Arc<Value> {
        Arc::clone(&self.snapshot)
    }

    /// Saved configuration as of the last snapshot (empty before the first [`Self::tick`]).
    pub fn config(&self) -> &Map<String, Value> {
        static EMPTY: std::sync::OnceLock<Map<String, Value>> = std::sync::OnceLock::new();
        self.snapshot["cfg"].as_object().unwrap_or_else(|| EMPTY.get_or_init(Map::new))
    }

    /// Merge `patch` into the saved config (same as the bridge's `save`). `false` when it could not be written.
    pub fn save_config(&mut self, patch: Value) -> bool {
        let ok = self.app.core.save(&patch) == json!(true);
        self.refresh();
        ok
    }

    /// The dashboard window is shown and not minimized (what the Live lease requires). Tests have no HWND.
    pub fn window_visible(&self) -> bool {
        #[cfg(test)]
        if let Some(v) = self.visible_override {
            return v;
        }
        self.window.hwnd == 0 || win::visible_live_window(self.window.hwnd)
    }

    /// What the WebView event loop does on every pass for Live: lease check, helper messages, installer progress.
    /// Returns `true` while a helper worker runs (the caller keeps waking up to drain it).
    pub fn pump_live(&mut self) -> bool {
        let now = Instant::now();
        self.app.check_live_lease(now);
        self.app.live.tick(now);
        self.app.model_setup.state();
        self.app.live.active_worker()
    }

    /// Reap the helper and the installer (process is closing).
    pub fn shutdown_live(&mut self) {
        self.app.live.close();
        self.app.model_setup.view_lost();
    }

    #[cfg(test)]
    pub fn set_visible_for_test(&mut self, visible: bool) {
        self.visible_override = Some(visible);
    }

    #[cfg(test)]
    pub fn live_page_token(&self) -> Option<String> {
        self.app.live_page.clone()
    }
}
