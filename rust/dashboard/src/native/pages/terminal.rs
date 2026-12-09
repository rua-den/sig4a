//! Terminal page: toolbar (new terminal, layout presets, split, saved layouts, "Thoát hẳn") and the pane grid.
//! The sessions and the layout tree live in `PageCx::term` (see `term_state.rs`).

use super::{Page, PageCx};
use crate::native::term_state::{self as ts, Dir, Node, PaneId, PaneSpec, SavedLayout};
use crate::native::theme;
use cu_term::{SessionState, TerminalView};
use egui::{Align2, Color32, FontId, Id, Rect, RichText, Sense, Stroke, Ui, Vec2};
use egui_phosphor::regular as ph;

const HEADER_H: f32 = 24.0;
const SPLIT_W: f32 = 6.0;
const MIN_PANE: f32 = 60.0;

#[derive(Default)]
pub struct Terminal {
    layout_name: String,
    confirm_quit: bool,
    pending_restore: Option<SavedLayout>,
}

enum Action {
    Close(PaneId),
    Restart(PaneId),
    Stop(PaneId),
    Maximize(PaneId),
    Focus(PaneId),
    /// Run the saved command of a restored pane.
    Run(PaneId),
    /// Open an interactive shell in a pane that holds a saved command (or is empty).
    Shell(PaneId),
    OpenUrl(String),
}

impl Page for Terminal {
    fn id(&self) -> &'static str {
        "terminal"
    }

    fn title(&self) -> &str {
        "Terminal"
    }

    fn icon(&self) -> &'static str {
        ph::TERMINAL_WINDOW
    }

    fn scrolls(&self) -> bool {
        false
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PageCx) {
        self.shortcuts(ui, cx);
        self.toolbar(ui, cx);
        ui.add_space(6.0);
        let rect = ui.available_rect_before_wrap();
        let actions = self.grid(ui, cx, rect);
        for a in actions {
            apply(a, cx);
        }
        self.modals(ui.ctx(), cx);
    }
}

fn apply(a: Action, cx: &mut PageCx) {
    let report = |cx: &mut PageCx, r: Result<(), String>| {
        if let Err(e) = r {
            cx.toast(format!("Không mở được terminal: {e}"));
        }
    };
    match a {
        Action::Close(id) => cx.term.close_pane(id),
        Action::Restart(id) => {
            let r = cx.term.restart(id);
            report(cx, r);
        }
        Action::Stop(id) => cx.term.stop(id),
        Action::Maximize(id) => {
            cx.term.maximized = if cx.term.maximized == Some(id) { None } else { Some(id) };
            cx.term.focus_keep_max(id);
        }
        Action::Focus(id) => cx.term.focused = Some(id),
        Action::Run(id) => {
            let spec = cx.term.pane(id).and_then(|p| p.spec.clone());
            if let Some(spec) = spec {
                let r = cx.term.open_in(id, spec);
                report(cx, r);
            }
        }
        Action::Shell(id) => {
            let mut spec = cx.term.pane(id).and_then(|p| p.spec.clone()).unwrap_or_else(PaneSpec::shell_only);
            spec.line = None;
            spec.key = None;
            let r = cx.term.open_in(id, spec);
            report(cx, r);
        }
        Action::OpenUrl(url) => cx.ctx.open_url(egui::OpenUrl::new_tab(url)),
    }
}

impl Terminal {
    fn shortcuts(&mut self, ui: &mut Ui, cx: &mut PageCx) {
        use egui::{Key, Modifiers};
        let cs = Modifiers::CTRL | Modifiers::SHIFT;
        let (new, close, max, left, right, up, down) = ui.ctx().input_mut(|i| {
            (
                i.consume_key(cs, Key::T),
                i.consume_key(cs, Key::W),
                i.consume_key(cs, Key::Enter),
                i.consume_key(Modifiers::ALT, Key::ArrowLeft),
                i.consume_key(Modifiers::ALT, Key::ArrowRight),
                i.consume_key(Modifiers::ALT, Key::ArrowUp),
                i.consume_key(Modifiers::ALT, Key::ArrowDown),
            )
        });
        if new {
            self.new_terminal(cx, None);
        }
        if close {
            if let Some(f) = cx.term.focused {
                cx.term.close_pane(f);
            }
        }
        if max {
            if let Some(f) = cx.term.focused {
                apply(Action::Maximize(f), cx);
            }
        }
        for (hit, dx, dy) in [(left, -1, 0), (right, 1, 0), (up, 0, -1), (down, 0, 1)] {
            if hit {
                if let Some(n) = cx.term.focused.and_then(|f| cx.term.neighbor(f, dx, dy)) {
                    cx.term.focused = Some(n);
                    cx.term.want_focus = Some(n);
                }
            }
        }
    }

