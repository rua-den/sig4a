//! Live page tests: a fake backend (no audio, helper, network or installer) plus kittest renders.

use super::*;
use serde_json::Map;

struct Fake {
    calls: Vec<(String, Vec<Value>)>,
    phase: &'static str,
    visible: bool,
    devices: Vec<Value>,
    model: Value,
}

impl Fake {
    fn new() -> Fake {
        Fake { calls: vec![], phase: "idle", visible: true, devices: vec![], model: json!({"active":false,"state":"unchecked"}) }
    }

    fn state(&self) -> Value {
        json!({"phase":self.phase,"listing":false,"code":null,"checking":false,"check":null,"devices":self.devices,"en":"","vi":null,"vi_seq":null,"transcript_version":1})
    }

    fn names(&self) -> Vec<&str> {
        self.calls.iter().map(|(m, _)| m.as_str()).collect()
    }

    fn count(&self, m: &str) -> usize {
        self.calls.iter().filter(|(n, _)| n == m).count()
    }
}

impl LiveApi for Fake {
    fn call(&mut self, method: &str, args: &[Value]) -> Result<Value, String> {
        self.calls.push((method.to_owned(), args.to_vec()));
        match method {
            "live_start" => self.phase = "listening",
            "live_pause" => self.phase = "paused",
            "live_stop" => self.phase = "idle",
            "live_list" => {
                self.devices = vec![json!({"id":"mic-1","name":"Test mic","source":"mic","is_default":true}), json!({"id":"out-1","name":"Speakers","source":"playback","is_default":true})]
            }
            "live_view" if args[0] == json!(false) => self.phase = "idle",
            "live_model_install" => return Ok(json!({"active":false,"state":"awaiting_heartbeat","session":3,"challenge":"0123456789abcdef0123456789abcdef"})),
            "live_model_heartbeat" => self.model = json!({"active":true,"session":3,"state":"downloading","received":155_000_000u64}),
            "live_model_verify" => self.model = json!({"active":false,"state":"failed","code":"not_installed"}),
            "live_model_state" => return Ok(self.model.clone()),
            "live_model_cancel" => self.model = json!({"active":true,"session":3,"state":"cancelling"}),
            "live_heartbeat" | "live_pin" => return Ok(Value::Null),
            _ => {}
        }
        Ok(self.state())
    }

    fn window_visible(&self) -> bool {
        self.visible
    }
}

fn open(api: &mut Fake) -> LiveView {
    let mut v = LiveView::new();
    v.open(api, &Map::new());
    v
}

#[test]
fn opening_the_page_has_no_side_effects() {
    let mut api = Fake::new();
    let mut v = open(&mut api);
    v.tick(&mut api, Instant::now());
    for banned in ["live_list", "live_start", "live_check_start", "live_model_install", "live_model_verify", "live_pin", "live_pause", "live_stop"] {
        assert_eq!(api.count(banned), 0, "{banned} called on open: {:?}", api.names());
    }
    assert_eq!(api.count("live_view"), 1);
    assert!(api.calls[0].1[1].as_str().is_some_and(|t| t.len() == 32 && t.bytes().all(|b| b.is_ascii_hexdigit())));
    assert_eq!(v.status(), copy::STATUS_IDLE);
    assert_eq!(v.model_status(), copy::MODEL_INITIAL);
    assert!(v.controls().start && !v.controls().pause && !v.controls().stop);
}

#[test]
fn start_pause_resume_stop_state_machine() {
    let mut api = Fake::new();
    let mut v = open(&mut api);
    v.apply(&mut api, Act::Start);
    let start = api.calls.iter().find(|(m, _)| m == "live_start").unwrap().1[0].clone();
    assert_eq!(start["source"], "playback");
    assert_eq!(start["device_id"], Value::Null);
    assert_eq!(start["translate"], true);
    assert_eq!(v.lamp(), ("● Đang nghe", true));
    let c = v.controls();
    assert!(!c.start && c.pause && c.stop && !c.source && !c.refresh && !c.check_start);
    v.apply(&mut api, Act::Pause);
    assert_eq!(v.lamp().0, "Tạm dừng · Không nghe");
    let c = v.controls();
    assert!(c.start && c.resume && !c.pause && c.stop && !c.check_start);
    assert_eq!(v.status(), copy::STATUS_PAUSED);
    v.apply(&mut api, Act::Start); // Tiếp tục
    assert_eq!(api.count("live_start"), 2);
    v.apply(&mut api, Act::Stop);
    assert_eq!(v.lamp().0, "Chưa nghe");
    assert!(!v.controls().stop);
    // A disabled control never reaches the backend.
    v.apply(&mut api, Act::Pause);
    assert_eq!(api.count("live_pause"), 1);
}

