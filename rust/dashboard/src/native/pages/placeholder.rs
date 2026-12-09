//! "Đang phát triển" stand-in used until a real page replaces it in the registry.

use super::{Page, PageCx};
use crate::native::theme;
use egui::RichText;

pub struct Placeholder {
    id: &'static str,
    title: &'static str,
    icon: &'static str,
    /// A multi-line TextEdit, so Vietnamese IME (Telex) input can be tried by hand.
    text_edit: Option<String>,
}

impl Placeholder {
    pub fn new(id: &'static str, title: &'static str, icon: &'static str) -> Self {
        Placeholder { id, title, icon, text_edit: None }
    }

    #[allow(dead_code)] // the Grammar page no longer needs the IME probe
    pub fn with_text_edit(mut self) -> Self {
        self.text_edit = Some(String::new());
        self
    }
}

impl Page for Placeholder {
    fn id(&self) -> &'static str {
        self.id
    }

    fn title(&self) -> &str {
        self.title
    }

    fn icon(&self) -> &'static str {
        self.icon
    }

    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PageCx) {
        ui.heading(RichText::new(self.title).color(theme::FG));
        ui.add_space(24.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(self.icon).size(48.0).color(cx.theme.accent));
            ui.add_space(8.0);
            ui.label(RichText::new("Đang phát triển").color(theme::DIM));
        });
        if let Some(text) = &mut self.text_edit {
            ui.add_space(16.0);
            ui.label(RichText::new("Thử gõ tiếng Việt (Telex/VNI) tại đây:").color(theme::DIM).small());
            ui.add(
                egui::TextEdit::multiline(text)
                    .hint_text("Dán văn bản cần kiểm tra...")
                    .desired_width(f32::INFINITY)
                    .desired_rows(4),
            );
        }
    }
}