    fn new_terminal(&mut self, cx: &mut PageCx, shell: Option<cu_term::ShellKind>) {
        if let Err(e) = cx.term.open(PaneSpec { shell, ..PaneSpec::shell_only() }) {
            cx.toast(format!("Không mở được terminal: {e}"));
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, cx: &mut PageCx) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.spacing_mut().button_padding = Vec2::new(8.0, 4.0);
            if ui.button(format!("{} Terminal mới", ph::PLUS)).on_hover_text("Ctrl+Shift+T").clicked() {
                self.new_terminal(cx, None);
            }
            ui.menu_button(ph::CARET_DOWN, |ui| {
                for shell in cx.term.shells.clone() {
                    if ui.button(shell.kind.label()).clicked() {
                        self.new_terminal(cx, Some(shell.kind));
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text("Chọn shell");
            ui.separator();
            for preset in ts::PRESETS {
                let label = ts::preset_label(preset);
                if ui.button(&label).on_hover_text(format!("Bố cục {} hàng x {} cột", preset.0, preset.1)).clicked() {
                    cx.term.apply_preset(preset.0, preset.1);
                }
            }
            ui.separator();
            if ui.button(ph::SQUARE_SPLIT_HORIZONTAL).on_hover_text("Chia phải").clicked() {
                cx.term.split_focused(Dir::Horizontal);
            }
            if ui.button(ph::SQUARE_SPLIT_VERTICAL).on_hover_text("Chia xuống").clicked() {
                cx.term.split_focused(Dir::Vertical);
            }
            ui.separator();
            self.layouts_menu(ui, cx);
            ui.separator();
            let alive = cx.term.alive_count();
            let tip = if alive > 0 { format!("{alive} terminal đang chạy. Đóng hết và thoát") } else { "Thoát Tool Box".to_owned() };
            if ui.button(RichText::new(format!("{}  Thoát hẳn", ph::POWER)).color(theme::BAD)).on_hover_text(tip).clicked() {
                if alive > 0 {
                    self.confirm_quit = true;
                } else {
                    cx.term.quit = true;
                }
            }
        });
    }

    fn layouts_menu(&mut self, ui: &mut Ui, cx: &mut PageCx) {
        let saved = ts::parse_layouts(cx.config());
        ui.menu_button(format!("{}  Layout", ph::FLOPPY_DISK), |ui| {
            ui.set_min_width(220.0);
            ui.label(RichText::new("Lưu layout hiện tại").small().color(theme::DIM));
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.layout_name).hint_text("Tên layout").desired_width(130.0));
                let can = !self.layout_name.trim().is_empty();
                if ui.add_enabled(can, egui::Button::new("Lưu")).clicked() {
                    let layout = cx.term.snapshot_layout(&self.layout_name);
                    let mut all: Vec<SavedLayout> = saved.iter().filter(|l| l.name != layout.name).cloned().collect();
                    all.push(layout);
                    if !cx.save_config(serde_json::json!({ ts::LAYOUTS_KEY: all })) {
                        cx.toast("Không lưu được layout");
                    }
                    self.layout_name.clear();
                    ui.close();
                }
            });
            if !saved.is_empty() {
                ui.separator();
                ui.label(RichText::new("Layout đã lưu (lệnh chỉ chạy khi bấm)").small().color(theme::DIM));
            }
            for l in &saved {
                ui.horizontal(|ui| {
                    if ui.button(&l.name).clicked() {
                        if cx.term.alive_count() > 0 {
                            self.pending_restore = Some(l.clone());
                        } else {
                            restore(cx, l);
                        }
                        ui.close();
                    }
                    if ui.button(ph::TRASH).on_hover_text("Xoá layout").clicked() {
                        let rest: Vec<&SavedLayout> = saved.iter().filter(|o| o.name != l.name).collect();
                        cx.save_config(serde_json::json!({ ts::LAYOUTS_KEY: rest }));
                        ui.close();
                    }
                });
            }
        })
        .response
        .on_hover_text("Lưu / mở layout");
    }

    fn modals(&mut self, ctx: &egui::Context, cx: &mut PageCx) {
        if self.confirm_quit {
            let n = cx.term.alive_count();
            let mut close = false;
            let resp = egui::Modal::new(Id::unique("confirm_quit")).show(ctx, |ui| {
                ui.set_width(340.0);
                ui.heading("Thoát hẳn?");
                ui.label(format!("Còn {n} terminal đang chạy. Thoát sẽ đóng hết chúng."));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(RichText::new("Thoát và đóng hết").color(theme::BAD)).clicked() {
                        cx.term.quit = true;
                        close = true;
                    }
                    if ui.button("Huỷ").clicked() {
                        close = true;
                    }
                });
            });
            if close || resp.should_close() {
                self.confirm_quit = false;
            }
        }
        if let Some(layout) = self.pending_restore.clone() {
            let n = cx.term.alive_count();
            let mut close = false;
            let resp = egui::Modal::new(Id::unique("confirm_restore")).show(ctx, |ui| {
                ui.set_width(340.0);
                ui.heading(format!("Mở layout \"{}\"?", layout.name));
                ui.label(format!("{n} terminal đang chạy sẽ bị đóng."));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Mở layout").clicked() {
                        restore(cx, &layout);
                        close = true;
                    }
                    if ui.button("Huỷ").clicked() {
                        close = true;
                    }
                });
            });
            if close || resp.should_close() {
                self.pending_restore = None;
            }
        }
    }

    fn grid(&mut self, ui: &mut Ui, cx: &mut PageCx, rect: Rect) -> Vec<Action> {
        let mut actions = Vec::new();
        ui.allocate_rect(rect, Sense::hover());
        let mut root = std::mem::replace(&mut cx.term.root, Node::Leaf(0));
        let mut rects = Vec::new();
        if let Some(max) = cx.term.maximized.filter(|m| root.leaves().contains(m)) {
            rects.push((max, rect));
        } else {
            cx.term.maximized = None;
            let mut path = Vec::new();
            split_layout(ui, &mut root, rect, &mut path, &mut rects);
        }
        for (id, r) in &rects {
            pane_ui(ui, cx, *id, *r, &mut actions);
        }
        cx.term.root = root;
        cx.term.last_rects = rects;
        actions
    }
}

