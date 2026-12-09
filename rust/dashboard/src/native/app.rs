//! `NativeApp`: the egui dashboard shell (title bar, navigation, page area, toasts).

use super::controller::Controller;
use super::pages::{self, Page, PageCx, Toasts};
use super::term_state::TermState;
use super::theme::{self, Accent, Theme};
use super::{instance, nav, titlebar};
use egui::{Align2, RichText};

pub struct NativeApp {
    /// Close request hides the window instead of exiting. Forced on while terminal sessions are alive.
    pub hide_on_close: bool,
    term: TermState,
    controller: Controller,
    theme: Theme,
    pages: Vec<Box<dyn Page>>,
    current: usize,
    /// Page whose lease hooks ([`Page::on_leave`], [`Page::on_visibility`]) are armed.
    active: usize,
    toasts: Toasts,
    navigate_to: Option<String>,
    nav_collapsed: bool,
}

/// Config key for the sidebar's collapsed state.
const NAV_COLLAPSED_KEY: &str = "dashboard_nav_collapsed";

impl NativeApp {
    pub fn new(mut controller: Controller) -> Self {
        controller.refresh();
        let accent = Accent::from_config(controller.config());
        let nav_collapsed = controller.config().get(NAV_COLLAPSED_KEY).and_then(serde_json::Value::as_bool).unwrap_or(false);
        NativeApp {
            hide_on_close: false,
            term: TermState::new(),
            controller,
            theme: Theme::new(accent),
            pages: pages::registry(),
            current: 0,
            active: 0,
            toasts: Toasts::default(),
            navigate_to: None,
            nav_collapsed,
        }
    }

    #[cfg(test)]
    pub fn controller_for_test(&mut self) -> &mut Controller {
        &mut self.controller
    }

    #[cfg(test)]
    pub fn sync_for_test(&mut self, ctx: &egui::Context) {
        self.sync_pages(ctx);
    }

    #[cfg(test)]
    pub fn term_mut(&mut self) -> &mut TermState {
        &mut self.term
    }

