//! Settings > Kiểm tra nhanh (docs/plans/plan-quick-check.json). Opening the tab renders saved summaries only: no
//! config re-read, HTTP, helper, notification or polling. Only the three explicit buttons do work, through the same
//! `quick_check::execute` worker as the WebView dashboard, under the same `AI_BUSY` slot and Local AI setup guard,
//! and with the same cancel-on-save / cancel-on-leave rule (the result is dropped, nothing is shown late).

use super::form::{button, card, hint};
use super::super::PageCx;
use crate::native::theme;
use crate::quick_check_transport::Operation;
use egui::{RichText, Ui};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

/// `qcReasons` of ui.html.
fn reason(code: &str) -> Option<&'static str> {
    Some(match code {
        "unsupported_selection" => "Mẫu thử chỉ hỗ trợ Ollama chính thức trên cổng mặc định với gemma4:e2b đã có sẵn.",
        "unverified_owner" => "Chưa xác minh được tiến trình Ollama chính thức trên cổng mặc định.",
        "ollama_unreachable" => "Không kết nối được Ollama ở cổng mặc định.",
        "cloud_unverified" => "Ollama chưa báo Cloud tắt bằng biến môi trường. Xem thiết lập Ollama trong Local AI.",
        "unsupported_response" => "Phiên bản hoặc phản hồi của Ollama chưa được hỗ trợ.",
        "unverified_alias" => "Không xác minh được model local đã chọn.",
        "model_missing" => "Chưa có gemma4:e2b trong Ollama. Xem Local AI.",
        "timeout" => "Đã hết thời gian chờ. Không tự chạy lại.",
        "invalid_response" => "Phản hồi không hợp lệ hoặc chưa hoàn tất.",
        "config_unavailable" => "Không đọc được cấu hình đã lưu.",
        "configuration_changed" => "Cấu hình đã đổi. Hãy thử lại.",
        "busy" => "Local AI đang bận. Hãy thử lại khi công việc hiện tại kết thúc.",
        "view_lost" => "Phiên kiểm tra đã đóng. Mở lại mục này để thử.",
        "internal" => "Không thể bắt đầu kiểm tra.",
        "cancelled" => "Đã huỷ kiểm tra.",
        _ => return None,
    })
}

const REFRESH_IDLE: &str = "Chưa kiểm tra.";
const AI_IDLE: &str = "Chưa kiểm tra kết nối hoặc model.";
const LIVE_IDLE: &str = "Chưa kiểm tra bộ chạy. Thiết bị và nhận dạng chưa được thử.";
const SAMPLE_IDLE: &str = "Chưa thử.";

/// `updateQuickSnapshot`: what is shown from the saved config (cheap, from the 2 s snapshot).
#[derive(Default, Clone, PartialEq, Debug)]
pub struct Saved {
    pub ai_key: String,
    pub provider: &'static str,
    pub model: String,
    pub notify: bool,
    pub warn: bool,
    pub block: bool,
    pub shortcuts: Option<Vec<(&'static str, String)>>,
}

/// Same bounded text rule as `qcBounded`: no control characters, at most `max` chars.
fn bounded(v: &Value, max: usize) -> String {
    v.as_str().map(|s| s.chars().filter(|c| !c.is_control()).take(max).collect()).unwrap_or_default()
}

impl Saved {
    pub fn from_state(state: &Value) -> Saved {
        let cfg = &state["cfg"];
        let backend = cfg["local_ai_backend"].as_str();
        let names = [("toolbox", "Tool Box"), ("grammar", "Grammar"), ("translation", "Translation"), ("ocr", "OCR"), ("live", "Live Translate")];
        Saved {
            ai_key: json!([cfg["local_ai_backend"], cfg["local_ai_endpoint"], cfg["local_ai_model"]]).to_string(),
            provider: if backend == Some("llama_cpp") { "llama.cpp" } else { "Ollama" },
            model: bounded(&cfg["local_ai_model"], 128),
            notify: cfg["notify_enabled"] == json!(true),
            warn: cfg["notify_warn"] == json!(true),
            block: cfg["notify_block"] == json!(true),
            shortcuts: state["shortcuts"].is_object().then(|| names.iter().map(|(k, n)| (*n, bounded(&state["shortcuts"][*k], 40))).collect()),
        }
    }
}

pub struct Qc {
    busy: bool,
    ai_key: Option<String>,
    refresh_status: String,
    ai_status: String,
    live_status: String,
    tr_status: String,
    gr_status: String,
    tr_out: Option<String>,
    gr_out: Option<String>,
    rx: Option<mpsc::Receiver<(Operation, Value)>>,
    active: Option<Arc<AtomicBool>>,
    /// Test seam: replaces the real worker (`quick_check::execute`) so tests never touch the network.
    #[cfg(test)]
    pub(super) fake: Option<fn(Operation) -> Value>,
}

impl Default for Qc {
    fn default() -> Self {
        Qc {
            busy: false,
            ai_key: None,
            refresh_status: REFRESH_IDLE.into(),
            ai_status: AI_IDLE.into(),
            live_status: LIVE_IDLE.into(),
            tr_status: SAMPLE_IDLE.into(),
            gr_status: SAMPLE_IDLE.into(),
            tr_out: None,
            gr_out: None,
            rx: None,
            active: None,
            #[cfg(test)]
            fake: None,
        }
    }
}

impl Qc {
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        self.busy
    }