fn restore(cx: &mut PageCx, layout: &SavedLayout) {
    for e in cx.term.restore_layout(layout) {
        cx.toast(format!("Không mở được terminal: {e}"));
    }
}

/// Compute pane rects and run the splitter drags (which edit the ratios in place).
fn split_layout(ui: &mut Ui, node: &mut Node, rect: Rect, path: &mut Vec<usize>, out: &mut Vec<(PaneId, Rect)>) {
    match node {
        Node::Leaf(id) => out.push((*id, rect)),
        Node::Split { dir, ratios, children } => {
            let dir = *dir;
            let n = ratios.len();
            let kids = ts::child_rects(dir, ratios, rect, SPLIT_W);
            let total = match dir {
                Dir::Horizontal => rect.width(),
                Dir::Vertical => rect.height(),
            } - SPLIT_W * (n - 1) as f32;
            for i in 0..n - 1 {
                let (a, b) = (kids[i], kids[i + 1]);
                let handle = match dir {
                    Dir::Horizontal => Rect::from_min_max(egui::pos2(a.right(), rect.top()), egui::pos2(b.left(), rect.bottom())),
                    Dir::Vertical => Rect::from_min_max(egui::pos2(rect.left(), a.bottom()), egui::pos2(rect.right(), b.top())),
                };
                let id = Id::unique(("term_split", path.clone(), i));
                let resp = ui.interact(handle, id, Sense::drag());
                let resp = resp.on_hover_cursor(match dir {
                    Dir::Horizontal => egui::CursorIcon::ResizeHorizontal,
                    Dir::Vertical => egui::CursorIcon::ResizeVertical,
                });
                if resp.dragged() && total > 0.0 {
                    let d = resp.drag_delta();
                    let delta = match dir {
                        Dir::Horizontal => d.x,
                        Dir::Vertical => d.y,
                    } / total;
                    let min = (MIN_PANE / total.max(1.0)).clamp(ts::MIN_RATIO, 0.45);
                    let pair = ratios[i] + ratios[i + 1];
                    let new_a = (ratios[i] + delta).clamp(min, pair - min);
                    ratios[i + 1] = pair - new_a;
                    ratios[i] = new_a;
                }
                let color = if resp.dragged() || resp.hovered() { ui.visuals().widgets.hovered.fg_stroke.color } else { Color32::TRANSPARENT };
                ui.painter().rect_filled(handle.shrink2(match dir {
                    Dir::Horizontal => Vec2::new(2.0, 0.0),
                    Dir::Vertical => Vec2::new(0.0, 2.0),
                }), 1.0, color);
            }
            let kids = ts::child_rects(dir, ratios, rect, SPLIT_W);
            for (i, (child, r)) in children.iter_mut().zip(kids).enumerate() {
                path.push(i);
                split_layout(ui, child, r, path, out);
                path.pop();
            }
        }
    }
}

