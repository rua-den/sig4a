//! Grammar and Translation tool bodies (ui.html `#tool-grammar` / `#tool-translation`, `runTextTool`,
//! `runLocalGrammar`), shared by the dashboard pages and the quick popup.

use super::theme;
use super::tools::{self, AiConfig, ChatResult, Env};
use egui::{Color32, RichText};
use serde_json::Value;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Grammar,
    Translation,
}

impl Kind {
    fn task(self) -> &'static str {
        match self {
            Kind::Grammar => "grammar",
            Kind::Translation => "translation",
        }
    }
}

/// `data-state` of the status line.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Idle,
    Draft,
    Paste,
    Stale,
    Edited,
    Processing,
    Ready,
    Error,
}

struct Job {
    rx: Receiver<ChatResult>,
    rev: u64,
    source: String,
    prompt: String,
}

struct Check {
    rx: Receiver<Value>,
    source: String,
}

struct Item {
    start: usize,
    end: usize,
    from: String,
    to: String,
    message: String,
}

enum Suggestions {
    Checking,
    Failed(String),
    Empty,
    List { source: String, items: Vec<Item> },
}

pub struct TextTool {
    kind: Kind,
    pub input: String,
    pub output: String,
    english: bool,
    phase: Phase,
    status: String,
    /// Bumped by every edit of the input, the target language or the result; a response only lands on its own `rev`.
    rev: u64,
    recovery: bool,
    job: Option<Job>,
    check: Option<Check>,
    suggestions: Option<Suggestions>,
    auto: bool,
    focus_input: bool,
}

/// UTF-16 offset (what `api::local_grammar` reports) to a byte offset in `s`.
fn utf16_to_byte(s: &str, units: usize) -> Option<usize> {
    let mut seen = 0;
    for (i, c) in s.char_indices() {
        if seen == units {
            return Some(i);
        }
        seen += c.len_utf16();
        if seen > units {
            return None;
        }
    }
    (seen == units).then_some(s.len())
}