    #[cfg(test)]
    pub fn status_of(&self, op: Operation) -> &str {
        match op {
            Operation::Refresh => &self.refresh_status,
            Operation::Translation => &self.tr_status,
            Operation::Grammar => &self.gr_status,
        }
    }

    /// `resetQcEvidence`.
    fn reset_evidence(&mut self) {
        self.refresh_status = REFRESH_IDLE.into();
        self.ai_status = AI_IDLE.into();
        self.live_status = LIVE_IDLE.into();
        self.tr_status = SAMPLE_IDLE.into();
        self.gr_status = SAMPLE_IDLE.into();
        self.tr_out = None;
        self.gr_out = None;
    }

    /// `closeQc` / save: drop any running check (its result is never shown) and forget the evidence.
    pub fn cancel(&mut self) {
        if let Some(active) = self.active.take() {
            active.store(false, Ordering::Release);
        }
        self.rx = None;
        self.busy = false;
        self.reset_evidence();
    }

    /// A saved Local AI selection that changed invalidates evidence gathered for the old one.
    pub fn observe(&mut self, saved: &Saved) {
        match &self.ai_key {
            Some(old) if *old != saved.ai_key => {
                self.cancel();
                self.ai_key = Some(saved.ai_key.clone());
            }
            None => self.ai_key = Some(saved.ai_key.clone()),
            _ => {}
        }
    }

    fn show(&mut self, op: Operation, msg: &str) {
        match op {
            Operation::Refresh => self.refresh_status = msg.to_owned(),
            Operation::Translation => self.tr_status = format!("Translation · {msg}"),
            Operation::Grammar => self.gr_status = format!("Grammar · {msg}"),
        }
    }

    /// `runQc`.
    pub fn run(&mut self, cx: &mut PageCx, op: Operation) {
        if self.busy {
            return;
        }
        if op != Operation::Refresh {
            match op {
                Operation::Translation => self.tr_out = None,
                _ => self.gr_out = None,
            }
        }
        self.busy = true;
        self.show(op, if op == Operation::Refresh { "Đang kiểm tra trạng thái…" } else { "Đang chạy mẫu local…" });
        let setup_active = crate::setup::status()["active"].as_bool() == Some(true);
        if setup_active || crate::AI_BUSY.swap(true, Ordering::AcqRel) {
            // Exactly the replies main.rs gives for these two refusals.
            self.busy = false;
            self.handle(op, &json!({"code":"busy"}));
            return;
        }
        let active = Arc::new(AtomicBool::new(true));
        self.active = Some(active.clone());
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let path = cx.controller.core().paths.config.clone();
        let ctx = cx.ctx.clone();
        #[cfg(test)]
        let fake = self.fake;
        let spawned = std::thread::Builder::new().name("sig4a-quick-check".into()).spawn(move || {
            let slot = crate::QuickCheckAiSlot;
            #[cfg(test)]
            let result = match fake {
                Some(f) => f(op),
                None => crate::quick_check::execute(op, &path, &active),
            };
            #[cfg(not(test))]
            let result = crate::quick_check::execute(op, &path, &active);
            drop(slot);
            let _ = tx.send((op, result));
            ctx.request_repaint();
        });
        if spawned.is_err() {
            crate::AI_BUSY.store(false, Ordering::Release);
            self.busy = false;
            self.rx = None;
            self.handle(op, &json!({"code":"internal"}));
        }
    }