#[test]
fn mic_needs_an_explicit_device_and_listing_is_a_click() {
    let mut api = Fake::new();
    let mut v = open(&mut api);
    v.apply(&mut api, Act::Source(Source::Mic));
    assert!(!v.controls().start && !v.controls().check_start);
    assert_eq!(api.count("live_list"), 0);
    v.apply(&mut api, Act::Refresh);
    assert_eq!(api.count("live_list"), 1);
    v.apply(&mut api, Act::Device(Some("mic-1".into())));
    assert!(v.controls().start);
    v.apply(&mut api, Act::Gain(12));
    v.apply(&mut api, Act::Start);
    let start = api.calls.iter().find(|(m, _)| m == "live_start").unwrap().1[0].clone();
    assert_eq!((start["source"].as_str(), start["device_id"].as_str(), start["gain_db"].as_u64()), (Some("mic"), Some("mic-1"), Some(12)));
}

#[test]
fn gain_is_returned_for_saving_and_restored_from_config() {
    let mut api = Fake::new();
    let mut v = open(&mut api);
    v.apply(&mut api, Act::Source(Source::Mic));
    assert_eq!(v.apply(&mut api, Act::Gain(18)), Some((1, 18)));
    assert_eq!(v.apply(&mut api, Act::Gain(7)), None);
    let cfg = json!({"live_gain_mic": 24, "live_gain_playback": 5}).as_object().unwrap().clone();
    let mut v2 = LiveView::new();
    v2.open(&mut api, &cfg);
    assert_eq!(v2.gain, [0, 24]);
}

#[test]
fn leaving_the_page_releases_the_lease_with_the_same_token() {
    let mut api = Fake::new();
    let mut v = open(&mut api);
    v.apply(&mut api, Act::Start);
    let token = api.calls[0].1[1].clone();
    v.leave(&mut api);
    let (m, a) = api.calls.last().unwrap();
    assert_eq!((m.as_str(), &a[0], &a[1]), ("live_view", &json!(false), &token));
    assert_eq!(api.phase, "idle");
    assert!(!v.is_open());
    let n = api.calls.len();
    v.tick(&mut api, Instant::now() + Duration::from_secs(5));
    v.leave(&mut api);
    assert_eq!(api.calls.len(), n, "a closed lease must not talk to the backend");
}

#[test]
fn hidden_or_minimized_window_stops_heartbeats_and_asks_the_backend_to_drop_the_session() {
    let mut api = Fake::new();
    let mut v = open(&mut api);
    let t0 = Instant::now();
    v.tick(&mut api, t0 + Duration::from_secs(1));
    let beats = api.count("live_heartbeat");
    assert!(beats >= 1);
    api.visible = false;
    let polls = api.count("live_state");
    v.visibility(&mut api, false);
    assert_eq!(api.count("live_state"), polls + 1, "the backend lease check runs at once");
    for s in 2..8 {
        v.tick(&mut api, t0 + Duration::from_secs(s));
    }
    assert_eq!(api.count("live_heartbeat"), beats, "no heartbeat while hidden");
    api.visible = true;
    v.visibility(&mut api, true);
    v.tick(&mut api, t0 + Duration::from_secs(9));
    assert!(api.count("live_heartbeat") > beats);
    assert_eq!(api.count("live_start"), 0, "coming back never restarts capture");
}