fn status_color(state: Option<SessionState>) -> Color32 {
    match state {
        Some(SessionState::Running) => theme::OK,
        Some(SessionState::Starting) => theme::WARN,
        Some(SessionState::Exited(_)) => theme::BAD,
        None => theme::LINE,
    }
}

/// One small icon button at `rect`; returns `true` when clicked. Painted by hand so it never changes the row layout.
fn icon_button(ui: &mut Ui, rect: Rect, id: Id, glyph: &str, tip: &str, tint: Color32) -> bool {
    let resp = ui.interact(rect, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, theme::PANEL.gamma_multiply(1.0));
        ui.painter().rect_stroke(rect, 4.0, Stroke::new(1.0, theme::LINE), egui::StrokeKind::Inside);
    }
    let color = if resp.hovered() { theme::FG } else { tint };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(14.0), color);
    resp.on_hover_text(tip).clicked()
}

fn pane_ui(ui: &mut Ui, cx: &mut PageCx, pane: PaneId, rect: Rect, actions: &mut Vec<Action>) {
    let focused = cx.term.focused == Some(pane);
    let accent = cx.theme.accent;
    let (session_id, spec) = cx.term.pane(pane).map(|p| (p.session, p.spec.clone())).unwrap_or((None, None));
    let state = session_id.and_then(|s| cx.term.mgr.get(s)).map(|s| s.state());
    let maximized = cx.term.maximized == Some(pane);
    let painter = ui.painter().clone();
    painter.rect_filled(rect, 4.0, theme::BG);
    painter.rect_stroke(rect, 4.0, Stroke::new(if focused { 1.5 } else { 1.0 }, if focused { accent } else { theme::LINE }), egui::StrokeKind::Inside);

    let header = Rect::from_min_size(rect.min, Vec2::new(rect.width(), HEADER_H));
    painter.rect_filled(header.shrink(1.0), 3.0, if focused { cx.theme.sel } else { theme::PANEL });
    let base = Id::unique(("term_pane", pane));

    // Right-to-left icon buttons, positioned by hand.
    let mut x = header.right() - 4.0;
    let mut slot = |ui: &mut Ui, n: u8, glyph: &str, tip: &str, tint: Color32| -> bool {
        let r = Rect::from_min_size(egui::pos2(x - 22.0, header.top() + 1.0), Vec2::splat(22.0));
        x -= 24.0;
        icon_button(ui, r, base.with(n), glyph, tip, tint)
    };
    if slot(ui, 0, ph::X, "Đóng pane", theme::DIM) {
        actions.push(Action::Close(pane));
    }
    if slot(ui, 1, if maximized { ph::CORNERS_IN } else { ph::CORNERS_OUT }, if maximized { "Thu nhỏ pane" } else { "Phóng to pane" }, theme::DIM) {
        actions.push(Action::Maximize(pane));
    }
    let alive = matches!(state, Some(SessionState::Starting | SessionState::Running));
    if alive && slot(ui, 2, ph::STOP, "Dừng (Ctrl+C, sau 3 giây thì buộc tắt)", theme::DIM) {
        actions.push(Action::Stop(pane));
    }
    if spec.is_some() && slot(ui, 3, ph::ARROW_CLOCKWISE, "Chạy lại", theme::DIM) {
        actions.push(Action::Restart(pane));
    }
    let buttons_left = x + 2.0;

    // Status dot + title (click focuses, double click maximizes).
    let dot_c = egui::pos2(header.left() + 12.0, header.center().y);
    painter.circle_filled(dot_c, 4.0, status_color(state));
    let title = session_id.and_then(|s| cx.term.mgr.get(s)).map(|s| s.title()).unwrap_or_else(|| "(trống)".to_owned());
    let title_rect = Rect::from_min_max(egui::pos2(header.left() + 22.0, header.top()), egui::pos2(buttons_left.max(header.left() + 30.0), header.bottom()));
    let clipped = painter.with_clip_rect(title_rect);
    clipped.text(
        egui::pos2(title_rect.left(), title_rect.center().y),
        Align2::LEFT_CENTER,
        &title,
        FontId::proportional(12.0),
        if focused { theme::FG } else { theme::DIM },
    );
    let resp = ui.interact(title_rect, base.with("title"), Sense::click());
    if resp.clicked() {
        actions.push(Action::Focus(pane));
    }
    if resp.double_clicked() {
        actions.push(Action::Maximize(pane));
    }
    let cwd = session_id.and_then(|s| cx.term.mgr.get(s)).and_then(|s| s.cwd().map(|c| c.display().to_string())).or_else(|| spec.as_ref().and_then(|s| s.cwd.as_ref().map(|c| c.display().to_string())));
    let status_text = match state {
        Some(SessionState::Starting) => "đang mở…".to_owned(),
        Some(SessionState::Running) => "đang chạy".to_owned(),
        Some(SessionState::Exited(code)) => format!("đã thoát{}", code.map(|c| format!(" (mã {c})")).unwrap_or_default()),
        None => "chưa chạy".to_owned(),
    };
    resp.on_hover_text(format!("{status_text}\n{}", cwd.unwrap_or_default()));

    let body = Rect::from_min_max(egui::pos2(rect.left() + 1.0, header.bottom()), rect.max - Vec2::splat(1.0));
    if body.width() < 4.0 || body.height() < 4.0 {
        return;
    }
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Min)));
    child.set_clip_rect(body.intersect(ui.clip_rect()));
    if let Some(session) = session_id.and_then(|s| cx.term.mgr.get_mut(s)) {
        let out = TerminalView::new().font_size(13.0).show(&mut child, session);
        if cx.term.want_focus == Some(pane) {
            out.response.request_focus();
            cx.term.want_focus = None;
        }
        if out.response.has_focus() && cx.term.focused != Some(pane) {
            actions.push(Action::Focus(pane));
        }
        if out.response.clicked() || out.response.is_pointer_button_down_on() {
            actions.push(Action::Focus(pane));
        }
        if let Some(url) = out.clicked_url {
            actions.push(Action::OpenUrl(url));
        }
    } else {
        empty_pane(&mut child, cx, pane, spec.as_ref(), body, actions);
    }
}