    fn poll(&mut self) {
        let Some(rx) = &self.rx else { return };
        let Ok((op, result)) = rx.try_recv() else { return };
        let live = self.active.as_ref().is_some_and(|a| a.load(Ordering::Acquire));
        self.rx = None;
        self.active = None;
        self.busy = false;
        if live {
            self.handle(op, &result);
        } else {
            self.reset_evidence();
        }
    }

    /// Result mapping of `runQc` in ui.html.
    fn handle(&mut self, op: Operation, result: &Value) {
        if result.is_null() {
            self.show(op, "Kết quả không còn hiệu lực. Thử lại nếu cần.");
            return;
        }
        let code = result["code"].as_str().unwrap_or("");
        if op == Operation::Refresh {
            if let Some(helper) = result["helper"].as_bool() {
                self.live_status = if helper {
                    "Đã thấy bộ chạy trong gói. Chưa thử thiết bị hoặc nhận dạng.".into()
                } else {
                    "Thiếu bộ chạy Live Translate. Dùng gói ZIP đầy đủ của Sig4a.".into()
                };
            }
            if code == "inventory" {
                self.ai_status = if result["listed"].as_bool() == Some(true) {
                    "Ollama phản hồi và có model đã chọn trong danh sách. Chưa chạy mẫu.".into()
                } else {
                    "Ollama phản hồi; không thấy model đã chọn trong danh sách.".into()
                };
                self.refresh_status = "Vừa kiểm tra.".into();
            } else {
                self.ai_status = if code == "unsupported_selection" {
                    "Không kiểm tra danh sách: Làm mới chỉ hỗ trợ Ollama chính thức ở cổng mặc định.".into()
                } else {
                    reason(code).unwrap_or("Không xác minh được Local AI.").into()
                };
                self.refresh_status = "Đã làm mới; có trạng thái chưa xác minh.".into();
            }
            return;
        }
        let ok = code == "match";
        let mismatch = code == "mismatch";
        let ms = result["ms"].as_f64().filter(|m| m.is_finite()).map(|m| format!(" · {:.2} giây", m / 1000.0)).unwrap_or_default();
        let head = if ok {
            "Mẫu khớp. Ollama báo Cloud đã tắt."
        } else if mismatch {
            "Có phản hồi, mẫu chưa khớp; xem kết quả."
        } else {
            reason(code).unwrap_or("Không xác minh được mẫu.")
        };
        self.show(op, &format!("{head}{ms}"));
        if ok || mismatch {
            if let Some(preview) = result["preview"].as_str() {
                match op {
                    Operation::Translation => self.tr_out = Some(preview.to_owned()),
                    _ => self.gr_out = Some(preview.to_owned()),
                }
            }
        }
    }

    /// Returns the destination the user asked to open: a page id or a Settings tab id.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PageCx, saved: &Saved) -> Option<&'static str> {
        self.poll();
        let mut go = None;
        ui.horizontal_wrapped(|ui| {
            if button(ui, !self.busy, "Làm mới trạng thái") {
                self.run(cx, Operation::Refresh);
            }
            hint(ui, self.refresh_status.clone());
        });
        ui.add_space(6.0);

