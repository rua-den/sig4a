//! OCR tool body (ui.html `#tool-ocr`, `setOcrImage`, `runTool('ocr')`, `captureOcr`, the paste handler and the
//! highlight/redact editor), shared by the OCR page and the quick popup.

use super::theme;
use super::tools::{self, AiConfig, ChatResult, Env};
use crate::region;
use egui::{Color32, Pos2, Rect, Sense, Stroke, Vec2};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

pub const PLACEHOLDER: &str = "Kết quả OCR sẽ hiển thị ở đây.";
const MAX_RECTS: usize = 64;
type Capture = Result<Option<region::Capture>, String>;

struct Rule {
    rect: Rect,
    redact: bool,
}

pub struct OcrTool {
    /// `data:image/...;base64,...` of the image to recognise.
    pub image: Option<String>,
    base: Option<egui::ColorImage>,
    texture: Option<egui::TextureHandle>,
    rules: Vec<Rule>,
    redact: bool,
    drag_from: Option<Pos2>,
    version: u64,
    pub out: String,
    pub valid: bool,
    pub status: String,
    recovery: bool,
    job: Option<(Receiver<ChatResult>, u64)>,
    translation: Option<(Receiver<ChatResult>, u64, String, String)>,
    text_version: u64,
    tr_visible: bool,
    tr_out: String,
    tr_valid: bool,
    capture: Option<Receiver<Capture>>,
    auto_run: bool,
    want_capture: bool,
    popup_mode: bool,
}

impl Default for OcrTool {
    fn default() -> Self {
        OcrTool {
            image: None,
            base: None,
            texture: None,
            rules: Vec::new(),
            redact: false,
            drag_from: None,
            version: 0,
            out: String::new(),
            valid: false,
            status: "Chưa có ảnh.".into(),
            recovery: false,
            job: None,
            translation: None,
            text_version: 0,
            tr_visible: false,
            tr_out: String::new(),
            tr_valid: false,
            capture: None,
            auto_run: false,
            want_capture: false,
            popup_mode: false,
        }
    }
}

/// Apply highlight / redact rectangles (image pixel coordinates) to a copy of `base`.
pub fn burn(base: &egui::ColorImage, rules: &[(Rect, bool)]) -> egui::ColorImage {
    let mut img = base.clone();
    let [w, h] = img.resolution();
    for (rect, redact) in rules {
        let (x0, x1) = (rect.min.x.max(0.0) as usize, (rect.max.x.ceil().max(0.0) as usize).min(w));
        let (y0, y1) = (rect.min.y.max(0.0) as usize, (rect.max.y.ceil().max(0.0) as usize).min(h));
        for y in y0..y1 {
            for x in x0..x1 {
                let p = &mut img.pixels_mut()[y * w + x];
                *p = if *redact {
                    Color32::from_rgb(5, 5, 5)
                } else {
                    let [r, g, b, _] = p.to_array();
                    let mix = |s: u8, d: u8| (f32::from(s) * 0.65 + f32::from(d) * 0.35).round() as u8;
                    Color32::from_rgb(mix(r, 250), mix(g, 178), mix(b, 131))
                };
            }
        }
    }
    img
}

impl OcrTool {
    pub fn busy(&self) -> bool {
        self.job.is_some() || self.translation.is_some()
    }

    pub fn capturing(&self) -> bool {
        self.capture.is_some()
    }

    fn reset_translation(&mut self) {
        self.text_version += 1;
        self.tr_visible = false;
        self.tr_out.clear();
        self.tr_valid = false;
        self.translation = None;
    }

    /// `setOcrImage`.
    pub fn set_image(&mut self, data: Option<String>) {
        self.version += 1;
        self.base = data.as_deref().and_then(tools::decode_png_data_url);
        self.texture = None;
        self.rules.clear();
        self.drag_from = None;
        self.redact = false;
        self.job = None;
        self.reset_translation();
        self.valid = false;
        self.recovery = false;
        self.out.clear();
        self.status = if data.is_some() { "Ảnh đã sẵn sàng.".into() } else { "Chưa có ảnh.".into() };
        self.image = data;
    }

    /// Quick popup: a freshly picked region, recognised as soon as the popup is up.
    pub fn quick_image(&mut self, data: String) {
        self.set_image(Some(data));
        self.auto_run = true;
    }

    pub fn quick_error(&mut self, error: &str) {
        self.set_image(None);
        self.status = capture_error(error).into();
    }

    /// Ask for another region pick on the next frame (a second launch while the popup is open).
    pub fn request_capture(&mut self) {
        self.want_capture = true;
    }

