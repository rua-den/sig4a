//! Vertical sidebar: one row per registered page (phosphor icon + title), content sits to the right.
//! The active row gets the selection fill (`--sel` in ui.html), an accent bar on its left edge and accent
//! text; idle rows use `--dim`. The sidebar collapses to icons only (title in a tooltip) via its toggle.

use super::pages::Page;
use super::theme::{self, Theme};
use egui::{Color32, FontId, Sense, Vec2};

pub const WIDTH: f32 = 184.0;
pub const WIDTH_COLLAPSED: f32 = 48.0;
const ROW_H: f32 = 34.0;
const SEL: Color32 = Color32::from_rgb(0x2a, 0x20, 0x1b);

/// What the sidebar did this frame.
#[derive(Default)]
pub struct Out {
    pub clicked: Option<usize>,
    pub toggle_collapse: bool,
}

pub fn show(ui: &mut egui::Ui, theme: &Theme, pages: &[Box<dyn Page>], current: usize, collapsed: bool) -> Out {
    let mut out = Out::default();
    ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
    ui.add_space(8.0);
    for (i, page) in pages.iter().enumerate() {
        let title = page.title();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, i == current, title));
        let active = i == current;
        let hovered = resp.hovered();
        let color = if active {
            theme.accent
        } else if hovered {
            theme::FG
        } else {
            theme::DIM
        };
        let painter = ui.painter();
        if active || hovered {
            painter.rect_filled(rect.shrink2(Vec2::new(6.0, 0.0)), 5.0, if active { SEL } else { theme::PANEL });
        }
        if active {
            let x = rect.left() + 3.0;
            painter.line_segment(
                [egui::pos2(x, rect.top() + 8.0), egui::pos2(x, rect.bottom() - 8.0)],
                egui::Stroke::new(3.0, theme.accent),
            );
        }
        let icon_x = if collapsed { rect.center().x } else { rect.left() + 26.0 };
        painter.text(egui::pos2(icon_x, rect.center().y), egui::Align2::CENTER_CENTER, page.icon(), FontId::proportional(17.0), color);
        if !collapsed {
            painter.text(
                egui::pos2(rect.left() + 44.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                title,
                FontId::proportional(13.0),
                color,
            );
        }
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        let resp = if collapsed { resp.on_hover_text(title) } else { resp };
        if resp.clicked() {
            out.clicked = Some(i);
        }
    }

    // Collapse toggle pinned to the bottom of the sidebar.
    let rest = ui.available_height();
    if rest > ROW_H + 8.0 {
        ui.add_space(rest - ROW_H - 8.0);
    }
    let (icon, tip) = if collapsed {
        (egui_phosphor::regular::SIDEBAR_SIMPLE, "Mở rộng menu")
    } else {
        (egui_phosphor::regular::SIDEBAR, "Thu gọn menu")
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click());
    let color = if resp.hovered() { theme::FG } else { theme::DIM };
    let x = if collapsed { rect.center().x } else { rect.left() + 26.0 };
    ui.painter().text(egui::pos2(x, rect.center().y), egui::Align2::CENTER_CENTER, icon, FontId::proportional(16.0), color);
    if resp.on_hover_text(tip).clicked() {
        out.toggle_collapse = true;
    }
    out
}
