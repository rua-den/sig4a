//! egui_kittest tests of the Local AI page. The diagnostics/chat workers are replaced by fakes: no network, and
//! nothing from the setup card (install / pull) is ever clicked.

use super::super::settings::fixture::Fx;
use super::*;
use egui::Role;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::sync::atomic::Ordering;

type H = Harness<'static, Fx<LocalAi>>;

fn good_diag(_: &str, _: &str, _: &str) -> Value {
    json!({"server":"reachable","model_status":"listed","resolved_model":"gemma4:e2b","ocr":"supported","models":["gemma4:e2b","other:latest","big:cloud"]})
}

fn read_door(_: &Snapshot, image: &str) -> Value {
    assert!(image.starts_with("data:image/png;base64,iVBORw0KGgo"), "fixture must be a real PNG data URL");
    json!({"text": "Close the door."})
}

fn runner() -> Runner {
    Runner { diagnostics: good_diag, chat_ocr: read_door }
}

fn fx_with(runner: Runner, config: Value) -> H {
    let mut h = Fx::new(LocalAi::with_runner(runner), config).harness();
    h.run();
    h
}

fn fx(config: Value) -> H {
    fx_with(runner(), config)
}

fn has(h: &H, label: &str) -> bool {
    h.query_all_by_label(label).count() > 0
}

fn click(h: &mut H, label: &str) {
    h.run_steps(4); // let the previous click age out so it is not read as a double click
    h.get_by_role_and_label(Role::Button, label).click();
    h.run();
}