impl TextTool {
    pub fn new(kind: Kind) -> Self {
        TextTool {
            kind,
            input: String::new(),
            output: String::new(),
            english: false,
            phase: Phase::Idle,
            status: "Nhập hoặc dán nội dung để bắt đầu.".into(),
            rev: 0,
            recovery: false,
            job: None,
            check: None,
            suggestions: None,
            auto: false,
            focus_input: false,
        }
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    fn show_state(&mut self, phase: Phase, text: impl Into<String>) {
        self.phase = phase;
        self.status = text.into();
    }

    fn change_draft(&mut self) {
        self.rev += 1;
        self.recovery = false;
        if self.output.trim().is_empty() {
            self.show_state(Phase::Draft, "Nội dung đã sẵn sàng.");
        } else {
            self.show_state(Phase::Stale, "Đầu vào đã đổi. Kết quả trước vẫn có thể sao chép.");
        }
    }

    /// `openQuickTool(tool, text)`: with text, fill the draft and run it on the next frame; without, ask for a paste.
    pub fn preload(&mut self, text: &str) {
        self.focus_input = true;
        if text.trim().is_empty() {
            self.change_draft();
            self.show_state(Phase::Paste, "Chưa có văn bản được chọn. Dán bằng Ctrl+V hoặc nhập nội dung.");
        } else {
            self.input = text.to_owned();
            self.change_draft();
            self.auto = true;
        }
    }

    fn failure(&mut self, code: &str) {
        self.recovery = tools::offers_settings(code, false);
        self.show_state(Phase::Error, format!("{} Có thể thử lại mà không mất nội dung.", tools::ai_error(code, self.kind.task())));
    }

    fn run_ai(&mut self, env: &mut Env) {
        if self.job.is_some() {
            return;
        }
        let draft = self.input.clone();
        if draft.trim().is_empty() {
            self.show_state(Phase::Idle, "Hãy nhập hoặc dán nội dung.");
            self.focus_input = true;
            return;
        }
        let cfg = AiConfig::from_settings(&(env.settings)());
        self.recovery = false;
        let target = (self.kind == Kind::Translation).then_some(if self.english { "en" } else { "vi" });
        match tools::spawn_chat(env.ctx, &cfg, self.kind.task(), &draft, target, None) {
            Err(code) => self.failure(&code),
            Ok(rx) => {
                self.job = Some(Job { rx, rev: self.rev, source: draft, prompt: cfg.prompt(self.kind.task()).to_owned() });
                self.show_state(Phase::Processing, "Đang xử lý… Bạn vẫn có thể sửa hoặc sao chép kết quả hiện tại.");
            }
        }
    }

    fn run_harper(&mut self, env: &mut Env) {
        let source = self.input.clone();
        if source.trim().is_empty() {
            return;
        }
        self.suggestions = Some(Suggestions::Checking);
        let (tx, rx) = mpsc::channel();
        let ctx = env.ctx.clone();
        let text = source.clone();
        let spawned = std::thread::Builder::new().name("sig4a-native-harper".into()).spawn(move || {
            let _ = tx.send(crate::api::local_grammar(&text));
            ctx.request_repaint();
        });
        if spawned.is_ok() {
            self.check = Some(Check { rx, source });
        } else {
            self.suggestions = Some(Suggestions::Failed("Kiểm tra cục bộ không khả dụng: lỗi không xác định".into()));
        }
    }

    fn poll(&mut self) {
        if let Some(job) = &self.job {
            let done = match job.rx.try_recv() {
                Ok(r) => Some(r),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err("bridge_error".into())),
            };
            if let Some(result) = done {
                let job = self.job.take().expect("job present");
                if job.rev != self.rev {
                    // The draft changed meanwhile: `change_draft` already explained it, never overwrite newer text.
                } else {
                    match result {
                        Ok(text) => {
                            self.output = if self.kind == Kind::Translation {
                                tools::translation_without_exact_duplicate(&text, &job.source, &job.prompt)
                            } else {
                                text
                            };
                            self.show_state(Phase::Ready, "Xong. Có thể sửa hoặc sao chép kết quả.");
                        }
                        Err(code) => self.failure(&code),
                    }
                }
            }
        }
        if let Some(check) = &self.check {
            let done = match check.rx.try_recv() {
                Ok(v) => Some(v),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(serde_json::json!({"error": "lỗi không xác định"})),
            };
            if let Some(result) = done {
                let check = self.check.take().expect("check present");
                if check.source != self.input {
                    self.suggestions = None;
                } else if let Some(err) = result.get("error").and_then(Value::as_str) {
                    self.suggestions = Some(Suggestions::Failed(format!("Kiểm tra cục bộ không khả dụng: {err}")));
                } else {
                    let items: Vec<Item> = result["suggestions"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|s| {
                                    let start = utf16_to_byte(&check.source, s["start"].as_u64()? as usize)?;
                                    let end = utf16_to_byte(&check.source, s["end"].as_u64()? as usize)?;
                                    Some(Item {
                                        start,
                                        end,
                                        from: s["from"].as_str()?.to_owned(),
                                        to: s["to"].as_str()?.to_owned(),
                                        message: s["message"].as_str().filter(|m| !m.is_empty()).unwrap_or("Gợi ý").to_owned(),
                                    })
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    self.suggestions = Some(if items.is_empty() { Suggestions::Empty } else { Suggestions::List { source: check.source, items } });
                }
            }
        }
    }

    fn copy(&self, env: &mut Env) {
        if self.output.trim().is_empty() {
            env.toast("Chưa có kết quả để sao chép");
        } else {
            env.ctx.copy_text(self.output.clone());
            env.toast("Đã sao chép");
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, env: &mut Env) {
        self.poll();
        if self.auto {
            self.auto = false;
            match self.kind {
                Kind::Grammar => self.run_harper(env),
                Kind::Translation => self.run_ai(env),
            }
        }
        if self.job.is_some() || self.check.is_some() {
            env.ctx.request_repaint_after(Duration::from_millis(150));
        }
        let compact = env.popup.is_some();
        let (title, label, hint_text) = match self.kind {
            Kind::Grammar => ("GRAMMAR", "Văn bản tiếng Anh", "Dán văn bản cần kiểm tra..."),
            Kind::Translation => ("TRANSLATION", "Văn bản", "Dán văn bản cần dịch..."),
        };
        if compact {
            tools::caption(ui, title);
        }
        let label_id = ui.label(label).id;
        let busy = self.busy();
        let in_rows = if compact { 3 } else { 8 };
        let out_rows = if compact { 4 } else { 8 };
        let edit = egui::TextEdit::multiline(&mut self.input).hint_text(hint_text).desired_width(f32::INFINITY).desired_rows(in_rows);
        let resp = ui.add(edit).labelled_by(label_id);
        if std::mem::take(&mut self.focus_input) {
            resp.request_focus();
        }
        let input_changed = resp.changed();

        let mut lang_changed = false;
        if self.kind == Kind::Translation {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let label = ui.label("Ngôn ngữ đích");
                egui::ComboBox::from_id_salt("translation-lang")
                    .selected_text(if self.english { "English" } else { "Tiếng Việt (mặc định)" })
                    .show_ui(ui, |ui| {
                        lang_changed |= ui.selectable_value(&mut self.english, false, "Tiếng Việt (mặc định)").changed();
                        lang_changed |= ui.selectable_value(&mut self.english, true, "English").changed();
                    })
                    .response
                    .labelled_by(label.id);
            });
        }
        if input_changed || lang_changed {
            self.change_draft();
        }

        let has_input = !self.input.trim().is_empty();
        let valid = !self.output.trim().is_empty();
        let ai_label = if busy {
            "Đang xử lý…"
        } else if self.phase == Phase::Error {
            "Thử lại"
        } else {
            match self.kind {
                Kind::Grammar => "Kiểm tra",
                Kind::Translation => "Dịch",
            }
        };
        let mut do_ai = false;
        let mut do_harper = false;
        let mut do_copy = false;
        ui.horizontal_wrapped(|ui| {
            let enabled = has_input && !busy;
            match self.kind {
                Kind::Grammar => {
                    if tools::primary(ui, env.theme, has_input, "Kiểm tra").clicked() {
                        do_harper = true;
                    }
                    let rewrite = if busy { "Đang xử lý…" } else if self.phase == Phase::Error { "Thử lại" } else { "Viết lại bằng Local AI" };
                    if tools::button(ui, enabled, rewrite).clicked() {
                        do_ai = true;
                    }
                }
                Kind::Translation => {
                    if tools::primary(ui, env.theme, enabled, ai_label).clicked() {
                        do_ai = true;
                    }
                }
            }
            if tools::button(ui, valid, "Sao chép").clicked() {
                do_copy = true;
            }
        });
        if do_harper {
            self.run_harper(env);
        }
        if do_ai {
            self.run_ai(env);
        }
        if do_copy {
            self.copy(env);
        }

        let color = match self.phase {
            Phase::Error => theme::BAD,
            Phase::Ready => theme::OK,
            Phase::Processing => env.theme.busy,
            _ => theme::DIM,
        };
        tools::hint(ui, self.status.clone(), color);
        self.suggestions_ui(ui, env);
        if self.recovery && tools::button(ui, true, "Cài đặt Local AI").clicked() {
            env.open_ai_settings = true;
        }
        ui.add_space(4.0);
        let out = egui::TextEdit::multiline(&mut self.output).hint_text("Kết quả sẽ hiển thị ở đây.").desired_width(f32::INFINITY).desired_rows(out_rows);
        let out_resp = ui.add(out);
        if out_resp.changed() {
            self.rev += 1;
            self.show_state(Phase::Edited, "Đã sửa kết quả. Có thể sao chép nội dung hiện tại.");
        }
    }

    fn suggestions_ui(&mut self, ui: &mut egui::Ui, env: &mut Env) {
        let Some(s) = &self.suggestions else { return };
        let mut apply: Option<usize> = None;
        egui::Frame::new().fill(theme::PANEL).stroke(egui::Stroke::new(1.0, theme::LINE)).corner_radius(6.0).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            match s {
                Suggestions::Checking => {
                    ui.label(RichText::new("Đang kiểm tra trên máy…").color(theme::DIM));
                }
                Suggestions::Failed(msg) => {
                    ui.label(RichText::new(msg.as_str()).color(theme::BAD));
                }
                Suggestions::Empty => {
                    ui.label(RichText::new("Không tìm thấy lỗi.").color(theme::OK));
                }
                Suggestions::List { items, .. } => {
                    ui.label(RichText::new("Gợi ý trên máy").strong());
                    for (i, item) in items.iter().enumerate() {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(format!("{}: ", item.message));
                            ui.label(RichText::new(format!("{} → {}", item.from, item.to)).monospace().color(Color32::from_rgb(0xf6, 0xc8, 0xa8)));
                            if ui.button("Áp dụng").clicked() {
                                apply = Some(i);
                            }
                        });
                    }
                }
            }
        });
        if let Some(i) = apply {
            let picked = match &self.suggestions {
                Some(Suggestions::List { source, items }) => Some((*source == self.input, items[i].start, items[i].end, items[i].to.clone())),
                _ => None,
            };
            match picked {
                Some((false, ..)) => env.toast("Văn bản đã đổi — hãy chạy lại gợi ý"),
                Some((true, start, end, to)) if start <= end && end <= self.input.len() => {
                    self.input.replace_range(start..end, &to);
                    self.change_draft();
                    self.run_harper(env);
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_offsets_map_to_bytes() {
        let s = "a😀é b";
        assert_eq!(utf16_to_byte(s, 0), Some(0));
        assert_eq!(utf16_to_byte(s, 1), Some(1));
        assert_eq!(utf16_to_byte(s, 3), Some(5)); // after the emoji (2 UTF-16 units)
        assert_eq!(utf16_to_byte(s, 2), None); // inside the surrogate pair
        assert_eq!(utf16_to_byte(s, 6), Some(s.len()));
    }
}
