//! Cài đặt: native port of the settings area of ui.html. Horizontal sub-tabs Chung, Widget, Cảnh báo, Hook CLI,
//! OCR Popup, Phím tắt and Kiểm tra nhanh, one "Lưu cài đặt" button for the config-backed tabs.
//!
//! Save semantics are ui.html's: the Widget tab applies as you edit (450 ms debounce for typing), everything else is
//! written by "Lưu cài đặt", which sends only the fields that differ from what was last loaded or saved (`save()`
//! against `settingsBaseline`). Shortcuts have their own "Lưu phím tắt"; Local AI lives on its own page.

#[cfg(test)]
#[path = "settings_fixture.rs"]
pub(super) mod fixture;
#[path = "settings_form.rs"]
pub(super) mod form;
#[path = "settings_qc.rs"]
mod qc;
#[path = "settings_shortcuts.rs"]
mod shortcuts;

use super::{Page, PageCx};
use crate::native::theme;
use egui::{RichText, Ui};
use egui_phosphor::regular as ph;
use form::{button, card, hint, number_field, parse_int, primary_button, select_field, status_text, text_of, truthy};
use serde_json::{json, Map, Value};
use std::time::{Duration, Instant};

/// `#t-*` tabs of ui.html, in order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    General,
    Widget,
    Alerts,
    Hooks,
    OcrPopup,
    Shortcuts,
    QuickCheck,
}

impl Tab {
    const ALL: [Tab; 7] = [Tab::General, Tab::Widget, Tab::Alerts, Tab::Hooks, Tab::OcrPopup, Tab::Shortcuts, Tab::QuickCheck];

    fn label(self) -> &'static str {
        match self {
            Tab::General => "Chung",
            Tab::Widget => "Widget",
            Tab::Alerts => "Cảnh báo",
            Tab::Hooks => "Hook CLI",
            Tab::OcrPopup => "OCR Popup",
            Tab::Shortcuts => "Phím tắt",
            Tab::QuickCheck => "Kiểm tra nhanh",
        }
    }

    /// The `openQcDestination` ids that are tabs rather than pages.
    fn from_id(id: &str) -> Option<Tab> {
        match id {
            "alerts" => Some(Tab::Alerts),
            "hooks" => Some(Tab::Hooks),
            "shortcuts" => Some(Tab::Shortcuts),
            _ => None,
        }
    }
}

const DEBOUNCE: Duration = Duration::from_millis(450);

/// Values of the form controls as text, like the `<input>` elements of ui.html.
#[derive(Default, Clone, PartialEq, Debug)]
pub struct Draft {
    pub interval: String,
    pub warn: String,
    pub block: String,
    pub wsize: String,
    pub wfont: String,
    pub wopac: String,
    pub wmax: String,
    pub wstyle: String,
    pub wlabel: String,
    pub wtheme: String,
    pub wsort: String,
    pub block_enabled: bool,
    pub wen: bool,
    pub autostart: bool,
    pub token_refresh: bool,
    pub ocr_topmost: bool,
    pub wplate: bool,
    pub show_label: bool,
    pub show_5h: bool,
    pub show_7d: bool,
    pub reset5: bool,
    pub reset7: bool,
    pub tooltip: bool,
    pub notify: bool,
    pub notify_warn: bool,
    pub notify_block: bool,
}