#[test]
fn backend_view_lost_is_explained_in_vietnamese() {
    let mut v = LiveView::new();
    v.render(&json!({"phase":"idle","listing":false,"code":"view_lost","devices":[],"checking":false,"check":null}));
    assert_eq!(v.status(), "Không còn thấy cửa sổ phụ đề. Phiên đã dừng. Bấm Bắt đầu khi muốn nghe lại.");
    for code in ["backend_missing", "model_missing", "device_missing", "device_lost", "permission_denied", "translation_unavailable", "consent_required", "busy", "timeout", "protocol_error", "internal"] {
        v.render(&json!({"phase":"idle","listing":false,"code":code,"devices":[],"checking":false,"check":null}));
        assert!(!v.status().is_empty() && v.status() != copy::STATUS_UNKNOWN_CODE, "{code}");
    }
}

#[test]
fn transcript_rows_and_translation_states() {
    let mut v = LiveView::new();
    v.render(&json!({"phase":"listening","listing":false,"code":null,"devices":[],"checking":false,"check":null,"vi_seq":2,"transcript_version":5,
        "transcript":[{"seq":1,"en":"one","vi":"một"},{"seq":2,"en":"two","vi":null,"vi_skipped":true,"vi_skip_reason":"evicted"},{"seq":3,"en":"three","vi":null}]}));
    assert_eq!(v.transcript_version, 5);
    let vi: Vec<String> = v.rows.iter().map(|r| v.vi_text(r)).collect();
    assert_eq!(vi, ["một", "Hàng đợi đầy", "Đang chờ dịch"]);
    v.render(&json!({"phase":"listening","listing":false,"code":"translation_unavailable","devices":[],"checking":false,"check":null,"vi_seq":0,"transcript_version":5}));
    assert_eq!(v.vi_text(&v.rows[2].clone()), "Không dịch được");
    // Not listening: captions are cleared and the version resets.
    v.render(&json!({"phase":"paused","listing":false,"code":null,"devices":[],"checking":false,"check":null}));
    assert!(v.rows.is_empty() && v.transcript_version == 0);
}

#[test]
fn translate_toggle_and_english_only() {
    let mut api = Fake::new();
    let mut v = open(&mut api);
    assert!(v.translate && v.vi_placeholder() == copy::VI_WAITING);
    v.apply(&mut api, Act::EnglishOnly);
    assert!(!v.translate && v.vi_placeholder() == copy::VI_OFF);
    v.apply(&mut api, Act::Translate(true));
    v.apply(&mut api, Act::Start);
    v.apply(&mut api, Act::Translate(false)); // locked while listening
    assert!(v.translate);
}

#[test]
fn model_install_needs_a_click_then_a_fresh_challenge_heartbeat() {
    let mut api = Fake::new();
    let mut v = open(&mut api);
    v.tick(&mut api, Instant::now());
    assert_eq!(api.count("live_model_install"), 0);
    v.apply(&mut api, Act::ModelInstall);
    assert_eq!(v.model_status(), copy::MODEL_ASKING_INSTALL);
    assert_eq!(api.count("live_model_install"), 0, "the Windows dialog opens on the next frame, after the status painted");
    v.tick(&mut api, Instant::now() + Duration::from_secs(1));
    assert_eq!(api.count("live_model_install"), 1);
    let hb = api.calls.iter().find(|(m, _)| m == "live_model_heartbeat").expect("challenge heartbeat");
    assert_eq!(hb.1[1], json!("0123456789abcdef0123456789abcdef"));
    assert!(v.model.active && v.model.state == "downloading");
    assert_eq!(v.model_status(), "Đang tải model tiếng Anh… 155 / 310 MB");
    let c = v.controls();
    assert!(c.model_cancel && !c.model_install && !c.model_verify && !c.start && !c.gain);
    v.apply(&mut api, Act::ModelCancel);
    assert_eq!(api.count("live_model_cancel"), 1);
}

#[test]
fn model_verify_reports_exact_error_copy() {
    let mut api = Fake::new();
    let mut v = open(&mut api);
    v.apply(&mut api, Act::ModelVerify);
    assert_eq!(v.model_status(), copy::MODEL_ASKING_VERIFY);
    v.tick(&mut api, Instant::now() + Duration::from_secs(1));
    assert_eq!(v.model_status(), "Chưa có model tiếng Anh trong thư mục ứng dụng.");
    assert_eq!(api.count("live_model_install"), 0);
}

