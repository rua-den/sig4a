//! egui_kittest tests of the Settings page: every tab renders, saves round-trip through a temp config, the
//! shortcut recorder and validation messages, Quick Check isolation. No network, no tray.

use super::fixture::Fx;
use super::*;
use crate::quick_check_transport::Operation;
use egui::{Key, Modifiers, Role};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use serde_json::json;
use std::sync::atomic::Ordering;

type H = Harness<'static, Fx<Settings>>;

fn fx(config: serde_json::Value) -> H {
    let mut h = Fx::new(Settings::default(), config).harness();
    h.run();
    h
}

fn click(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    h.run();
}

fn tab(h: &mut H, label: &str) {
    h.get_by_role_and_label(Role::Button, label).click();
    h.run();
}

fn has(h: &H, label: &str) -> bool {
    h.query_all_by_label(label).count() > 0
}

fn pump_until(h: &mut H, mut done: impl FnMut(&Fx<Settings>) -> bool) {
    for _ in 0..300 {
        h.step();
        if done(h.state()) {
            h.run();
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("condition not reached");
}

#[test]
fn every_tab_renders_its_controls() {
    let mut h = fx(json!({}));
    assert!(has(&h, "Cài đặt"));
    assert!(has(&h, "Refresh (giây, tối thiểu 90)") && has(&h, "Chạy cùng Windows (ẩn ở tray)") && has(&h, "Tự làm mới token hết hạn"));
    assert!(has(&h, "Báo cáo chẩn đoán") && has(&h, "Xem báo cáo"));
    tab(&mut h, "Widget");
    for l in ["Hiện widget trên taskbar", "Reset widget", "Tên account", "Mức dùng 5h", "Giờ reset 7d", "Rê chuột xem chi tiết", "Chưa có tài khoản Claude Usage."] {
        assert!(has(&h, l), "{l}");
    }
    tab(&mut h, "Cảnh báo");
    for l in ["Hiện thông báo (toast)", "…khi gần hết (cảnh báo)", "…khi chạm ngưỡng chặn", "Gửi thử thông báo"] {
        assert!(has(&h, l), "{l}");
    }
    tab(&mut h, "Hook CLI");
    assert!(has(&h, "Bật chính sách chặn prompt CLI") && has(&h, "Cài hook vào các profile") && has(&h, "Gỡ hook"));
    assert!(has(&h, "hook: đã cài 0/0 profile"));
    tab(&mut h, "OCR Popup");
    assert!(has(&h, "Giữ popup OCR nổi khi bấm ra ngoài"));
    tab(&mut h, "Phím tắt");
    assert!(has(&h, "Lưu phím tắt") && has(&h, "Ghi phím Live Translate"));
    tab(&mut h, "Kiểm tra nhanh");
    for l in ["Làm mới trạng thái", "Mở Local AI", "Mở Live Translate", "Mở Cảnh báo", "Mở Hook CLI", "Mở Phím tắt", "Thử Translation", "Thử Grammar"] {
        assert!(has(&h, l), "{l}");
    }
    assert!(has(&h, "Chưa kiểm tra."));
}

#[test]
fn defaults_load_from_empty_config_like_ui_html() {
    let h = fx(json!({}));
    let d = &h.state().page.draft;
    assert_eq!((d.interval.as_str(), d.warn.as_str(), d.block.as_str()), ("180", "80", "95"));
    assert!(d.token_refresh && d.ocr_topmost && d.show_label && d.show_5h && d.tooltip && d.reset5 && d.reset7);
    assert_eq!((d.wstyle.as_str(), d.wlabel.as_str(), d.wtheme.as_str(), d.wsort.as_str()), ("rings", "alias", "auto", "config"));
    assert_eq!((d.wfont.as_str(), d.wopac.as_str(), d.wmax.as_str()), ("100", "100", "0"));
}

#[test]
fn save_round_trips_and_clamps_like_collect_settings() {
    let mut h = fx(json!({"interval_sec": 200, "warn_pct": 80, "block_pct": 95}));
    {
        let d = &mut h.state_mut().page.draft;
        d.interval = "30".into(); // below the 90 s minimum
        d.warn = "70".into();
        d.block = "abc".into(); // NaN -> default 95
        d.notify = true;
        d.autostart = false;
    }
    click(&mut h, "Lưu cài đặt");
    let saved = h.state().saved();
    assert_eq!(saved["interval_sec"], json!(90));
    assert_eq!(saved["warn_pct"], json!(70));
    assert_eq!(saved["block_pct"], json!(95));
    assert_eq!(saved["notify_enabled"], json!(true));
    // The form now shows what was stored.
    assert_eq!(h.state().page.draft.interval, "90");
    assert_eq!(h.state_mut().toasts(), vec!["Đã lưu cài đặt".to_owned()]);
    // Loading the saved file again yields the same form.
    let again = Draft::from_config(&h.state().saved());
    assert_eq!(again.interval, "90");
    assert!(again.notify);
}

#[test]
fn save_sends_only_changed_fields() {
    let mut h = fx(json!({"warn_pct": 80}));
    // Another page (or process) changes a field after this page loaded: an unrelated save must not revert it.
    assert!(h.state_mut().controller.save_config(json!({"warn_pct": 55, "dash_rect": [1, 2, 3, 4]})));
    h.state_mut().page.draft.interval = "240".into();
    click(&mut h, "Lưu cài đặt");
    let saved = h.state().saved();
    assert_eq!(saved["interval_sec"], json!(240));
    assert_eq!(saved["warn_pct"], json!(55));
    assert_eq!(saved["dash_rect"], json!([1, 2, 3, 4]));
}

#[test]
fn widget_tab_applies_without_the_save_button() {
    let mut h = fx(json!({"widget_enabled": false}));
    tab(&mut h, "Widget");
    h.get_by_label("Hiện widget trên taskbar").click();
    h.run();
    assert_eq!(h.state().saved()["widget_enabled"], json!(true));
    // Typing is debounced (450 ms) and then written.
    h.state_mut().page.draft.wfont = "200".into(); // clamps to 150
    h.state_mut().page.touch(false);
    h.step();
    assert_ne!(h.state().saved().get("widget_font"), Some(&json!(150)));
    pump_until(&mut h, |fx| fx.saved().get("widget_font") == Some(&json!(150)));
}

#[test]
fn account_aliases_and_visibility_are_saved_with_the_form() {
    let cache = json!({"ts": cu_core::cache::now_ts(), "profiles": {"alpha": {"five": 1.0, "week": 2.0}, "beta": {"five": 3.0, "week": 4.0}}});
    let mut h = Fx::new(Settings::default(), json!({"aliases": {"gone": "GG", "alpha": "AA"}, "widget_hidden": ["beta", "gone"]})).harness();
    std::fs::write(h.state().dir.path().join("usage_cache.json"), cache.to_string()).unwrap();
    h.state_mut().controller.refresh();
    h.run();
    tab(&mut h, "Widget");
    let rows = h.state().page.profiles.clone().unwrap();
    assert_eq!(rows.iter().map(|r| (r.name.as_str(), r.alias.as_str(), r.show)).collect::<Vec<_>>(), vec![("alpha", "AA", true), ("beta", "", false)]);
    {
        let rows = h.state_mut().page.profiles.as_mut().unwrap();
        rows[0].alias = "  A1 ".into();
        rows[0].show = false;
        rows[1].show = true;
    }
    click(&mut h, "Lưu cài đặt");
    let saved = h.state().saved();
    assert_eq!(saved["aliases"], json!({"gone": "GG", "alpha": "A1"}));
    assert_eq!(saved["widget_hidden"], json!(["gone", "alpha"]));
}

#[test]
fn alerts_hooks_and_ocr_popup_values_are_saved() {
    let mut h = fx(json!({"notify_enabled": false, "notify_warn": false, "notify_block": false, "block_enabled": false}));
    tab(&mut h, "Cảnh báo");
    h.get_by_label("Hiện thông báo (toast)").click();
    h.run();
    h.get_by_label("…khi chạm ngưỡng chặn").click();
    h.run();
    tab(&mut h, "Hook CLI");
    h.get_by_label("Bật chính sách chặn prompt CLI").click();
    h.run();
    tab(&mut h, "OCR Popup");
    h.get_by_label("Giữ popup OCR nổi khi bấm ra ngoài").click();
    h.run();
    click(&mut h, "Lưu cài đặt");
    let saved = h.state().saved();
    assert_eq!(saved["notify_enabled"], json!(true));
    assert_eq!(saved["notify_block"], json!(true));
    assert_eq!(saved["notify_warn"], json!(false));
    assert_eq!(saved["block_enabled"], json!(true));
    assert_eq!(saved["ocr_popup_always_on_top"], json!(false));
}

#[test]
fn hook_install_and_uninstall_report_per_profile() {
    let mut h = Fx::new(Settings::default(), json!({})).harness();
    let prof = h.state().dir.path().join("prof");
    std::fs::create_dir_all(&prof).unwrap();
    std::fs::write(prof.join("settings.json"), "{}").unwrap();
    assert!(h.state_mut().controller.save_config(json!({"profiles": [{"name": "p1", "path": prof.to_string_lossy()}]})));
    h.run();
    tab(&mut h, "Hook CLI");
    assert!(has(&h, "hook: đã cài 0/1 profile"));
    click(&mut h, "Cài hook vào các profile");
    assert!(has(&h, "hook: đã cài 1/1 profile"));
    assert_eq!(h.state_mut().toasts(), vec!["p1: đã cài".to_owned()]);
    click(&mut h, "Gỡ hook");
    assert!(has(&h, "hook: đã cài 0/1 profile"));
}

#[test]
fn diagnostics_preview_copy_and_clear() {
    let mut h = fx(json!({}));
    click(&mut h, "Xem báo cáo");
    assert!(has(&h, "Báo cáo chưa được sao chép hay gửi đi."));
    let text = h.state().page.diag.text.clone().unwrap();
    assert!(text.contains("\"schema_version\": 1") && text.len() <= 4096);
    click(&mut h, "Sao chép JSON");
    assert!(has(&h, "Đã sao chép JSON."));
    // Leaving Chung drops the preview.
    tab(&mut h, "Widget");
    tab(&mut h, "Chung");
    assert!(h.state().page.diag.text.is_none());
}

#[test]
fn shortcut_recorder_records_chords_escape_and_clear() {
    let mut h = fx(json!({}));
    tab(&mut h, "Phím tắt");
    assert_eq!(h.state().page.shortcuts.fields[1], "Ctrl+Alt+G");
    click(&mut h, "Ghi phím OCR");
    assert_eq!(h.state().page.shortcuts.recording, Some(3));
    h.key_press_modifiers(Modifiers::CTRL | Modifiers::SHIFT, Key::K);
    h.run();
    assert_eq!(h.state().page.shortcuts.fields[3], "Ctrl+Shift+K");
    assert_eq!(h.state().page.shortcuts.recording, None);
    // Escape keeps the old value.
    click(&mut h, "Ghi phím Grammar");
    h.key_press(Key::Escape);
    h.run();
    assert_eq!(h.state().page.shortcuts.fields[1], "Ctrl+Alt+G");
    assert_eq!(h.state().page.shortcuts.recording, None);
    // A key without Ctrl/Alt is refused and recording continues.
    click(&mut h, "Ghi phím Grammar");
    h.key_press(Key::Q);
    h.run();
    assert_eq!(h.state().page.shortcuts.recording, Some(1));
    assert!(has(&h, "Cần giữ Ctrl hoặc Alt cùng phím."));
    // Backspace disables the shortcut.
    h.key_press(Key::Backspace);
    h.run();
    assert_eq!(h.state().page.shortcuts.fields[1], "");
}

#[test]
fn shortcut_validation_messages() {
    let mut h = fx(json!({}));
    tab(&mut h, "Phím tắt");
    h.state_mut().page.shortcuts.fields[2] = "Ctrl+Alt+G".into(); // same as Grammar
    click(&mut h, "Lưu phím tắt");
    assert!(has(&h, "Phím tắt bị trùng: Translate."));
    h.state_mut().page.shortcuts.fields[2] = "Q".into();
    click(&mut h, "Lưu phím tắt");
    assert!(has(&h, "Tổ hợp phím không hợp lệ: Translate."));
    // (A valid set would reach a real tray if one is running on this machine, so it is deliberately not saved here.)
}

#[test]
fn quick_check_opens_passively_and_runs_only_on_click() {
    let mut h = fx(json!({"local_ai_model": "gemma4:e2b", "notify_enabled": true, "notify_warn": true, "notify_block": false}));
    h.state_mut().page.qc.fake = Some(|op| match op {
        Operation::Refresh => json!({"code": "inventory", "listed": true, "helper": true, "ms": 5}),
        Operation::Translation => json!({"code": "match", "ms": 1234, "preview": "Robot có hai hộp xanh dương."}),
        Operation::Grammar => json!({"code": "mismatch", "ms": 20, "preview": "x"}),
    });
    tab(&mut h, "Kiểm tra nhanh");
    // Opening shows saved facts and "not checked", nothing ran.
    assert!(has(&h, "Đã lưu: Ollama · gemma4:e2b"));
    assert!(has(&h, "Đang bật trong Sig4a · Cảnh báo"));
    assert!(has(&h, "Chưa kiểm tra kết nối hoặc model.") && !h.state().page.qc.busy());
    assert!(has(&h, "• Grammar: Ctrl+Alt+G"));
    click(&mut h, "Làm mới trạng thái");
    pump_until(&mut h, |fx| !fx.page.qc.busy());
    assert_eq!(h.state().page.qc.status_of(Operation::Refresh), "Vừa kiểm tra.");
    assert!(has(&h, "Ollama phản hồi và có model đã chọn trong danh sách. Chưa chạy mẫu."));
    assert!(has(&h, "Đã thấy bộ chạy trong gói. Chưa thử thiết bị hoặc nhận dạng."));
    click(&mut h, "Thử Translation");
    pump_until(&mut h, |fx| !fx.page.qc.busy());
    assert_eq!(h.state().page.qc.status_of(Operation::Translation), "Translation · Mẫu khớp. Ollama báo Cloud đã tắt. · 1.23 giây");
    assert!(has(&h, "Robot có hai hộp xanh dương."));
    click(&mut h, "Thử Grammar");
    pump_until(&mut h, |fx| !fx.page.qc.busy());
    assert_eq!(h.state().page.qc.status_of(Operation::Grammar), "Grammar · Có phản hồi, mẫu chưa khớp; xem kết quả. · 0.02 giây");
    // The AI slot is released again.
    assert!(!crate::AI_BUSY.load(Ordering::Acquire));
}

#[test]
fn quick_check_is_refused_while_the_ai_slot_is_taken_and_dropped_on_save() {
    let mut h = fx(json!({}));
    h.state_mut().page.qc.fake = Some(|_| {
        std::thread::sleep(std::time::Duration::from_millis(150));
        json!({"code": "match", "ms": 1, "preview": "late"})
    });
    tab(&mut h, "Kiểm tra nhanh");
    crate::AI_BUSY.store(true, Ordering::Release);
    click(&mut h, "Thử Grammar");
    crate::AI_BUSY.store(false, Ordering::Release);
    assert_eq!(h.state().page.qc.status_of(Operation::Grammar), "Grammar · Local AI đang bận. Hãy thử lại khi công việc hiện tại kết thúc.");
    // Start a slow check, then change a saved setting: the late result must never appear.
    click(&mut h, "Thử Translation");
    assert!(h.state().page.qc.busy());
    h.state_mut().page.draft.warn = "61".into();
    click(&mut h, "Lưu cài đặt");
    assert!(!h.state().page.qc.busy());
    std::thread::sleep(std::time::Duration::from_millis(300));
    h.run();
    assert_eq!(h.state().page.qc.status_of(Operation::Translation), "Chưa thử.");
    assert!(!has(&h, "late"));
    // Wait for the worker to release the shared slot before other tests.
    for _ in 0..100 {
        if !crate::AI_BUSY.load(Ordering::Acquire) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!crate::AI_BUSY.load(Ordering::Acquire));
}

#[test]
fn quick_check_destinations_switch_tab_or_navigate() {
    let mut h = fx(json!({}));
    tab(&mut h, "Kiểm tra nhanh");
    click(&mut h, "Mở Cảnh báo");
    assert_eq!(h.state().page.tab, Tab::Alerts);
    tab(&mut h, "Kiểm tra nhanh");
    click(&mut h, "Mở Local AI");
    assert_eq!(h.state().navigated(), Some("localai"));
    tab(&mut h, "Local AI readiness");
    assert_eq!(h.state().navigated(), Some("localai"));
}