impl Draft {
    /// `apply(s)` of ui.html (first load).
    pub fn from_config(cfg: &Map<String, Value>) -> Draft {
        let on = |k: &str, d: bool| cfg.get(k).map_or(d, |v| truthy(Some(v)));
        let or = |k: &str, d: &str| {
            let v = text_of(cfg.get(k));
            if v.is_empty() || v == "0" {
                d.to_owned()
            } else {
                v
            }
        };
        let reset_master = on("widget_reset", true);
        let sel = |k: &str, d: &str| cfg.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(d).to_owned();
        Draft {
            interval: text_of(cfg.get("interval_sec")),
            warn: text_of(cfg.get("warn_pct")),
            block: text_of(cfg.get("block_pct")),
            wsize: text_of(cfg.get("widget_size")),
            wfont: or("widget_font", "100"),
            wopac: or("widget_opacity", "100"),
            wmax: {
                let v = text_of(cfg.get("widget_max_cells"));
                if v.is_empty() {
                    "0".into()
                } else {
                    v
                }
            },
            wstyle: sel("widget_style", "rings"),
            wlabel: sel("widget_label", "alias"),
            wtheme: sel("widget_theme", "auto"),
            wsort: sel("widget_sort", "config"),
            block_enabled: on("block_enabled", false),
            wen: on("widget_enabled", false),
            autostart: on("autostart", false),
            token_refresh: cfg.get("token_refresh").is_none_or(|v| *v != json!(false)),
            ocr_topmost: cfg.get("ocr_popup_always_on_top").is_none_or(|v| *v != json!(false)),
            wplate: on("widget_plate", false),
            show_label: on("widget_show_label", true),
            show_5h: on("widget_show_5h", true),
            show_7d: on("widget_show_7d", true),
            reset5: reset_master && on("widget_show_reset5", true),
            reset7: reset_master && on("widget_show_reset7", true),
            tooltip: on("widget_tooltip", true),
            notify: on("notify_enabled", false),
            notify_warn: on("notify_warn", false),
            notify_block: on("notify_block", false),
        }
    }
}

/// One account row of "Tên riêng cho từng account".
#[derive(Clone, Debug)]
pub struct ProfileRow {
    pub name: String,
    pub alias: String,
    pub show: bool,
}

#[derive(Default)]
struct DiagPreview {
    text: Option<String>,
    status: String,
}

pub struct Settings {
    tab: Tab,
    loaded: bool,
    draft: Draft,
    /// `settingsBaseline`: what the file is known to hold for every field this page writes.
    baseline: Map<String, Value>,
    /// Built once from the first cache that lists accounts (`labelsBuilt`).
    profiles: Option<Vec<ProfileRow>>,
    seed_aliases: Map<String, Value>,
    seed_hidden: Vec<String>,
    autosave_at: Option<Instant>,
    hook_status: String,
    diag: DiagPreview,
    shortcuts: shortcuts::Shortcuts,
    qc: qc::Qc,
    qc_saved: qc::Saved,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            tab: Tab::General,
            loaded: false,
            draft: Draft::default(),
            baseline: Map::new(),
            profiles: None,
            seed_aliases: Map::new(),
            seed_hidden: Vec::new(),
            autosave_at: None,
            hook_status: String::new(),
            diag: DiagPreview::default(),
            shortcuts: shortcuts::Shortcuts::default(),
            qc: qc::Qc::default(),
            qc_saved: qc::Saved::default(),
        }
    }
}

impl Settings {
    /// Load the form from the saved config once, and build the account rows once a cache lists accounts.
    fn sync(&mut self, state: &Value) {
        if !self.loaded {
            if let Some(cfg) = state["cfg"].as_object() {
                self.draft = Draft::from_config(cfg);
                self.loaded = true;
                self.baseline = self.collect();
            }
        }
        self.shortcuts.load(&state["shortcuts"]);
        if self.loaded && self.profiles.is_none() {
            if let Some(profiles) = state["cache"]["profiles"].as_object() {
                let cfg = state["cfg"].as_object();
                self.seed_aliases = cfg.and_then(|c| c.get("aliases")).and_then(Value::as_object).cloned().unwrap_or_default();
                self.seed_hidden = cfg
                    .and_then(|c| c.get("widget_hidden"))
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
                    .unwrap_or_default();
                self.profiles = Some(
                    profiles
                        .keys()
                        .map(|n| ProfileRow {
                            name: n.clone(),
                            alias: self.seed_aliases.get(n).and_then(Value::as_str).unwrap_or("").to_owned(),
                            show: !self.seed_hidden.contains(n),
                        })
                        .collect(),
                );
                let extra = self.collect_profiles();
                self.baseline.extend(extra);
            }
        }
        self.qc_saved = qc::Saved::from_state(state);
        self.qc.observe(&self.qc_saved);
    }

    /// `collectWidgetProfiles`.
    fn collect_profiles(&self) -> Map<String, Value> {
        let mut out = Map::new();
        let Some(rows) = &self.profiles else { return out };
        let mut aliases = self.seed_aliases.clone();
        let mut hidden = self.seed_hidden.clone();
        for row in rows {
            let alias = row.alias.trim();
            if alias.is_empty() {
                aliases.shift_remove(&row.name);
            } else {
                aliases.insert(row.name.clone(), json!(alias));
            }
            if row.show {
                hidden.retain(|h| *h != row.name);
            } else if !hidden.contains(&row.name) {
                hidden.push(row.name.clone());
            }
        }
        out.insert("aliases".into(), Value::Object(aliases));
        out.insert("widget_hidden".into(), json!(hidden));
        out
    }

