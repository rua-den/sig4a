//! Grammar, Translation and OCR pages: thin wrappers around the shared tool widgets
//! (`text_tool.rs`, `ocr_tool.rs`) that the quick popup uses as well.

use super::{Page, PageCx};
use crate::native::ocr_tool::OcrTool;
use crate::native::text_tool::{Kind, TextTool};
use crate::native::theme;
use crate::native::tools::{self, Env};
use egui::RichText;
use egui_phosphor::regular as ph;

/// Build the [`Env`], run `body`, then forward its toasts / navigation requests to the shell.
fn with_env(ui: &mut egui::Ui, cx: &mut PageCx, body: impl FnOnce(&mut egui::Ui, &mut Env)) {
    let ctrl: &crate::native::Controller = &*cx.controller;
    let settings = || ctrl.core().local_ai_settings();
    let mut env = Env::new(cx.ctx, cx.theme, &settings, ctrl.hwnd());
    body(ui, &mut env);
    let Env { toasts, open_ai_settings, handoff_translation, .. } = env;
    for t in toasts {
        cx.toast(t);
    }
    if handoff_translation {
        cx.navigate("translation");
    } else if open_ai_settings {
        cx.navigate("localai");
    }
}

pub struct Grammar {
    tool: TextTool,
}

impl Default for Grammar {
    fn default() -> Self {
        Grammar { tool: TextTool::new(Kind::Grammar) }
    }
}

impl Page for Grammar {
    fn id(&self) -> &'static str {
        "grammar"
    }

    fn title(&self) -> &str {
        "Grammar"
    }

    fn icon(&self) -> &'static str {
        ph::TEXT_AA
    }

    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PageCx) {
        ui.heading(RichText::new("Grammar").color(theme::FG));
        ui.add_space(8.0);
        with_env(ui, cx, |ui, env| self.tool.ui(ui, env));
    }
}

pub struct Translation {
    tool: TextTool,
}

impl Default for Translation {
    fn default() -> Self {
        Translation { tool: TextTool::new(Kind::Translation) }
    }
}

impl Page for Translation {
    fn id(&self) -> &'static str {
        "translation"
    }

    fn title(&self) -> &str {
        "Translation"
    }

    fn icon(&self) -> &'static str {
        ph::TRANSLATE
    }

    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PageCx) {
        ui.heading(RichText::new("Translation").color(theme::FG));
        ui.add_space(8.0);
        // "Dịch" on the OCR page lands here with the recognised text and runs it.
        let handoff = tools::HANDOFF.lock().ok().and_then(|mut slot| slot.take());
        if let Some(text) = handoff {
            self.tool.preload(&text);
        }
        with_env(ui, cx, |ui, env| self.tool.ui(ui, env));
    }
}

#[derive(Default)]
pub struct Ocr {
    tool: OcrTool,
}

impl Page for Ocr {
    fn id(&self) -> &'static str {
        "ocr"
    }

    fn title(&self) -> &str {
        "OCR"
    }

    fn icon(&self) -> &'static str {
        ph::SCAN
    }

    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PageCx) {
        ui.heading(RichText::new("OCR").color(theme::FG));
        ui.add_space(8.0);
        with_env(ui, cx, |ui, env| self.tool.ui(ui, env));
    }
}