        let avail = ui.available_width();
        let gap = 10.0;
        let cols = (((avail + gap) / (260.0 + gap)).floor() as usize).clamp(1, 3);
        let w = (avail - gap * (cols as f32 - 1.0)) / cols as f32;
        let (ai_cfg, notify) = (
            format!("Đã lưu: {} · {}", saved.provider, if saved.model.is_empty() { "Chưa có model trong cấu hình" } else { saved.model.as_str() }),
            if saved.notify {
                let kinds: Vec<&str> = [(saved.warn, "Cảnh báo"), (saved.block, "Ngưỡng chặn")].into_iter().filter(|(on, _)| *on).map(|(_, n)| n).collect();
                format!("Đang bật trong Sig4a · {}", if kinds.is_empty() { "Chưa chọn loại".to_owned() } else { kinds.join(" / ") })
            } else {
                "Đang tắt trong Sig4a.".to_owned()
            },
        );
        let mut cards: Vec<CardFn<'_>> = Vec::new();
        let ai_status = self.ai_status.clone();
        let live_status = self.live_status.clone();
        let shortcuts = saved.shortcuts.clone();
        cards.push(Box::new(move |ui, go| {
            ui.label(RichText::new("Local AI").strong());
            hint(ui, ai_cfg);
            hint(ui, ai_status);
            if button(ui, true, "Mở Local AI") {
                *go = Some("localai");
            }
        }));
        cards.push(Box::new(move |ui, go| {
            ui.label(RichText::new("Live Translate").strong());
            hint(ui, live_status);
            if button(ui, true, "Mở Live Translate") {
                *go = Some("live");
            }
        }));
        cards.push(Box::new(move |ui, go| {
            ui.label(RichText::new("Thông báo Windows").strong());
            hint(ui, notify);
            hint(ui, "Chưa xác minh Windows hiển thị thông báo.");
            if button(ui, true, "Mở Cảnh báo") {
                *go = Some("alerts");
            }
        }));
        cards.push(Box::new(move |ui, go| {
            ui.label(RichText::new("Hook CLI").strong());
            hint(ui, "Chưa xác minh chạy từ CLI. Xem cấu hình từng profile trong Hook CLI.");
            if button(ui, true, "Mở Hook CLI") {
                *go = Some("hooks");
            }
        }));
        cards.push(Box::new(move |ui, go| {
            ui.label(RichText::new("Phím tắt").strong());
            hint(ui, "Cấu hình đã lưu · chưa thử tổ hợp trong Windows.");
            for (name, chord) in shortcuts.iter().flatten() {
                hint(ui, format!("• {name}: {}", if chord.is_empty() { "Chưa gán" } else { chord.as_str() }));
            }
            if button(ui, true, "Mở Phím tắt") {
                *go = Some("shortcuts");
            }
        }));
        grid(ui, cols, w, gap, cards, &mut go);
        ui.add_space(8.0);

        let busy = self.busy;
        let mut run = None;
        ui.label(RichText::new("Mẫu thử Local AI").small().color(theme::DIM));
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let sw = ((avail - gap) / 2.0).clamp(220.0, avail.max(220.0));
            for (op, title, sample, label, status, out) in [
                (Operation::Translation, "Translation", "Mẫu Anh → Việt: “The robot has two blue boxes.”", "Thử Translation", self.tr_status.clone(), self.tr_out.clone()),
                (Operation::Grammar, "Grammar", "Mẫu: “Every morning the robot carry two blue boxes.”", "Thử Grammar", self.gr_status.clone(), self.gr_out.clone()),
            ] {
                ui.allocate_ui_with_layout(egui::vec2(sw, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_width(sw);
                    card(ui, None, |ui| {
                        ui.label(RichText::new(title).strong());
                        hint(ui, sample);
                        if button(ui, !busy, label) {
                            run = Some(op);
                        }
                        hint(ui, status);
                        if let Some(out) = out {
                            ui.add(egui::Label::new(RichText::new(out).color(theme::FG)).wrap());
                        }
                    });
                });
            }
        });
        if let Some(op) = run {
            self.run(cx, op);
        }
        ui.add_space(6.0);
        hint(ui, "Mẫu có sẵn, không dùng văn bản hay prompt riêng của bạn. Kết quả chỉ áp dụng cho câu thử này.");
        egui::CollapsingHeader::new(RichText::new("Nếu Ollama chưa báo tắt Cloud").size(12.0).color(theme::DIM)).show(ui, |ui| {
            hint(
                ui,
                "Trong PowerShell, đặt $env:OLLAMA_NO_CLOUD='1' trước khi tự khởi động Ollama bằng `ollama serve`. Chỉ cần làm khi bạn muốn dùng mẫu thử; nếu Ollama đang chạy sẵn, hãy tự thoát phiên đó trước. Sig4a không đổi biến, cài tải hoặc khởi động lại Ollama.",
            );
        });
        if self.busy {
            cx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        go
    }
}

type CardFn<'a> = Box<dyn FnOnce(&mut Ui, &mut Option<&'static str>) + 'a>;

fn grid(ui: &mut Ui, cols: usize, w: f32, gap: f32, cards: Vec<CardFn<'_>>, go: &mut Option<&'static str>) {
    let mut it = cards.into_iter().peekable();
    while it.peek().is_some() {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for _ in 0..cols {
                let Some(f) = it.next() else { break };
                ui.allocate_ui_with_layout(egui::vec2(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_width(w);
                    card(ui, None, |ui| f(ui, go));
                });
            }
        });
        ui.add_space(gap - 4.0);
    }
}