    /// `collectSettings`: every value the form can write, normalised.
    pub fn collect(&self) -> Map<String, Value> {
        let d = &self.draft;
        let n = |s: &str| parse_int(s).filter(|v| *v != 0);
        let mut m = Map::new();
        let mut put = |k: &str, v: Value| {
            m.insert(k.to_owned(), v);
        };
        put("interval_sec", json!(n(&d.interval).unwrap_or(180).max(90)));
        put("warn_pct", json!(n(&d.warn).unwrap_or(80)));
        put("block_pct", json!(n(&d.block).unwrap_or(95)));
        put("widget_label", json!(d.wlabel));
        put("widget_font", json!(n(&d.wfont).unwrap_or(100).clamp(80, 150)));
        put("widget_opacity", json!(n(&d.wopac).unwrap_or(100).clamp(30, 100)));
        put("widget_theme", json!(d.wtheme));
        put("widget_plate", json!(d.wplate));
        put("widget_show_label", json!(d.show_label));
        put("widget_show_5h", json!(d.show_5h));
        put("widget_show_7d", json!(d.show_7d));
        put("widget_show_reset5", json!(d.reset5));
        put("widget_show_reset7", json!(d.reset7));
        put("widget_reset", json!(d.reset5 || d.reset7));
        put("widget_tooltip", json!(d.tooltip));
        put("widget_sort", json!(d.wsort));
        put("widget_max_cells", json!(parse_int(&d.wmax).unwrap_or(0).clamp(0, 60)));
        for (k, v) in self.collect_profiles() {
            put(&k, v);
        }
        put("block_enabled", json!(d.block_enabled));
        put("widget_size", json!(n(&d.wsize).unwrap_or(36).clamp(24, 64)));
        put("widget_style", json!(d.wstyle));
        put("widget_enabled", json!(d.wen));
        put("ocr_popup_always_on_top", json!(d.ocr_topmost));
        put("autostart", json!(d.autostart));
        put("token_refresh", json!(d.token_refresh));
        put("notify_enabled", json!(d.notify));
        put("notify_warn", json!(d.notify_warn));
        put("notify_block", json!(d.notify_block));
        m
    }

    /// `save(quiet)`: write only what changed. Returns whether the file now holds the form.
    pub fn save(&mut self, cx: &mut PageCx, quiet: bool) -> bool {
        self.autosave_at = None;
        let current = self.collect();
        let patch: Map<String, Value> = current.iter().filter(|(k, v)| self.baseline.get(*k) != Some(*v)).map(|(k, v)| (k.clone(), v.clone())).collect();
        let mut ok = true;
        if !patch.is_empty() {
            // A running Quick Check result would describe a configuration that no longer exists.
            self.qc.cancel();
            ok = cx.save_config(Value::Object(patch.clone()));
        }
        if ok {
            self.baseline.extend(patch);
            if !quiet {
                self.write_back(&current);
            }
        }
        if !quiet || !ok {
            cx.toast(if ok { "Đã lưu cài đặt" } else { "Không lưu được cài đặt" });
        }
        ok
    }

    /// After an explicit save show what was actually stored (clamped numbers).
    fn write_back(&mut self, saved: &Map<String, Value>) {
        let num = |k: &str| saved.get(k).map(Value::to_string).unwrap_or_default();
        self.draft.interval = num("interval_sec");
        self.draft.warn = num("warn_pct");
        self.draft.block = num("block_pct");
        self.draft.wfont = num("widget_font");
        self.draft.wopac = num("widget_opacity");
        self.draft.wsize = num("widget_size");
        self.draft.wmax = num("widget_max_cells");
    }

    fn change_tab(&mut self, cx: &mut PageCx, tab: Tab) {
        if tab == self.tab {
            return;
        }
        if self.autosave_at.is_some() {
            self.save(cx, true);
        }
        if self.tab == Tab::QuickCheck {
            self.qc.cancel();
        }
        if self.tab == Tab::General {
            self.diag = DiagPreview::default();
        }
        self.tab = tab;
        match tab {
            Tab::Shortcuts => self.shortcuts.refresh_status(cx),
            Tab::Hooks => self.refresh_hooks(cx),
            _ => {}
        }
    }

