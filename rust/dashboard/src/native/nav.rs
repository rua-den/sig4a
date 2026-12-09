//! Horizontal top tab bar: one tab per registered page (phosphor icon + title). The active tab uses the accent
//! color with an accent underline (like `.tab.on` in ui.html); idle ones use `--dim`. Tabs wrap when narrow.

use super::pages::Page;
use super::theme::{self, Theme};
use egui::{FontId, Sense, Vec2};

const TAB_H: f32 = 32.0;

/// Returns the index of the clicked page, if any.
pub fn show(ui: &mut egui::Ui, theme: &Theme, pages: &[Box<dyn Page>], current: usize) -> Option<usize> {
    let mut clicked = None;
    ui.spacing_mut().item_spacing = Vec2::new(2.0, 0.0);
    ui.horizontal_wrapped(|ui| {
        for (i, page) in pages.iter().enumerate() {
            let title = page.title();
            let label = ui.painter().layout_no_wrap(title.to_owned(), FontId::proportional(13.0), theme::DIM);
            let width = 12.0 + 16.0 + 6.0 + label.size().x + 12.0;
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, TAB_H), Sense::click());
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
            painter.text(
                egui::pos2(rect.left() + 12.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                page.icon(),
                FontId::proportional(16.0),
                color,
            );
            painter.text(
                egui::pos2(rect.left() + 12.0 + 16.0 + 6.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                title,
                FontId::proportional(13.0),
                color,
            );
            if active {
                let y = rect.bottom() - 1.0;
                painter.line_segment([egui::pos2(rect.left() + 4.0, y), egui::pos2(rect.right() - 4.0, y)], egui::Stroke::new(2.0, theme.accent));
            }
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                clicked = Some(i);
            }
        }
    });
    clicked
}
