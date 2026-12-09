//! Settings > Phím tắt: five chord fields (typed, like ui.html, or captured with the key-chord recorder) saved
//! through the same `shortcut_save` call as the WebView page (the tray validates and registers them).

use super::form::{button, hint, primary_button, status_text};
use super::super::PageCx;
use crate::native::theme;
use egui::{Key, Modifiers, RichText, Ui};
use serde_json::{json, Value};

/// Order and labels of `shortcutNames` in ui.html (`KEYS` of `cu_core::hotkeys`).
pub const NAMES: [(&str, &str); 5] =
    [("toolbox", "Mở Tool Box"), ("grammar", "Grammar"), ("translation", "Translate"), ("ocr", "OCR"), ("live", "Live Translate")];

pub const HINT: &str = "Nhập Ctrl hoặc Alt, tùy chọn thêm Shift, và một phím A–Z, 0–9 hoặc F1–F11. Ví dụ: Ctrl+Alt+O. Để trống để tắt.";

/// What one key press means to the recorder.
#[derive(Debug, PartialEq, Eq)]
pub enum Capture {
    /// A valid chord in canonical `Ctrl+Alt+Shift+Key` form (what `cu_core::hotkeys::Chord::label` writes).
    Chord(String),
    /// A supported key without Ctrl or Alt: refused (the tray would never register it).
    NeedModifier,
    /// A key outside A-Z, 0-9, F1-F11.
    Unsupported,
    /// Esc: stop recording and keep the old text.
    Cancel,
    /// Backspace/Delete alone: clear the field (= disabled).
    Clear,
}

/// Port of the grammar in `cu_core::hotkeys::Chord::parse`, applied to a pressed key.
pub fn capture(key: Key, mods: Modifiers) -> Capture {
    if !mods.ctrl && !mods.alt && !mods.shift {
        match key {
            Key::Escape => return Capture::Cancel,
            Key::Backspace | Key::Delete => return Capture::Clear,
            _ => {}
        }
    }
    let name = key.name();
    let vk = if name.len() == 1 && name.as_bytes()[0].is_ascii_alphanumeric() {
        Some(u32::from(name.to_ascii_uppercase().as_bytes()[0]))
    } else if let Some(n) = name.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
        (1..=11).contains(&n).then_some(0x6f + n)
    } else {
        None
    };
    let Some(vk) = vk else { return Capture::Unsupported };
    if !mods.ctrl && !mods.alt {
        return Capture::NeedModifier;
    }
    let mut bits = 0;
    if mods.alt {
        bits |= 1;
    }
    if mods.ctrl {
        bits |= 2;
    }
    if mods.shift {
        bits |= 4;
    }
    Capture::Chord(cu_core::hotkeys::Chord { mods: bits, vk }.label())
}

#[derive(Default)]
pub struct Shortcuts {
    pub fields: [String; 5],
    loaded: bool,
    /// `(code, message)` as `shortcutStatus` (`code` is the `data-state`).
    pub status: Option<(String, String)>,
    /// Index of the field being recorded.
    pub recording: Option<usize>,
    note: String,
}

impl Shortcuts {
    /// Fill the fields from `state()["shortcuts"]` once (ui.html `applyShortcuts` on first apply).
    pub fn load(&mut self, shortcuts: &Value) {
        if self.loaded || !shortcuts.is_object() {
            return;
        }
        self.loaded = true;
        self.apply(shortcuts);
    }

    fn apply(&mut self, bindings: &Value) {
        for (i, (key, _)) in NAMES.iter().enumerate() {
            if let Some(label) = bindings.get(*key).and_then(Value::as_str) {
                self.fields[i] = label.to_owned();
            }
        }
    }

    fn set(&mut self, code: &str, message: impl Into<String>) {
        let message = message.into();
        self.status = if code.is_empty() && message.is_empty() { None } else { Some((code.to_owned(), message)) };
    }

    /// `loadShortcutStatus`: only while nothing more specific (saved, duplicate, ...) is shown.
    pub fn refresh_status(&mut self, cx: &mut PageCx) {
        if let Some((code, _)) = &self.status {
            if !matches!(code.as_str(), "unavailable" | "tray") {
                return;
            }
        }
        match cx.controller.call("shortcut_status", &[]) {
            Ok(state) => {
                let unavailable = state["unavailable"].as_u64().unwrap_or(0);
                match state["code"].as_str() {
                    Some("ok") if unavailable != 0 => {
                        let names: Vec<&str> = NAMES.iter().enumerate().filter(|(i, _)| unavailable & (1 << i) != 0).map(|(_, (_, n))| *n).collect();
                        self.set("unavailable", format!("Windows chưa đăng ký được: {}. Tổ hợp có thể đang được ứng dụng khác sử dụng.", names.join(", ")));
                    }
                    Some("disabled" | "tray") => self.set("tray", "Hãy mở SIG4A trong khay hệ thống để quản lý phím tắt."),
                    _ => self.set("", ""),
                }
            }
            Err(_) => self.set("tray", "Hãy mở SIG4A trong khay hệ thống để quản lý phím tắt."),
        }
    }

