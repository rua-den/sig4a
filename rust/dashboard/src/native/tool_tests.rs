//! egui_kittest tests of the Grammar / Translation / OCR pages and the quick popup. No network: the Local AI model
//! is configured empty (the request is refused before any socket is opened) and Harper runs in-process.

use super::quick::{push_inbox, QuickApp, Tool};
use super::{Controller, NativeApp, NativeWindow};
use crate::api::Core;
use cu_core::paths::Paths;
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use serde_json::json;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

fn core_in(dir: &std::path::Path) -> Core {
    let core = Core::new(Paths::with_root(dir), dir.to_path_buf(), dir.join("claude-usage.exe"), false);
    // Empty model: `spawn_chat` answers `missing_model` without touching the network.
    core.save(&json!({"local_ai_model": ""}));
    core
}

/// Config with a model set: only for tests that stop at the AI_BUSY check (before any socket is opened).
fn core_with_model(dir: &std::path::Path) -> Core {
    let core = core_in(dir);
    core.save(&json!({"local_ai_model": "test-model"}));
    core
}

fn app_on(dir: &std::path::Path, page: &str) -> Harness<'static, NativeApp> {
    app_with(core_in(dir), page)
}

fn app_with(core: Core, page: &str) -> Harness<'static, NativeApp> {
    let mut app = NativeApp::new(Controller::new(core, NativeWindow { hwnd: 0 }));
    assert!(app.select(page));
    let mut h = Harness::builder().with_size(egui::vec2(1000.0, 800.0)).with_context_setup(super::fonts::install).build_ui_state(
        |ui, app: &mut NativeApp| {
            app.theme().apply(ui.ctx());
            app.show(ui);
        },
        app,
    );
    h.run();
    h
}

fn quick_on(dir: &std::path::Path) -> Harness<'static, QuickApp> {
    let app = QuickApp::new(core_in(dir), 0);
    let mut h = Harness::builder().with_size(egui::vec2(420.0, 315.0)).with_context_setup(super::fonts::install).build_ui_state(
        |ui, app: &mut QuickApp| {
            ui.ctx().set_visuals(super::theme::Theme::new(super::theme::Accent::Orange).visuals());
            app.show(ui);
        },
        app,
    );
    h.run();
    h
}

/// Step until `done` holds (worker threads wake the harness with a repaint request).
fn wait_for<S>(h: &mut Harness<'_, S>, what: &str, done: impl Fn(&Harness<'_, S>) -> bool) {
    let start = Instant::now();
    while !done(h) {
        assert!(start.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
        h.step();
    }
}

#[test]
fn grammar_page_renders_its_controls_and_vietnamese_copy() {
    let dir = tempfile::tempdir().unwrap();
    let h = app_on(dir.path(), "grammar");
    h.get_by_label("Văn bản tiếng Anh");
    h.get_by_label("Kiểm tra");
    h.get_by_label("Viết lại bằng Local AI");
    h.get_by_label("Sao chép").accesskit_node().is_disabled().then_some(()).expect("Sao chép is disabled without a result");
    h.get_by_label("Nhập hoặc dán nội dung để bắt đầu.");
    assert!(h.query_by_label("Cài đặt Local AI").is_none(), "recovery link hidden until an error");
}

#[test]
fn grammar_rewrite_without_a_model_shows_error_retry_and_settings_link() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app_on(dir.path(), "grammar");
    h.get_by_label("Văn bản tiếng Anh").click();
    h.get_by_label("Văn bản tiếng Anh").type_text("I has a apple");
    h.run();
    h.get_by_label("Viết lại bằng Local AI").click();
    h.run();
    h.get_by_label("Chưa chọn model. Lấy danh sách và chọn một model local. Có thể thử lại mà không mất nội dung.");
    h.get_by_label("Thử lại");
    h.get_by_label("Cài đặt Local AI").click();
    h.run();
    assert_eq!(h.state().current_id(), "localai");
}

#[test]
fn busy_local_ai_reports_busy_without_starting_a_request() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app_with(core_with_model(dir.path()), "translation");
    h.get_by_label("Văn bản").click();
    h.get_by_label("Văn bản").type_text("Hello");
    h.run();
    crate::AI_BUSY.store(true, Ordering::Release);
    h.get_by_label("Dịch").click();
    h.run();
    crate::AI_BUSY.store(false, Ordering::Release);
    h.get_by_label("Local AI đang xử lý yêu cầu khác. Đợi yêu cầu đó kết thúc rồi thử lại. Có thể thử lại mà không mất nội dung.");
    // Busy is a "retry later" case: no settings link.
    assert!(h.query_by_label("Cài đặt Local AI").is_none());
}

