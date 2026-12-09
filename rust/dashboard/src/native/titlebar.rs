//! Frameless-window chrome: custom title bar (title, accent picker, minimize/maximize/close, drag, double-click
//! maximize) and invisible resize edges. Window commands go straight to egui's viewport commands.

use super::theme::{self, Accent, Theme};
use egui::{
    Align, CursorIcon, Id, Layout, Pos2, Rect, RichText, Sense, Stroke, UiBuilder, Vec2, ViewportCommand,
};
use egui_phosphor::regular as ph;

pub const TITLE: &str = "Kane's Tool Box";
pub const HEIGHT: f32 = 34.0;
const EDGE: f32 = 5.0;
const CORNER: f32 = 12.0;

#[derive(Default)]
pub struct Out {
    pub accent: Option<Accent>,
    pub close: bool,
}

fn window_button(ui: &mut egui::Ui, icon: &str, tip: &str, danger: bool, theme: &Theme) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(34.0, 26.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    let hovered = resp.hovered();
    if hovered {
        let fill = if danger { theme::BAD } else { theme.sel };
        ui.painter().rect_filled(rect, 4.0, fill);
    }
    let color = if hovered && danger { egui::Color32::WHITE } else if hovered { theme::FG } else { theme::DIM };
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, egui::FontId::proportional(14.0), color);
    resp.on_hover_text(tip)
}

/// Draws the bar into `ui` (a top panel). `subtitle` is the dim text after the title.
pub fn show(ui: &mut egui::Ui, theme: &Theme, accent: Accent, subtitle: &str, maximized: bool) -> Out {
    let ctx = ui.ctx().clone();
    let mut out = Out::default();
    let bar = ui.max_rect();

    // Drag area behind everything: the whole bar, widgets on top take their own clicks.
    let drag = ui.interact(bar, Id::unique("titlebar-drag"), Sense::click_and_drag());
    if drag.drag_started_by(egui::PointerButton::Primary) && !maximized {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if drag.double_clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    }

    ui.scope_builder(UiBuilder::new().max_rect(bar.shrink2(Vec2::new(6.0, 0.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
        ui.add_space(8.0);
        ui.label(RichText::new(TITLE).color(theme.accent).strong());
        if !subtitle.is_empty() {
            ui.label(RichText::new(subtitle).color(theme::DIM));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if window_button(ui, ph::X, "Đóng", true, theme).clicked() {
                out.close = true;
            }
            let (icon, tip) = if maximized { (ph::COPY, "Khôi phục") } else { (ph::SQUARE, "Phóng to") };
            if window_button(ui, icon, tip, false, theme).clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
            }
            if window_button(ui, ph::MINUS, "Thu nhỏ", false, theme).clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            }
            ui.add_space(8.0);
            let mut picked = accent;
            let combo = egui::ComboBox::from_id_salt("accent-picker")
                .width(72.0)
                .selected_text(accent.label())
                .show_ui(ui, |ui| {
                    for a in Accent::ALL {
                        ui.selectable_value(&mut picked, a, a.label());
                    }
                });
            let caption = ui.label(RichText::new("Màu giao diện").color(theme::DIM).small());
            combo.response.labelled_by(caption.id);
            if picked != accent {
                out.accent = Some(picked);
            }
        });
    });
    out
}

/// Thin border plus resize handles on all edges/corners (not while maximized).
pub fn frame_and_resize(ctx: &egui::Context, maximized: bool) {
    let screen = ctx.content_rect();
    let layer = egui::LayerId::new(egui::Order::Foreground, Id::unique("window-frame"));
    if !maximized {
        ctx.layer_painter(layer).rect_stroke(screen, 0.0, Stroke::new(1.0, theme::LINE), egui::StrokeKind::Inside);
    }
    if maximized {
        return;
    }
    use egui::ResizeDirection as D;
    let (l, t, r, b) = (screen.left(), screen.top(), screen.right(), screen.bottom());
    let zones: [(Rect, CursorIcon, D, &str); 8] = [
        (Rect::from_min_max(Pos2::new(l, t), Pos2::new(l + CORNER, t + CORNER)), CursorIcon::ResizeNwSe, D::NorthWest, "nw"),
        (Rect::from_min_max(Pos2::new(r - CORNER, t), Pos2::new(r, t + CORNER)), CursorIcon::ResizeNeSw, D::NorthEast, "ne"),
        (Rect::from_min_max(Pos2::new(l, b - CORNER), Pos2::new(l + CORNER, b)), CursorIcon::ResizeNeSw, D::SouthWest, "sw"),
        (Rect::from_min_max(Pos2::new(r - CORNER, b - CORNER), Pos2::new(r, b)), CursorIcon::ResizeNwSe, D::SouthEast, "se"),
        (Rect::from_min_max(Pos2::new(l + CORNER, t), Pos2::new(r - CORNER, t + EDGE)), CursorIcon::ResizeVertical, D::North, "n"),
        (Rect::from_min_max(Pos2::new(l + CORNER, b - EDGE), Pos2::new(r - CORNER, b)), CursorIcon::ResizeVertical, D::South, "s"),
        (Rect::from_min_max(Pos2::new(l, t + CORNER), Pos2::new(l + EDGE, b - CORNER)), CursorIcon::ResizeHorizontal, D::West, "w"),
        (Rect::from_min_max(Pos2::new(r - EDGE, t + CORNER), Pos2::new(r, b - CORNER)), CursorIcon::ResizeHorizontal, D::East, "e"),
    ];
    egui::Area::new(Id::unique("window-resize-zones")).order(egui::Order::Foreground).fixed_pos(screen.min).interactable(true).show(ctx, |ui| {
        for (rect, cursor, dir, name) in zones {
            let resp = ui.interact(rect, Id::unique(("resize", name)), Sense::click_and_drag());
            if resp.hovered() || resp.dragged() {
                ui.ctx().set_cursor_icon(cursor);
            }
            if resp.drag_started_by(egui::PointerButton::Primary) {
                ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(dir));
            }
        }
    });
}