fn pump_until(h: &mut H, mut done: impl FnMut(&Fx<LocalAi>) -> bool) {
    for _ in 0..300 {
        h.step();
        if done(h.state()) {
            h.run();
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("condition not reached: {:?}", h.state().page.status);
}

fn idle(fx: &Fx<LocalAi>) -> bool {
    !fx.page.check_busy
}

#[test]
fn renders_all_sections_and_initial_copy() {
    let h = fx(json!({}));
    for l in [
        "LOCAL AI",
        "Gemma 4 E2B",
        "Ngữ cảnh Live Translate",
        "Cài Local AI trên Windows",
        "Khởi động Ollama đã cài",
        "Cài phần còn thiếu",
        "Prompt tùy chỉnh",
        "Khôi phục prompt mặc định",
        "Kiểm tra thành phần",
        "Lấy model",
        "Thử model với ảnh mẫu",
        "Lưu Local AI",
        "Thành phần Local AI",
        "Chưa kiểm tra. Chọn backend, endpoint và model rồi kiểm tra.",
        "Model sẽ dùng: gemma4:e2b · Ollama",
        "Ollama · http://127.0.0.1:11434 · gemma4:e2b",
        "Server: Chưa xác định",
        "Model: Chưa xác định",
        "Ảnh/OCR: Chưa xác định",
    ] {
        assert!(has(&h, l), "missing {l}");
    }
    h.get_by_role_and_label(Role::TextInput, "Endpoint loopback");
    h.get_by_role_and_label(Role::TextInput, "Model");
}

#[test]
fn loads_saved_selection_and_maps_legacy_managed_presets_to_gemma() {
    let h = fx(json!({"local_ai_endpoint": "http://127.0.0.1:8080", "local_ai_backend": "llama_cpp", "local_ai_model": "vision-x", "local_ai_prompt_ocr": "Read it."}));
    assert_eq!(h.state().page.manual, Manual { endpoint: "http://127.0.0.1:8080".into(), backend: "llama_cpp".into(), model: "vision-x".into() });
    assert_eq!(h.state().page.prompts[2], "Read it.");
    assert_eq!(h.state().page.prompts[0], DEFAULT_PROMPTS[0]);
    assert!(has(&h, "llama.cpp · http://127.0.0.1:8080 · vision-x"));
    let legacy = fx(json!({"local_ai_managed": true, "local_ai_endpoint": "http://127.0.0.1:18080", "local_ai_backend": "llama_cpp", "local_ai_model": "lfm25-vl-q8"}));
    assert_eq!(legacy.state().page.manual, Manual::default());
}

#[test]
fn check_lists_local_models_and_hides_cloud_tags() {
    let mut h = fx(json!({}));
    click(&mut h, "Kiểm tra thành phần");
    pump_until(&mut h, idle);
    let p = &h.state().page;
    assert_eq!(p.models(), ["gemma4:e2b".to_owned(), "other:latest".to_owned()]);
    assert_eq!(p.status.0, "connected");
    assert_eq!(p.status.1, "Đã kết nối và tìm thấy model. Bấm Thử model với ảnh mẫu để kiểm tra OCR.");
    assert!(has(&h, "Server: Đã kết nối đúng API"));
    assert!(has(&h, "Model: Có trong danh sách local (gemma4:e2b)"));
    assert!(has(&h, "Ảnh/OCR: Có hỗ trợ theo metadata Ollama (chưa thử ảnh)"));
    assert!(has(&h, "Model local: gemma4:e2b, other:latest"));
    assert!(!crate::AI_BUSY.load(Ordering::Acquire));
}

#[test]
fn model_not_in_list_asks_to_pick_one() {
    let mut h = fx(json!({"local_ai_model": "nope"}));
    click(&mut h, "Lấy model");
    pump_until(&mut h, idle);
    assert_eq!(h.state().page.status, ("missing_model".to_owned(), "Đã kết nối. Chọn một model có trong danh sách để thử.".to_owned()));
}

#[test]
fn sample_image_test_marks_ready_or_mismatch() {
    let mut h = fx(json!({}));
    click(&mut h, "Thử model với ảnh mẫu");
    pump_until(&mut h, idle);
    assert_eq!(h.state().page.status.0, "ready");
    assert!(has(&h, "Ảnh/OCR: Model đã đọc đúng ảnh mẫu tạo sẵn."));

    let wrong = Runner { chat_ocr: |_, _| json!({"text": "Open the window"}), ..runner() };
    let mut h = fx_with(wrong, json!({}));
    click(&mut h, "Thử model với ảnh mẫu");
    pump_until(&mut h, idle);
    assert_eq!(h.state().page.status.0, "fixture_mismatch");

    let no_vision = Runner { diagnostics: |_, _, _| json!({"server":"reachable","model_status":"listed","ocr":"unsupported","models":["gemma4:e2b"]}), ..runner() };
    let mut h = fx_with(no_vision, json!({}));
    click(&mut h, "Thử model với ảnh mẫu");
    pump_until(&mut h, idle);
    assert_eq!(h.state().page.status, ("no_vision".to_owned(), "Model hiện tại không hỗ trợ ảnh. Chọn model có vision để dùng OCR.".to_owned()));
}

#[test]
fn backend_errors_and_empty_fields_show_vietnamese_messages() {
    let bad = Runner { diagnostics: |_, _, _| json!({"code": "invalid_endpoint", "error": "x"}), ..runner() };
    let mut h = fx_with(bad, json!({}));
    click(&mut h, "Kiểm tra thành phần");
    pump_until(&mut h, idle);
    assert_eq!(h.state().page.status.1, "Endpoint không hợp lệ. Dùng HTTP loopback (127.0.0.1, localhost hoặc [::1]) và port.");

    let mut h = fx(json!({}));
    h.state_mut().page.manual.endpoint = "  ".into();
    h.state_mut().page.edited(true);
    click(&mut h, "Kiểm tra thành phần");
    assert_eq!(h.state().page.status.1, "Chưa có endpoint. Nhập địa chỉ HTTP loopback trong Cài đặt Local AI.");
    h.state_mut().page.manual.endpoint = ENDPOINT_OLLAMA.into();
    h.state_mut().page.manual.model = String::new();
    h.state_mut().page.edited(false);
    click(&mut h, "Thử model với ảnh mẫu");
    assert_eq!(h.state().page.status.1, "Chưa chọn model. Lấy danh sách và chọn một model local.");
}

#[test]
fn busy_slot_is_reported_like_the_bridge() {
    let mut h = fx(json!({}));
    crate::AI_BUSY.store(true, Ordering::Release);
    click(&mut h, "Kiểm tra thành phần");
    pump_until(&mut h, idle);
    crate::AI_BUSY.store(false, Ordering::Release);
    assert_eq!(h.state().page.status.1, "Local AI đang xử lý yêu cầu khác. Đợi yêu cầu đó kết thúc rồi thử lại.");
}

#[test]
fn stale_result_after_an_edit_is_dropped() {
    let slow = Runner {
        diagnostics: |_, _, _| {
            std::thread::sleep(Duration::from_millis(120));
            good_diag("", "", "")
        },
        ..runner()
    };
    let mut h = fx_with(slow, json!({}));
    click(&mut h, "Kiểm tra thành phần");
    assert!(h.state().page.check_busy);
    h.state_mut().page.manual.model = "other:latest".into();
    h.state_mut().page.edited(false);
    pump_until(&mut h, idle);
    assert!(h.state().page.models().is_empty());
    assert_eq!(h.state().page.status.0, "unchecked");
}

#[test]
fn save_round_trips_through_the_config_and_validates_prompts() {
    let mut h = fx(json!({}));
    h.state_mut().page.manual.model = " other:latest ".into();
    h.state_mut().page.edited(false);
    click(&mut h, "Lưu Local AI");
    let saved = h.state().saved();
    assert_eq!(saved["local_ai_model"], json!("other:latest"));
    assert_eq!(saved["local_ai_endpoint"], json!(ENDPOINT_OLLAMA));
    assert_eq!(saved["local_ai_backend"], json!("ollama"));
    assert_eq!(saved["local_ai_managed"], json!(false));
    assert_eq!(saved["local_ai_prompt_translation"], json!(DEFAULT_PROMPTS[1]));
    assert!(has(&h, "Đã lưu Local AI."));
    assert!(!h.state().page.dirty);

    // Invalid prompts are refused before anything is written.
    h.state_mut().page.prompts[0] = "no placeholder".into();
    h.state_mut().page.edited(false);
    h.state_mut().page.manual.model = "changed".into();
    h.state_mut().page.edited(false);
    click(&mut h, "Lưu Local AI");
    assert!(has(&h, "Prompt grammar phải có placeholder {text}."));
    assert_eq!(h.state().saved()["local_ai_model"], json!("other:latest"));
    h.state_mut().page.prompts[0] = DEFAULT_PROMPTS[0].into();
    h.state_mut().page.prompts[1] = "Translate {text}".into();
    click(&mut h, "Lưu Local AI");
    assert_eq!(h.state().page.save_status, "Prompt dịch phải có placeholder {target}.");
    h.state_mut().page.prompts[1] = "x".repeat(8193);
    click(&mut h, "Lưu Local AI");
    assert!(has(&h, "Prompt translation vượt quá 8 KB."));
    h.state_mut().page.prompts[1] = "  ".into();
    click(&mut h, "Lưu Local AI");
    assert!(has(&h, "Prompt translation không được để trống."));
}

#[test]
fn backend_switch_swaps_the_default_endpoint_until_the_endpoint_is_touched() {
    let mut h = fx(json!({}));
    h.get_by_role_and_label(Role::ComboBox, "Backend").click();
    h.run();
    h.get_by_label("llama.cpp server").click();
    h.run();
    assert_eq!(h.state().page.manual.backend, "llama_cpp");
    assert_eq!(h.state().page.manual.endpoint, ENDPOINT_LLAMA);
    assert!(h.state().page.dirty);
    // A hand-typed endpoint is kept.
    let mut h = fx(json!({}));
    h.state_mut().page.manual.endpoint = "http://localhost:9999".into();
    h.state_mut().page.endpoint_touched = true;
    h.state_mut().page.edited(true);
    h.get_by_role_and_label(Role::ComboBox, "Backend").click();
    h.run();
    h.get_by_label("llama.cpp server").click();
    h.run();
    assert_eq!(h.state().page.manual.endpoint, "http://localhost:9999");
}

#[test]
fn reset_prompts_and_edits_invalidate_the_previous_check() {
    let mut h = fx(json!({"local_ai_prompt_ocr": "custom"}));
    click(&mut h, "Kiểm tra thành phần");
    pump_until(&mut h, idle);
    assert_eq!(h.state().page.status.0, "connected");
    click(&mut h, "Khôi phục prompt mặc định");
    assert_eq!(h.state().page.prompts[2], DEFAULT_PROMPTS[2]);
    assert!(h.state().page.dirty);
    assert_eq!(h.state().page.status, ("unchecked".to_owned(), "Cấu hình đã đổi. Kiểm tra lại endpoint và model.".to_owned()));
    assert_eq!(h.state_mut().toasts(), vec!["Đã khôi phục prompt mặc định. Bấm Lưu Local AI để lưu.".to_owned()]);
}

#[test]
fn setup_card_states_and_preset_gate() {
    let mut h = fx(json!({"local_ai_model": "something-else"}));
    assert!(has(&h, "Chưa chạy cài đặt."));
    assert!(h.query_by_label("Chọn preset Gemma 4 E2B").is_none() && h.query_by_label("Hủy cài đặt").is_none());
    // Pretend the (real) setup finished: the preset button appears but stays blocked until a check ran on the
    // current configuration.
    {
        let p = &mut h.state_mut().page;
        p.setup = json!({"phase": "ready", "started_server": false});
        p.setup_poll_at = None;
        p.last_ui = Some(Instant::now() + Duration::from_secs(5));
        p.setup_gen = Some(p.gen + 1);
    }
    h.run();
    assert!(has(&h, "Chọn preset Gemma 4 E2B"));
    assert!(h.state().page.setup_view().apply_blocked);
    let gen = h.state().page.gen;
    h.state_mut().page.setup_gen = Some(gen);
    h.run();
    assert!(!h.state().page.setup_view().apply_blocked);
    click(&mut h, "Chọn preset Gemma 4 E2B");
    assert_eq!(h.state().page.manual, Manual::default());
    assert!(h.state().page.dirty);
    assert!(has(&h, "Đã chọn Gemma 4 E2B, chưa lưu. Bấm Lưu Local AI nếu muốn áp dụng."));
    // Nothing was written until "Lưu Local AI".
    assert_eq!(h.state().saved()["local_ai_model"], json!("something-else"));
    // Failure copy for a known code, and cancel only while it can be cancelled.
    h.state_mut().page.setup = json!({"phase": "failed", "code": "port_conflict"});
    h.run();
    assert!(has(&h, "Cổng 11434 không thuộc một Ollama đã xác minh chỉ nghe loopback. SIG4A không dừng hay đổi cài đặt của tiến trình đó."));
    h.state_mut().page.setup = json!({"phase": "pulling", "active": true, "can_cancel": true});
    h.run();
    assert!(has(&h, "Hủy cài đặt") && has(&h, "Đang tải Gemma 4 E2B; có thể mất vài phút…"));
}

#[test]
fn live_context_card_opens_live_translate() {
    let mut h = fx(json!({}));
    click(&mut h, "Mở Live Translate");
    assert_eq!(h.state().navigated(), Some("live"));
}

#[test]
fn fixture_png_is_a_valid_base64_png() {
    let url = fixture_image();
    let b64 = url.strip_prefix("data:image/png;base64,").unwrap();
    assert!(b64.len().is_multiple_of(4) && b64.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=')));
    assert!(url.len() <= crate::api::MAX_IMAGE_DATA_URL_BYTES);
}