    /// `hookStatus`.
    fn refresh_hooks(&mut self, cx: &mut PageCx) {
        if let Ok(Value::Array(list)) = cx.controller.call("hook_status", &[]) {
            let ok = list.iter().filter(|x| x[1] == json!(true)).count();
            let broken = list.iter().any(|x| x[1].is_null());
            self.hook_status = format!("hook: đã cài {ok}/{} profile{}", list.len(), if broken { " (có file settings lỗi)" } else { "" });
        }
    }

    /// `hook('install' | 'uninstall')`.
    fn run_hook(&mut self, cx: &mut PageCx, install: bool) {
        if let Ok(Value::Array(rows)) = cx.controller.call(if install { "hook_install" } else { "hook_uninstall" }, &[]) {
            let text: Vec<String> = rows.iter().map(|r| format!("{}: {}", text_of(r.get(0)), text_of(r.get(1)))).collect();
            cx.toast(text.join(" · "));
        }
        self.refresh_hooks(cx);
    }

    fn touch(&mut self, immediate: bool) {
        self.autosave_at = Some(Instant::now() + if immediate { Duration::ZERO } else { DEBOUNCE });
    }

    fn general(&mut self, ui: &mut Ui, cx: &mut PageCx) {
        number_field(ui, "Refresh (giây, tối thiểu 90)", &mut self.draft.interval);
        ui.checkbox(&mut self.draft.autostart, "Chạy cùng Windows (ẩn ở tray)");
        ui.checkbox(&mut self.draft.token_refresh, "Tự làm mới token hết hạn").on_hover_text("Tự làm mới phiên đăng nhập bằng refresh token đã lưu");
        ui.add_space(8.0);
        card(ui, None, |ui| {
            ui.label(RichText::new("Báo cáo chẩn đoán").strong());
            hint(ui, "Chỉ gồm thông tin bản chạy và lịch sử cài Local AI của cửa sổ này, không kiểm tra trạng thái hiện tại. Không có tài khoản, đường dẫn, nhật ký, prompt hay nội dung của bạn. Không tự gửi báo cáo. Xem trước khi chia sẻ.");
            ui.horizontal_wrapped(|ui| {
                if button(ui, true, "Xem báo cáo") {
                    self.diag = DiagPreview::default();
                    match crate::diagnostics_export::preview().ok().and_then(|v| serde_json::to_string_pretty(&v).ok()).filter(|t| t.len() <= 4096) {
                        Some(text) => {
                            self.diag = DiagPreview { text: Some(text), status: "Báo cáo chưa được sao chép hay gửi đi.".into() };
                        }
                        None => self.diag.status = "Không tạo được báo cáo. Thử lại.".into(),
                    }
                }
                if button(ui, self.diag.text.is_some(), "Sao chép JSON") {
                    if let Some(text) = &self.diag.text {
                        ui.ctx().copy_text(text.clone());
                        self.diag.status = "Đã sao chép JSON.".into();
                    }
                }
                if button(ui, self.diag.text.is_some() || !self.diag.status.is_empty(), "Xóa xem trước") {
                    self.diag = DiagPreview::default();
                }
            });
            if let Some(text) = &self.diag.text {
                let mut shown: &str = text;
                ui.add(egui::TextEdit::multiline(&mut shown).font(egui::TextStyle::Monospace).desired_rows(10).desired_width(f32::INFINITY));
            }
            hint(ui, "Xóa xem trước không thu hồi nội dung đã yêu cầu sao chép.");
            if !self.diag.status.is_empty() {
                status_text(ui, self.diag.status.clone(), theme::DIM);
            }
        });
        let _ = cx;
    }