    /// Close hides the window while terminals run (they survive), unless the user chose "Thoát hẳn".
    pub fn hides_on_close(&self) -> bool {
        !self.term.quit && (self.hide_on_close || self.term.alive_count() > 0)
    }

    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    #[cfg(test)]
    pub fn current_id(&self) -> &'static str {
        self.pages[self.current].id()
    }

    #[cfg(test)]
    pub fn page_title(&self, id: &str) -> String {
        self.pages.iter().find(|p| p.id() == id).map_or_else(String::new, |p| p.title().to_owned())
    }

    #[cfg(test)]
    pub fn page_ids(&self) -> Vec<&'static str> {
        self.pages.iter().map(|p| p.id()).collect()
    }

    /// Switch page by id; `false` for an unknown id.
    pub fn select(&mut self, id: &str) -> bool {
        match self.pages.iter().position(|p| p.id() == id) {
            Some(i) => {
                self.current = i;
                true
            }
            None => false,
        }
    }

    /// Apply and persist (under `dashboard_accent`, shared with the WebView UI) a new accent.
    pub fn set_accent(&mut self, ctx: &egui::Context, accent: Accent) {
        self.theme = Theme::new(accent);
        self.theme.apply(ctx);
        if !self.controller.save_config(serde_json::json!({ theme::ACCENT_KEY: accent.key() })) {
            self.toasts.push("Không lưu được màu giao diện");
        }
    }

    /// Page-lease hooks that must run even when no frame is drawn: deselected page, hidden or minimized window.
    fn sync_pages(&mut self, ctx: &egui::Context) {
        let visible = self.controller.window_visible();
        let NativeApp { pages, controller, toasts, navigate_to, current, active, term, theme, .. } = self;
        let mut cx = PageCx { ctx, theme, controller, term, navigate_to, toasts };
        if *active != *current {
            pages[*active].on_leave(&mut cx);
            *active = *current;
        }
        pages[*current].on_visibility(visible, &mut cx);
    }

    /// Closing or hiding the window: the selected page releases its lease (Live stops capture); a real close also
    /// reaps the Live helper and installer.
    pub(super) fn leave_for_close(&mut self, ctx: &egui::Context, exiting: bool) {
        let NativeApp { pages, controller, toasts, navigate_to, current, term, theme, .. } = self;
        let mut cx = PageCx { ctx, theme, controller, term, navigate_to, toasts };
        pages[*current].on_leave(&mut cx);
        if exiting {
            controller.shutdown_live();
        }
    }

    fn request_close(&mut self, ctx: &egui::Context) {
        self.leave_for_close(ctx, !self.hides_on_close());
        if self.hides_on_close() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Everything the shell draws. Used by `eframe::App::ui` and by the tests.
    pub fn show(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.controller.tick();
        if self.controller.pump_live() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        self.sync_pages(&ctx);
        self.term.bind_ctx(&ctx);
        ctx.request_repaint_after(super::controller::SNAPSHOT_MAX_AGE);

        let (maximized, close_requested) = ctx.input(|i| (i.viewport().maximized.unwrap_or(false), i.viewport().close_requested()));
        if close_requested {
            self.leave_for_close(&ctx, !self.hides_on_close());
        }
        if close_requested && self.hides_on_close() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }

        let state = self.controller.state();
        let accounts = state["cache"]["profiles"].as_object().map_or(0, |p| p.len());
        let subtitle = if accounts > 0 { format!(" · {accounts} accounts") } else { String::new() };
        let accent = self.theme.accent_kind;
        let theme = self.theme;

        let mut bar = titlebar::Out::default();
        egui::Panel::top("titlebar")
            .exact_size(titlebar::HEIGHT)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(theme::BG).stroke(egui::Stroke::new(1.0, theme::LINE)))
            .show(ui, |ui| {
                bar = titlebar::show(ui, &theme, accent, &subtitle, maximized);
            });
        if bar.close {
            self.request_close(&ctx);
        }
        if let Some(a) = bar.accent {
            self.set_accent(&ctx, a);
        }

        egui::Panel::bottom("footer")
            .exact_size(26.0)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(theme::BG).stroke(egui::Stroke::new(1.0, theme::LINE)).inner_margin(egui::Margin::symmetric(14, 4)))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    let dim = |s: String| RichText::new(s).small().color(theme::DIM);
                    ui.label(dim(format!("Version {}", state["version"].as_str().unwrap_or(""))));
                    if let Some(ts) = state["cache"]["ts"].as_f64() {
                        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
                        let interval = state["interval"].as_i64().unwrap_or(0);
                        ui.label(dim(format!("cập nhật {}s trước · mỗi {}s", (now - ts).max(0.0).round() as i64, interval)));
                    }
                });
            });

        let mut nav_out = nav::Out::default();
        let collapsed = self.nav_collapsed;
        egui::Panel::left("nav")
            .exact_size(if collapsed { nav::WIDTH_COLLAPSED } else { nav::WIDTH })
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(theme::BG).stroke(egui::Stroke::new(1.0, theme::LINE)))
            .show(ui, |ui| {
                nav_out = nav::show(ui, &theme, &self.pages, self.current, collapsed);
            });
        if let Some(i) = nav_out.clicked {
            self.current = i;
            self.sync_pages(&ctx);
        }
        if nav_out.toggle_collapse {
            self.nav_collapsed = !self.nav_collapsed;
            self.controller.save_config(serde_json::json!({ NAV_COLLAPSED_KEY: self.nav_collapsed }));
        }

        let NativeApp { pages, controller, toasts, navigate_to, current, term, .. } = self;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG).inner_margin(egui::Margin::symmetric(18, 14))).show(ui, |ui| {
            let mut cx = PageCx { ctx: &ctx, theme: &theme, controller, term, navigate_to, toasts };
            let page = &mut pages[*current];
            if page.scrolls() {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| page.ui(ui, &mut cx));
            } else {
                page.ui(ui, &mut cx);
            }
        });
        if self.term.quit {
            self.term.kill_all();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if let Some(id) = self.navigate_to.take() {
            self.select(&id);
            self.sync_pages(&ctx);
        }

        titlebar::frame_and_resize(&ctx, maximized);
        self.draw_toasts(&ctx);
    }

    fn draw_toasts(&mut self, ctx: &egui::Context) {
        let live: Vec<String> = self.toasts.live().into_iter().map(str::to_owned).collect();
        if live.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::unique("toasts"))
            .order(egui::Order::Tooltip)
            .anchor(Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -40.0))
            .interactable(false)
            .show(ctx, |ui| {
                for text in &live {
                    egui::Frame::new()
                        .fill(theme::PANEL)
                        .stroke(egui::Stroke::new(1.0, self.theme.accent))
                        .corner_radius(4.0)
                        .inner_margin(egui::Margin::symmetric(12, 6))
                        .show(ui, |ui| {
                            ui.label(RichText::new(text).color(self.theme.accent));
                        });
                }
            });
        ctx.request_repaint_after(std::time::Duration::from_millis(400));
    }
}

impl eframe::App for NativeApp {
    /// Runs even while the window is hidden: handle "show me" requests from a second launch.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if instance::take_live_request() {
            self.select("live");
        }
        if self.controller.pump_live() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        self.sync_pages(ctx);
        if instance::take_show_request() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::BG.to_normalized_gamma_f32()
    }
}