#[test]
fn translation_page_has_target_language_selector_and_copy_works() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app_on(dir.path(), "translation");
    h.get_by_label("Ngôn ngữ đích");
    h.get_all_by_role(egui::Role::ComboBox).last().expect("target language selector").click();
    h.run();
    h.get_by_label("English").click();
    h.run();
    // Type into the result box (it is editable like the contenteditable in ui.html), then copy it.
    let results = h.get_all_by_role(egui::Role::MultilineTextInput).collect::<Vec<_>>();
    assert_eq!(results.len(), 2);
    results[1].click();
    results[1].type_text("Xin chào");
    h.run();
    h.get_by_label("Sao chép").click();
    h.run();
    h.get_by_label("Đã sao chép");
}

#[test]
fn ocr_page_accepts_a_pasted_image_and_reports_missing_model() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app_on(dir.path(), "ocr");
    h.get_by_label("Chưa có ảnh.");
    assert!(h.get_by_label("Nhận chữ").accesskit_node().is_disabled());
    h.get_by_label("Chụp vùng màn hình");
    let img = egui::ColorImage::new([8, 8], vec![egui::Color32::from_rgb(200, 30, 30); 64]);
    h.event(egui::Event::PasteImage(std::sync::Arc::new(img)));
    h.run();
    h.get_by_label("Ảnh đã sẵn sàng.");
    h.get_by_label("Đánh dấu");
    h.get_by_label("Che vùng");
    h.get_by_label("Nhận chữ").click();
    h.run();
    h.get_by_label("Nhận chữ chưa thành công.");
    h.get_by_label("Cài đặt Local AI");
    h.get_by_label("Xoá ảnh").click();
    h.run();
    h.get_by_label("Chưa có ảnh.");
}

#[test]
fn ocr_page_rejects_a_pasted_image_over_6_mb() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app_on(dir.path(), "ocr");
    // Incompressible noise: 1500x1500 RGB is far above 6 MB even after PNG compression.
    let mut x = 0x9e37_79b9u32;
    let pixels: Vec<egui::Color32> = (0..1500 * 1500)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            egui::Color32::from_rgb(x as u8, (x >> 8) as u8, (x >> 16) as u8)
        })
        .collect();
    h.event(egui::Event::PasteImage(std::sync::Arc::new(egui::ColorImage::new([1500, 1500], pixels))));
    h.run();
    h.get_by_label("Ảnh quá lớn (tối đa 6 MB)");
    h.get_by_label("Chưa có ảnh.");
}

#[test]
fn ocr_translate_hands_text_to_the_translation_page() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = app_on(dir.path(), "ocr");
    // A recognised text lands as an editable result; "Dịch" is only enabled once it is valid, so seed it directly.
    *super::tools::HANDOFF.lock().unwrap() = Some("Close the door.".into());
    h.state_mut().select("translation");
    h.run();
    h.get_by_label("Chưa chọn model. Lấy danh sách và chọn một model local. Có thể thử lại mà không mất nội dung.");
    let boxes = h.get_all_by_role(egui::Role::MultilineTextInput).collect::<Vec<_>>();
    assert_eq!(boxes[0].value().as_deref(), Some("Close the door."));
}

#[test]
fn quick_popup_without_selection_asks_for_a_paste_and_esc_closes() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = quick_on(dir.path());
    h.state_mut().open(Tool::Translation, "");
    h.run();
    h.get_by_label("Chưa có văn bản được chọn. Dán bằng Ctrl+V hoặc nhập nội dung.");
    // One press event only: the harness runs a frame per event, and `output()` is the last frame's.
    h.event(egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE });
    h.step();
    let closed = h.output().viewport_output.get(&egui::ViewportId::ROOT).is_some_and(|v| v.commands.iter().any(|c| matches!(c, egui::ViewportCommand::Close)));
    assert!(closed, "Esc must close the popup");
}

#[test]
fn quick_popup_grammar_auto_checks_selected_text_locally() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = quick_on(dir.path());
    h.state_mut().open(Tool::Grammar, "This are a test of the the system.");
    h.run();
    wait_for(&mut h, "Harper suggestions", |h| h.query_by_label("Gợi ý trên máy").is_some() || h.query_by_label("Không tìm thấy lỗi.").is_some());
    h.get_by_label("Gợi ý trên máy");
    h.get_by_label("Áp dụng").click();
    h.run();
}

#[test]
fn quick_popup_takes_text_from_a_second_launch_and_shows_ocr_state() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = quick_on(dir.path());
    push_inbox("translation", "Hello");
    h.run();
    assert_eq!(h.state().tool(), Tool::Translation);
    // Auto-submitted: no model configured, so it fails immediately with the Vietnamese message.
    h.get_by_label("Chưa chọn model. Lấy danh sách và chọn một model local. Có thể thử lại mà không mất nội dung.");
    h.state_mut().open_capture(Err("selected region is too large".into()));
    h.run();
    assert_eq!(h.state().tool(), Tool::Ocr);
    h.get_by_label("Vùng chụp quá lớn. Hãy chọn một vùng nhỏ hơn.");
    assert!(h.state().ocr().image.is_none());
}