#[test]
fn audio_check_commands_and_copy() {
    let mut api = Fake::new();
    let mut v = open(&mut api);
    v.apply(&mut api, Act::CheckStart);
    let p = api.calls.iter().find(|(m, _)| m == "live_check_start").unwrap().1[0].clone();
    assert!(p.get("translate").is_none() && p["gain_db"] == 0);
    v.render(&json!({"phase":"listening","listing":false,"code":null,"devices":[],"checking":true,"check":{"phase":"listening","level":40,"model":false,"sample":null,"outcome":null}}));
    assert_eq!(v.lamp().0, "● Đang nghe thử");
    assert_eq!(v.vi_placeholder(), copy::VI_CHECKING);
    let c = v.controls();
    assert!(c.check_stop && !c.stop && !c.pause && !c.start);
    assert_eq!(copy::check_label("silent"), "Không thấy tín hiệu đủ rõ cho nhận giọng. Kiểm tra nguồn, phát tiếng hoặc nói vào micro rồi thử lại.");
}

// ---- rendered page ------------------------------------------------------------------------------------------

mod render {
    use super::*;
    use crate::native::tests::{app_in, harness};
    use egui::Role;
    use egui_kittest::kittest::Queryable;

    #[test]
    fn page_renders_copy_without_any_backend_side_effect_and_leaving_revokes_the_lease() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = harness(app_in(dir.path()));
        h.run();
        h.get_by_role_and_label(Role::Tab, "Live Translate").click();
        h.run();
        for text in [copy::KICKER.to_uppercase().as_str(), "Bắt đầu", "Tạm dừng", "Dừng", "Chưa nghe", copy::STATUS_IDLE, copy::PRIVACY, "English", "Tiếng Việt", copy::EN_PLACEHOLDER, copy::VI_WAITING, copy::SETTINGS] {
            assert!(h.query_all_by_label(text).count() >= 1, "missing copy: {text}");
        }
        assert!(h.state_mut().controller_for_test().live_page_token().is_some());
        assert!(!h.state_mut().controller_for_test().pump_live(), "opening the page starts no helper");
        // Settings are collapsed until clicked; then the model card and audio controls appear.
        h.get_by_label(copy::SETTINGS).click();
        h.run();
        for text in [copy::FIELD_SOURCE, copy::FIELD_DEVICE, copy::FIELD_GAIN, copy::TRANSLATE, copy::ENGLISH_ONLY, copy::PIN, copy::MODEL_HEADING, copy::MODEL_VERIFY, copy::MODEL_INSTALL, copy::REFRESH, copy::CHECK_START, copy::CHECK_STOP, copy::VI_WARNING, copy::HINT_PLAYBACK, copy::MODEL_INITIAL] {
            assert!(h.query_all_by_label(text).count() >= 1, "missing copy: {text}");
        }
        assert!(!h.state_mut().controller_for_test().pump_live());
        // Leaving the page releases the lease; coming back takes a fresh one.
        let first = h.state_mut().controller_for_test().live_page_token().unwrap();
        h.get_by_role_and_label(Role::Tab, "Tổng quan").click();
        h.run();
        assert_eq!(h.state_mut().controller_for_test().live_page_token(), None);
        h.get_by_role_and_label(Role::Tab, "Live Translate").click();
        h.run();
        let second = h.state_mut().controller_for_test().live_page_token().unwrap();
        assert_ne!(first, second);
    }

    #[test]
    fn hiding_or_closing_the_window_releases_the_lease() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = harness(app_in(dir.path()));
        h.run();
        h.get_by_role_and_label(Role::Tab, "Live Translate").click();
        h.run();
        assert!(h.state_mut().controller_for_test().live_page_token().is_some());
        // hide_on_close: the close request stops Live first, the window only hides.
        let ctx = h.ctx.clone();
        h.state_mut().leave_for_close(&ctx, false);
        assert_eq!(h.state_mut().controller_for_test().live_page_token(), None);
        // Coming back opens a fresh lease and does not start anything.
        h.run();
        assert!(h.state_mut().controller_for_test().live_page_token().is_some());
        assert!(!h.state_mut().controller_for_test().pump_live());
        // Minimized: the lease check runs without frames and nothing keeps capturing.
        h.state_mut().controller_for_test().set_visible_for_test(false);
        h.state_mut().sync_for_test(&ctx);
        assert!(!h.state_mut().controller_for_test().pump_live());
    }
}