    /// `saveShortcuts`.
    pub fn save(&mut self, cx: &mut PageCx) {
        let mut bindings = serde_json::Map::new();
        for (i, (key, _)) in NAMES.iter().enumerate() {
            bindings.insert((*key).to_owned(), json!(self.fields[i]));
        }
        match cx.controller.call("shortcut_save", &[Value::Object(bindings)]) {
            Ok(result) => {
                let action = result["action"].as_str().and_then(|a| NAMES.iter().find(|(k, _)| *k == a)).map_or("", |(_, n)| *n);
                match result["code"].as_str().unwrap_or("") {
                    "ok" => {
                        self.apply(&result["bindings"]);
                        self.set("saved", "Đã lưu và áp dụng phím tắt.");
                    }
                    "duplicate" => self.set("duplicate", format!("Phím tắt bị trùng: {action}.")),
                    "invalid" => self.set("invalid", format!("Tổ hợp phím không hợp lệ: {action}.")),
                    "conflict" => self.set("conflict", format!("Windows không đăng ký được phím tắt cho {action}. Có thể tổ hợp này đang được ứng dụng khác sử dụng.")),
                    "io" => self.set("io", "Không lưu được phím tắt. Các phím tắt cũ vẫn được giữ."),
                    _ => self.set("tray", "Hãy mở SIG4A trong khay hệ thống và kiểm tra lại."),
                }
            }
            Err(_) => self.set("tray", "Không nhận được phản hồi từ khay hệ thống. Kiểm tra lại trước khi thử lưu."),
        }
    }

    /// While recording, swallow key presses (so Tab/Esc/Backspace do not leak into egui) and apply the first
    /// meaningful one to the field being recorded.
    fn record(&mut self, ctx: &egui::Context) {
        let Some(index) = self.recording else { return };
        let mut done = None;
        ctx.input_mut(|i| {
            i.events.retain(|e| {
                let egui::Event::Key { key, pressed, modifiers, repeat, .. } = e else { return true };
                if *pressed && !*repeat && done.is_none() {
                    match capture(*key, *modifiers) {
                        Capture::Chord(c) => done = Some(Some(c)),
                        Capture::Cancel => done = Some(None),
                        Capture::Clear => done = Some(Some(String::new())),
                        Capture::NeedModifier => self.note = "Cần giữ Ctrl hoặc Alt cùng phím.".into(),
                        Capture::Unsupported => self.note = "Chỉ hỗ trợ phím A–Z, 0–9 hoặc F1–F11.".into(),
                    }
                }
                false
            });
        });
        if let Some(result) = done {
            if let Some(text) = result {
                self.fields[index] = text;
            }
            self.recording = None;
            self.note.clear();
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PageCx) {
        self.record(ui.ctx());
        hint(ui, HINT);
        ui.add_space(6.0);
        for (i, (_, label)) in NAMES.iter().enumerate() {
            ui.vertical(|ui| {
                let l = ui.label(RichText::new(*label).size(12.0).color(theme::DIM));
                ui.horizontal(|ui| {
                    let recording = self.recording == Some(i);
                    let text = &mut self.fields[i];
                    let edit = egui::TextEdit::singleline(text).desired_width(200.0).char_limit(40).interactive(!recording);
                    ui.add(edit).labelled_by(l.id);
                    let caption = if recording { "Đang ghi… (Esc để hủy)" } else { "Ghi phím" };
                    let rec = ui.add(egui::Button::new(RichText::new(caption).color(if recording { cx.theme.accent } else { theme::FG })));
                    rec.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Ghi phím {label}")));
                    if rec.clicked() {
                        self.recording = if recording { None } else { Some(i) };
                        self.note.clear();
                    }
                    if button(ui, !recording && !self.fields[i].is_empty(), "Xóa") {
                        self.fields[i].clear();
                    }
                });
            });
            ui.add_space(2.0);
        }
        if self.recording.is_some() {
            let note = if self.note.is_empty() { "Nhấn tổ hợp phím muốn gán." } else { self.note.as_str() };
            status_text(ui, note, cx.theme.accent);
        }
        ui.add_space(4.0);
        if primary_button(ui, cx.theme, true, "Lưu phím tắt") {
            self.recording = None;
            self.save(cx);
        }
        if let Some((code, message)) = self.status.clone() {
            let color = match code.as_str() {
                "saved" => theme::OK,
                "unavailable" | "tray" => theme::WARN,
                _ => theme::BAD,
            };
            status_text(ui, message, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL_ALT: Modifiers = Modifiers { alt: true, ctrl: true, shift: false, mac_cmd: false, command: true };

    #[test]
    fn recorder_produces_canonical_chords() {
        assert_eq!(capture(Key::O, CTRL_ALT), Capture::Chord("Ctrl+Alt+O".into()));
        assert_eq!(capture(Key::F11, Modifiers::ALT), Capture::Chord("Alt+F11".into()));
        assert_eq!(capture(Key::Num9, Modifiers { shift: true, ..CTRL_ALT }), Capture::Chord("Ctrl+Alt+Shift+9".into()));
        // The result must be accepted by the real parser.
        let Capture::Chord(label) = capture(Key::G, Modifiers::CTRL) else { panic!() };
        assert!(cu_core::hotkeys::Chord::parse(&label).unwrap().is_some());
    }

    #[test]
    fn recorder_refuses_what_the_tray_would_refuse() {
        assert_eq!(capture(Key::Q, Modifiers::NONE), Capture::NeedModifier);
        assert_eq!(capture(Key::Q, Modifiers::SHIFT), Capture::NeedModifier);
        assert_eq!(capture(Key::F12, Modifiers::ALT), Capture::Unsupported);
        assert_eq!(capture(Key::ArrowUp, Modifiers::ALT), Capture::Unsupported);
        assert_eq!(capture(Key::Escape, Modifiers::NONE), Capture::Cancel);
        assert_eq!(capture(Key::Backspace, Modifiers::NONE), Capture::Clear);
    }
}
