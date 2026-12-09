//! Headless page harness for the Settings / Local AI tests: a temp data dir, a real `Controller` on it (no tray,
//! no network) and the page drawn the way `NativeApp` draws it.

use crate::api::Core;
use crate::native::controller::{Controller, NativeWindow};
use crate::native::pages::{Page, PageCx, Toasts};
use crate::native::term_state::TermState;
use crate::native::theme::{Accent, Theme};
use cu_core::paths::Paths;
use egui_kittest::Harness;
use serde_json::Value;

pub struct Fx<P: Page> {
    pub page: P,
    pub controller: Controller,
    pub dir: tempfile::TempDir,
    term: TermState,
    nav: Option<String>,
    toasts: Toasts,
}

impl<P: Page + 'static> Fx<P> {
    /// `config` is merged into the temp `config.json` before the page first looks at it.
    pub fn new(page: P, config: Value) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::new(Paths::with_root(dir.path()), dir.path().to_path_buf(), dir.path().join("claude-usage.exe"), false);
        let mut controller = Controller::new(core, NativeWindow { hwnd: 0 });
        if !config.is_null() {
            assert!(controller.save_config(config));
        }
        controller.refresh();
        Fx { page, controller, dir, term: TermState::new(), nav: None, toasts: Toasts::default() }
    }

    pub fn harness(self) -> Harness<'static, Self> {
        Harness::builder().with_size(egui::vec2(1000.0, 2400.0)).with_context_setup(crate::native::fonts::install).build_ui_state(
            |ui, fx: &mut Fx<P>| {
                Theme::new(Accent::Orange).apply(ui.ctx());
                fx.show(ui);
            },
            self,
        )
    }

    fn show(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.controller.tick();
        let theme = Theme::new(Accent::Orange);
        let Fx { page, controller, term, nav, toasts, .. } = self;
        let mut cx = PageCx { ctx: &ctx, theme: &theme, controller, term, navigate_to: nav, toasts };
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| page.ui(ui, &mut cx));
    }

    /// Config as the file holds it now.
    pub fn saved(&self) -> serde_json::Map<String, Value> {
        self.controller.core().cfg()
    }

    pub fn toasts(&mut self) -> Vec<String> {
        self.toasts.live().into_iter().map(str::to_owned).collect()
    }

    pub fn navigated(&self) -> Option<&str> {
        self.nav.as_deref()
    }
}