    fn start_capture(&mut self, env: &mut Env) {
        use std::sync::atomic::Ordering;
        if self.capture.is_some() || crate::OCR_BUSY.swap(true, Ordering::AcqRel) {
            return;
        }
        self.status = "Đang mở công cụ chụp…".into();
        let (tx, rx) = mpsc::channel();
        let (ctx, hwnd, popup) = (env.ctx.clone(), env.hwnd, env.popup);
        let spawned = std::thread::Builder::new().name("sig4a-native-capture".into()).spawn(move || {
            if hwnd != 0 {
                crate::win::hide(hwnd);
                std::thread::sleep(Duration::from_millis(150)); // let the window actually vanish from the screenshot
            }
            let result = region::capture();
            if hwnd != 0 {
                if let (Ok(Some(c)), Some(p)) = (&result, popup) {
                    crate::anchor_capture(hwnd, c.bounds);
                    crate::win::set_topmost(hwnd, p.topmost);
                }
                crate::win::focus(hwnd);
            }
            crate::OCR_BUSY.store(false, Ordering::Release);
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        if spawned.is_ok() {
            self.capture = Some(rx);
        } else {
            crate::OCR_BUSY.store(false, Ordering::Release);
            self.status = "Không chụp được vùng màn hình.".into();
        }
    }

    fn recognise(&mut self, env: &mut Env) {
        let Some(image) = self.image.clone() else {
            env.toast("Hãy dán hoặc chụp ảnh trước");
            return;
        };
        if self.busy() {
            return;
        }
        self.reset_translation();
        self.valid = false;
        self.recovery = false;
        let cfg = AiConfig::from_settings(&(env.settings)());
        match tools::spawn_chat(env.ctx, &cfg, "ocr", "", None, Some(image)) {
            Err(code) => self.fail(&code),
            Ok(rx) => {
                self.job = Some((rx, self.version));
                self.status = "Đang nhận chữ…".into();
                self.out = "Đang xử lý…".into();
            }
        }
    }

    fn fail(&mut self, code: &str) {
        self.out = tools::ai_error(code, "ocr").into();
        self.valid = false;
        self.status = "Nhận chữ chưa thành công.".into();
        self.recovery = tools::offers_settings(code, true);
    }

    fn translate_inline(&mut self, env: &mut Env) {
        if !self.valid || self.out.trim().is_empty() {
            env.toast("Chưa có kết quả OCR để dịch");
            return;
        }
        if self.busy() {
            return;
        }
        let cfg = AiConfig::from_settings(&(env.settings)());
        let source = self.out.clone();
        self.recovery = false;
        self.tr_visible = true;
        self.tr_valid = false;
        match tools::spawn_chat(env.ctx, &cfg, "translation", &source, Some("vi"), None) {
            Err(code) => {
                self.tr_out = tools::ai_error(&code, "translation").into();
                self.recovery = tools::offers_settings(&code, true);
            }
            Ok(rx) => {
                self.translation = Some((rx, self.text_version, source, cfg.translation));
                self.tr_out = "Đang xử lý…".into();
            }
        }
    }

    fn poll(&mut self) {
        if let Some((rx, version)) = &self.job {
            let version = *version;
            let done = match rx.try_recv() {
                Ok(r) => Some(r),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err("bridge_error".into())),
            };
            if let Some(result) = done {
                self.job = None;
                if version == self.version {
                    match result {
                        Ok(text) => {
                            self.out = text;
                            self.valid = true;
                            self.status = "Đã nhận chữ.".into();
                        }
                        Err(code) => self.fail(&code),
                    }
                }
            }
        }
        if let Some((rx, version, source, prompt)) = &self.translation {
            let version = *version;
            let done = match rx.try_recv() {
                Ok(r) => Some(r),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err("bridge_error".into())),
            };
            if let Some(result) = done {
                let (source, prompt) = (source.clone(), prompt.clone());
                self.translation = None;
                if version == self.text_version {
                    match result {
                        Ok(text) => {
                            self.tr_out = tools::translation_without_exact_duplicate(&text, &source, &prompt);
                            self.tr_valid = true;
                        }
                        Err(code) => {
                            self.tr_out = tools::ai_error(&code, "translation").into();
                            self.recovery = tools::offers_settings(&code, true);
                        }
                    }
                }
            }
        }
        if let Some(rx) = &self.capture {
            let done = match rx.try_recv() {
                Ok(r) => Some(r),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err("capture thread ended".into())),
            };
            if let Some(result) = done {
                self.capture = None;
                match result {
                    Ok(Some(c)) => {
                        self.set_image(Some(c.image));
                        self.auto_run = self.popup_mode;
                    }
                    Ok(None) => self.status = "Đã huỷ chụp.".into(),
                    Err(e) => self.status = capture_error(&e).into(),
                }
            }
        }
    }

    /// Image pasted with Ctrl+V (`Event::PasteImage`): PNG-encoded, 6 MB cap like the WebView paste handler.
    fn paste(&mut self, image: &egui::ColorImage, env: &mut Env) {
        match tools::png_encode(image) {
            Some(png) if png.len() <= tools::MAX_IMAGE_BYTES => {
                let url = tools::png_data_url(&png);
                self.set_image(Some(url));
            }
            Some(_) => env.toast("Ảnh quá lớn (tối đa 6 MB)"),
            None => {
                self.status = "Không đọc được ảnh.".into();
                env.toast("Không đọc được ảnh");
            }
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, env: &mut Env) {
        self.poll();
        let popup = env.popup.is_some();
        self.popup_mode = popup;
        for ev in ui.input(|i| i.events.clone()) {
            if let egui::Event::PasteImage(img) = ev {
                self.paste(&img, env);
            }
        }
        if std::mem::take(&mut self.want_capture) {
            self.start_capture(env);
        }
        if std::mem::take(&mut self.auto_run) && self.image.is_some() {
            self.recognise(env);
        }
        if self.busy() || self.capture.is_some() {
            env.ctx.request_repaint_after(Duration::from_millis(150));
        }
        if self.texture.is_none() {
            if let Some(base) = &self.base {
                self.texture = Some(env.ctx.load_texture("ocr-preview", base.clone(), egui::TextureOptions::LINEAR));
            }
        }

        if popup {
            tools::caption(ui, "OCR");
        }
        tools::hint(ui, "Dán ảnh trực tiếp hoặc chụp vùng bằng nút bên dưới. Chỉ nhận PNG, JPEG, WebP (tối đa 6 MB).", theme::DIM);
        let mut shown = if self.image.is_some() { "Ảnh đã sẵn sàng — nhấn Nhận chữ để xử lý" } else { "" };
        let ro = egui::TextEdit::multiline(&mut shown)
            .hint_text("Chưa có ảnh — hãy dán ảnh hoặc chụp một vùng màn hình...")
            .desired_width(f32::INFINITY)
            .desired_rows(if popup { 1 } else { 2 });
        ui.add(ro);
        self.preview(ui, env, popup);

        let have_image = self.image.is_some();
        let busy = self.busy();
        let mut act = (false, false, false, false, false); // capture, remove, run, copy, translate
        ui.horizontal_wrapped(|ui| {
            act.0 = tools::button(ui, !self.capturing(), "Chụp vùng màn hình").clicked();
            act.1 = tools::button(ui, have_image, "Xoá ảnh").clicked();
            act.2 = tools::primary(ui, env.theme, have_image && !busy, "Nhận chữ").clicked();
            act.3 = tools::button(ui, self.valid, "Sao chép").clicked();
            act.4 = tools::button(ui, self.valid && !busy, "Dịch").clicked();
        });
        if act.0 {
            self.start_capture(env);
        }
        if act.1 {
            self.set_image(None);
        }
        if act.2 {
            self.recognise(env);
        }
        if act.3 {
            if self.valid && !self.out.trim().is_empty() {
                env.ctx.copy_text(self.out.clone());
                env.toast("Đã sao chép");
            } else {
                env.toast("Chưa có kết quả OCR để sao chép");
            }
        }
        if act.4 {
            if popup {
                self.translate_inline(env);
            } else if self.valid && !self.out.trim().is_empty() {
                if let Ok(mut slot) = tools::HANDOFF.lock() {
                    *slot = Some(self.out.clone());
                }
                env.handoff_translation = true;
            } else {
                env.toast("Chưa có kết quả OCR để dịch");
            }
        }

        let failed = self.status == "Nhận chữ chưa thành công.";
        tools::hint(ui, self.status.clone(), if failed { theme::BAD } else { theme::DIM });
        if self.recovery && tools::button(ui, true, "Cài đặt Local AI").clicked() {
            env.open_ai_settings = true;
        }
        ui.add_space(4.0);
        let rows = if popup { 4 } else { 8 };
        let out = egui::TextEdit::multiline(&mut self.out).hint_text(PLACEHOLDER).desired_width(f32::INFINITY).desired_rows(rows);
        let r = ui.add(out);
        if r.changed() && self.valid {
            self.reset_translation();
        }
        if self.tr_visible {
            ui.add_space(6.0);
            tools::caption(ui, "Bản dịch tiếng Việt");
            let mut text = self.tr_out.as_str();
            ui.add(egui::TextEdit::multiline(&mut text).desired_width(f32::INFINITY).desired_rows(3));
            if tools::button(ui, self.tr_valid, "Sao chép bản dịch").clicked() {
                env.ctx.copy_text(self.tr_out.clone());
                env.toast("Đã sao chép");
            }
        }
    }

    fn preview(&mut self, ui: &mut egui::Ui, env: &mut Env, popup: bool) {
        let (Some(tex), Some(base)) = (self.texture.clone(), self.base.as_ref()) else { return };
        let [iw, ih] = base.resolution();
        let max = Vec2::new(ui.available_width(), if popup { 110.0 } else { 300.0 });
        let scale = (max.x / iw as f32).min(max.y / ih as f32).min(1.0);
        let size = Vec2::new(iw as f32 * scale, ih as f32 * scale);
        let editable = !popup;
        let (rect, resp) = ui.allocate_exact_size(size, if editable { Sense::click_and_drag() } else { Sense::hover() });
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, if editable { "Ảnh chỉnh sửa OCR" } else { "Xem trước ảnh OCR" }));
        let painter = ui.painter_at(rect);
        painter.image(tex.id(), rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        let to_screen = |r: Rect| Rect::from_min_max(rect.min + r.min.to_vec2() * scale, rect.min + r.max.to_vec2() * scale);
        for rule in &self.rules {
            let fill = if rule.redact { Color32::from_rgb(5, 5, 5) } else { Color32::from_rgba_unmultiplied(250, 178, 131, 89) };
            painter.rect_filled(to_screen(rule.rect), 0.0, fill);
        }
        painter.rect_stroke(rect, 0.0, Stroke::new(1.0, theme::LINE), egui::StrokeKind::Inside);
        if !editable {
            return;
        }
        let to_image = |p: Pos2| ((p - rect.min) / scale).to_pos2();
        if resp.drag_started() {
            self.drag_from = resp.interact_pointer_pos().map(to_image);
        }
        if let (Some(from), Some(cur)) = (self.drag_from, resp.interact_pointer_pos()) {
            let r = Rect::from_two_pos(from, to_image(cur));
            painter.rect_stroke(to_screen(r), 0.0, Stroke::new(1.0, env.theme.accent), egui::StrokeKind::Inside);
        }
        if resp.drag_stopped() {
            if let (Some(from), Some(cur)) = (self.drag_from.take(), resp.interact_pointer_pos().or(resp.hover_pos())) {
                let r = Rect::from_two_pos(from, to_image(cur));
                if r.width() > 2.0 && r.height() > 2.0 {
                    if self.rules.len() >= MAX_RECTS {
                        env.toast("Đã đạt giới hạn 64 vùng chỉnh sửa");
                    } else {
                        self.rules.push(Rule { rect: r, redact: self.redact });
                    }
                }
            }
        }
        let mut edited: Option<egui::ColorImage> = None;
        let (mut use_edited, mut copy_img, mut export) = (false, false, false);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.redact, false, "Đánh dấu");
            ui.selectable_value(&mut self.redact, true, "Che vùng");
            if tools::button(ui, !self.rules.is_empty(), "Hoàn tác").clicked() {
                self.rules.pop();
            }
            copy_img = ui.button("Sao chép ảnh").clicked();
            export = ui.button("Xuất PNG").clicked();
            use_edited = tools::primary(ui, env.theme, true, "Dùng ảnh đã sửa cho OCR").clicked();
        });
        tools::hint(ui, "Kéo trên ảnh để đánh dấu hoặc che. Dữ liệu chỉ nằm trên máy.", theme::DIM);
        if copy_img || export || use_edited {
            let rules: Vec<(Rect, bool)> = self.rules.iter().map(|r| (r.rect, r.redact)).collect();
            edited = Some(burn(base, &rules));
        }
        if let Some(img) = edited {
            if copy_img {
                env.ctx.copy_image(img.clone());
                env.toast("Đã sao chép ảnh");
            }
            if export {
                if let Some(png) = tools::png_encode(&img) {
                    if let Some(path) = rfd::FileDialog::new().set_file_name("kane-ocr-edit.png").add_filter("PNG", &["png"]).save_file() {
                        if std::fs::write(path, png).is_err() {
                            env.toast("Không lưu được ảnh");
                        }
                    }
                }
            }
            if use_edited {
                match tools::png_encode(&img) {
                    Some(png) if png.len() <= tools::MAX_IMAGE_BYTES => {
                        self.set_image(Some(tools::png_data_url(&png)));
                        env.toast("Đã chọn ảnh đã sửa");
                    }
                    _ => env.toast("Ảnh quá lớn (tối đa 6 MB)"),
                }
            }
        }
    }
}

fn capture_error(error: &str) -> &'static str {
    if error == "selected region is too large" {
        "Vùng chụp quá lớn. Hãy chọn một vùng nhỏ hơn."
    } else {
        "Không chụp được vùng màn hình."
    }
}
