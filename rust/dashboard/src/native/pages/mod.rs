//! Page registry. To add a page: create `pages/<name>.rs` implementing [`Page`], declare it with a `mod` line
//! here and add ONE `Box::new(...)` line to [`registry`] (replacing the placeholder with the same `id`).

use super::controller::Controller;
use super::term_state::TermState;
use super::theme::Theme;
use serde_json::{Map, Value};
use std::time::{Duration, Instant};

mod cleaner;
mod disk;
mod live;
mod overview;
mod placeholder;
mod terminal;
mod workspace;

/// Toast lifetime.
const TOAST_TTL: Duration = Duration::from_millis(3200);

#[derive(Default)]
pub struct Toasts {
    items: Vec<(String, Instant)>,
}

impl Toasts {
    pub fn push(&mut self, text: impl Into<String>) {
        self.items.push((text.into(), Instant::now()));
    }

    /// Drop expired toasts; returns the live ones (newest last).
    pub fn live(&mut self) -> Vec<&str> {
        self.items.retain(|(_, at)| at.elapsed() < TOAST_TTL);
        self.items.iter().map(|(t, _)| t.as_str()).collect()
    }
}

/// What a page gets besides its `Ui`.
pub struct PageCx<'a> {
    pub ctx: &'a egui::Context,
    pub theme: &'a Theme,
    /// Backend: `controller.call("method", &[args])` is the same dispatcher as the WebView JSON bridge.
    pub controller: &'a mut Controller,
    /// Terminal sessions and pane layout shared by Workspace (opens panes) and Terminal (draws them).
    pub term: &'a mut TermState,
    pub(super) navigate_to: &'a mut Option<String>,
    pub(super) toasts: &'a mut Toasts,
}

// Public surface for pages that are added later; not every method has a caller yet.
#[allow(dead_code)]
impl PageCx<'_> {
    /// Saved configuration (`config.json` as of the last 2 s snapshot or the last [`Self::save_config`]).
    pub fn config(&self) -> &Map<String, Value> {
        self.controller.config()
    }

    /// Latest `state()` snapshot (`cfg`, `cache`, `shortcuts`, `usage_hooks`, `version`, `interval`).
    pub fn state(&self) -> std::sync::Arc<Value> {
        self.controller.state()
    }

    /// Merge `patch` into the config file; the snapshot is refreshed immediately.
    pub fn save_config(&mut self, patch: Value) -> bool {
        self.controller.save_config(patch)
    }

    /// Switch to the page with this `id` after the current frame (unknown ids are ignored).
    pub fn navigate(&mut self, id: &str) {
        *self.navigate_to = Some(id.to_owned());
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.toasts.push(text);
        self.ctx.request_repaint();
    }

    pub fn request_repaint(&self) {
        self.ctx.request_repaint();
    }

    pub fn request_repaint_after(&self, after: Duration) {
        self.ctx.request_repaint_after(after);
    }
}

pub trait Page {
    /// Stable id (also what [`PageCx::navigate`] takes).
    fn id(&self) -> &'static str;
    fn title(&self) -> &str;
    /// A phosphor glyph, e.g. `egui_phosphor::regular::SQUARES_FOUR`.
    fn icon(&self) -> &'static str;
    /// `false`: the page gets the whole content rect and manages its own scrolling (Terminal, Workspace).
    fn scrolls(&self) -> bool {
        true
    }
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PageCx);
    /// The page was deselected, or the window is hiding/closing: release anything held for the page (Live stops capture).
    fn on_leave(&mut self, _cx: &mut PageCx) {}
    /// Window shown (`true`) or hidden/minimized (`false`) while this page is the selected one. Runs even when no frame is drawn.
    fn on_visibility(&mut self, _visible: bool, _cx: &mut PageCx) {}
}

/// Sidebar order. One line per page.
pub fn registry() -> Vec<Box<dyn Page>> {
    use egui_phosphor::regular as ph;
    use placeholder::Placeholder;
    vec![
        Box::new(overview::Overview),
        Box::new(workspace::Workspace::default()),
        Box::new(terminal::Terminal::default()),
        Box::new(Placeholder::new("usage", "Claude Usage", ph::CHART_LINE_UP)),
        Box::new(Placeholder::new("grammar", "Grammar", ph::TEXT_AA).with_text_edit()),
        Box::new(Placeholder::new("translation", "Translation", ph::TRANSLATE)),
        Box::new(Placeholder::new("ocr", "OCR", ph::SCAN)),
        Box::new(live::Live::new()),
        Box::new(cleaner::Cleaner::default()),
        Box::new(Placeholder::new("localai", "Local AI", ph::CPU)),
        Box::new(Placeholder::new("settings", "Cài đặt", ph::GEAR_SIX)),
    ]
}