    fn alerts(&mut self, ui: &mut Ui, cx: &mut PageCx) {
        ui.horizontal_wrapped(|ui| {
            number_field(ui, "Cảnh báo ở %", &mut self.draft.warn);
            number_field(ui, "Ngưỡng chặn ở % (chỉ áp dụng khi hook hoạt động)", &mut self.draft.block);
        });
        ui.checkbox(&mut self.draft.notify, "Hiện thông báo (toast)");
        ui.checkbox(&mut self.draft.notify_warn, "…khi gần hết (cảnh báo)");
        ui.checkbox(&mut self.draft.notify_block, "…khi chạm ngưỡng chặn");
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if button(ui, true, "Gửi thử thông báo") {
                let _ = cx.controller.call("test_notify", &[]);
                cx.toast("đã gửi thông báo thử: xem góc màn hình");
            }
            hint(ui, "Mỗi chu kỳ 5h / 7d chỉ báo một lần, không lặp lại.");
        });
    }

    fn hooks(&mut self, ui: &mut Ui, cx: &mut PageCx, state: &Value) {
        ui.checkbox(&mut self.draft.block_enabled, "Bật chính sách chặn prompt CLI");
        hint(ui, "Chạm ngưỡng không đồng nghĩa với đang chặn. Chính sách cần hook dùng được và cache còn hiệu lực.");
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if button(ui, true, "Cài hook vào các profile") {
                self.run_hook(cx, true);
            }
            if button(ui, true, "Gỡ hook") {
                self.run_hook(cx, false);
            }
            if !self.hook_status.is_empty() {
                hint(ui, self.hook_status.clone());
            }
        });
        if truthy(state.get("usage_policy_pending")) {
            hint(ui, "Chính sách đã lưu khác cache hiện hành. Hook vẫn dùng cache cho đến lần cập nhật tiếp theo.");
        }
    }

    fn ocr_popup(&mut self, ui: &mut Ui) {
        ui.checkbox(&mut self.draft.ocr_topmost, "Giữ popup OCR nổi khi bấm ra ngoài");
        hint(ui, "Mặc định bật. Khi tắt, cửa sổ khác có thể che popup OCR. Thay đổi áp dụng từ lần chụp tiếp theo.");
    }

    /// Returns `true` when something changed that applies immediately.
    fn widget(&mut self, ui: &mut Ui, cx: &mut PageCx) -> (bool, bool) {
        let (mut text, mut discrete) = (false, false);
        discrete |= ui.checkbox(&mut self.draft.wen, "Hiện widget trên taskbar").changed();
        ui.horizontal_wrapped(|ui| {
            text |= number_field(ui, "Widget: cỡ vòng (px)", &mut self.draft.wsize);
            discrete |= select_field(
                ui,
                "Kiểu widget (hoặc chuột phải widget → Next style)",
                "wstyle",
                &mut self.draft.wstyle,
                &[("rings", "Vòng tròn"), ("bars", "Thanh ngang"), ("cards", "Thẻ số lớn"), ("segments", "Ô vuông (terminal)"), ("arc", "Đồng hồ bán nguyệt")],
                200.0,
            );
        });
        ui.horizontal_wrapped(|ui| {
            if button(ui, true, "Mở khoá widget (kéo / resize / xoay)") {
                let _ = cx.controller.call("widget_unlock", &[]);
                cx.toast("widget đã mở khoá: kéo để di chuyển, ổ khoá để khoá lại");
            }
            if button(ui, true, "Reset widget") {
                let _ = cx.controller.call("widget_reset", &[]);
                cx.toast("đã reset widget");
            }
        });
        hint(ui, "Áp dụng ngay khi chỉnh, không cần bấm save.");
        ui.add_space(4.0);
        ui.label(RichText::new("Hiển thị trên widget (bỏ tick để ẩn cho gọn):").color(theme::FG));
        ui.horizontal_wrapped(|ui| {
            let d = &mut self.draft;
            for (value, label) in [
                (&mut d.show_label, "Tên account"),
                (&mut d.show_5h, "Mức dùng 5h"),
                (&mut d.show_7d, "Mức dùng 7d"),
                (&mut d.reset5, "Giờ reset 5h"),
                (&mut d.reset7, "Giờ reset 7d"),
                (&mut d.tooltip, "Rê chuột xem chi tiết"),
            ] {
                discrete |= ui.checkbox(value, label).changed();
            }
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            discrete |= select_field(ui, "Nhãn account", "wlabel", &mut self.draft.wlabel, &[("alias", "Viết tắt (DT, DA, HN…)"), ("short", "Tên ngắn (desk, da, hn…)")], 190.0);
            text |= number_field(ui, "Cỡ chữ (%)", &mut self.draft.wfont);
            text |= number_field(ui, "Độ đậm widget (%)", &mut self.draft.wopac);
        });
        ui.horizontal_wrapped(|ui| {
            discrete |= select_field(ui, "Màu chữ", "wtheme", &mut self.draft.wtheme, &[("auto", "Theo Windows"), ("dark", "Chữ sáng"), ("light", "Chữ tối")], 150.0);
            discrete |= select_field(ui, "Sắp xếp trên widget", "wsort", &mut self.draft.wsort, &[("config", "Theo thứ tự cấu hình"), ("usage", "Dùng nhiều nhất lên đầu")], 210.0);
            text |= number_field(ui, "Số account tối đa (0 = tự vừa màn hình)", &mut self.draft.wmax);
        });
        discrete |= ui.checkbox(&mut self.draft.wplate, "Nền mờ phía sau (dễ đọc hơn trên nền rối)").changed();
        ui.add_space(6.0);
        hint(ui, "Tên riêng cho từng account (để trống = tự động; tên dài sẽ tự co chữ hoặc cắt bằng …) và chọn account nào hiện trên widget:");
        match &mut self.profiles {
            None => hint(ui, "Chưa có tài khoản Claude Usage."),
            Some(rows) => {
                egui::Grid::new("widget_profiles").num_columns(3).spacing([12.0, 4.0]).show(ui, |ui| {
                    for row in rows.iter_mut() {
                        ui.label(RichText::new(&row.name).color(theme::FG));
                        let r = ui.add(egui::TextEdit::singleline(&mut row.alias).hint_text("tự động").char_limit(10).desired_width(120.0));
                        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, format!("Nhãn {}", row.name)));
                        text |= r.changed();
                        discrete |= ui.checkbox(&mut row.show, "hiện").changed();
                        ui.end_row();
                    }
                });
            }
        }
        (text, discrete)
    }

    /// Switch to a tab id or ask the shell for a page (`openQcDestination`).
    fn open(&mut self, cx: &mut PageCx, dest: &'static str) {
        match Tab::from_id(dest) {
            Some(tab) => self.change_tab(cx, tab),
            None => cx.navigate(dest),
        }
    }
}