fn empty_pane(ui: &mut Ui, cx: &mut PageCx, pane: PaneId, spec: Option<&PaneSpec>, body: Rect, actions: &mut Vec<Action>) {
    let _ = cx;
    let resp = ui.interact(body, Id::unique(("term_empty", pane)), Sense::click());
    if resp.clicked() {
        actions.push(Action::Focus(pane));
    }
    ui.add_space((body.height() / 2.0 - 40.0).max(8.0));
    ui.vertical_centered(|ui| {
        match spec.and_then(|s| s.line.as_deref()) {
            Some(line) => {
                ui.label(RichText::new("Lệnh đã lưu (chưa chạy)").color(theme::DIM).small());
                ui.label(RichText::new(line).monospace().color(theme::FG));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_space(((ui.available_width() - 190.0) / 2.0).max(0.0));
                    if ui.button(format!("{}  Chạy lệnh", ph::PLAY)).clicked() {
                        actions.push(Action::Run(pane));
                    }
                    if ui.button(format!("{}  Chỉ mở shell", ph::TERMINAL)).clicked() {
                        actions.push(Action::Shell(pane));
                    }
                });
            }
            None => {
                ui.label(RichText::new("Ô trống").color(theme::DIM));
                ui.add_space(6.0);
                if ui.button(format!("{}  Terminal ở đây", ph::PLUS)).clicked() {
                    actions.push(Action::Shell(pane));
                }
            }
        }
    });
}