impl Page for Settings {
    fn id(&self) -> &'static str {
        "settings"
    }

    fn title(&self) -> &str {
        "Cài đặt"
    }

    fn icon(&self) -> &'static str {
        ph::GEAR_SIX
    }

    /// Leaving the page (or hiding the window) flushes a pending widget autosave and drops a running Quick Check.
    fn on_leave(&mut self, cx: &mut PageCx) {
        if self.autosave_at.is_some() {
            self.save(cx, true);
        }
        self.qc.cancel();
        self.shortcuts.recording = None;
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PageCx) {
        let state = cx.state();
        self.sync(&state);
        ui.heading(RichText::new("Cài đặt").color(theme::FG));
        ui.add_space(6.0);

        let mut next = None;
        ui.horizontal_wrapped(|ui| {
            for tab in Tab::ALL {
                if ui.selectable_label(self.tab == tab, tab.label()).clicked() {
                    next = Some(tab);
                }
            }
            if ui.button("Local AI readiness").clicked() {
                cx.navigate("localai");
            }
        });
        if let Some(tab) = next {
            self.change_tab(cx, tab);
        }
        ui.add_space(6.0);

        let mut go = None;
        let (mut text, mut discrete) = (false, false);
        card(ui, None, |ui| match self.tab {
            Tab::General => self.general(ui, cx),
            Tab::Widget => (text, discrete) = self.widget(ui, cx),
            Tab::Alerts => self.alerts(ui, cx),
            Tab::Hooks => self.hooks(ui, cx, &state),
            Tab::OcrPopup => self.ocr_popup(ui),
            Tab::Shortcuts => self.shortcuts.ui(ui, cx),
            Tab::QuickCheck => go = self.qc.ui(ui, cx, &self.qc_saved.clone()),
        });
        if let Some(dest) = go {
            self.open(cx, dest);
        }
        if text {
            self.touch(false);
        }
        if discrete {
            self.touch(true);
        }
        ui.add_space(8.0);
        if primary_button(ui, cx.theme, self.loaded, "Lưu cài đặt") {
            self.save(cx, false);
        }

        if let Some(at) = self.autosave_at {
            let now = Instant::now();
            if now >= at {
                self.save(cx, true);
            } else {
                cx.request_repaint_after(at - now);
            }
        }
    }
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
