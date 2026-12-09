//! claude-usage dashboard: its own short-lived process (RAM is freed on close), frameless wry/WebView2 window that
//! shows the same `ui.html` as the Python build through a small pywebview-compatible bridge (`shim.js`).
//! Port of `dashboard.py`; the data/actions half is in `api.rs`, the geometry rules in `geom.rs`.
#![windows_subsystem = "windows"]

mod api;
mod diagnostics_export;
mod geom;
mod live;
mod model_setup;
mod model_setup_path;
mod native;
mod quick_check;
mod quick_check_transport;
mod region;
mod setup;
mod setup_trust;
mod win;
mod window_ops;

use api::Core;
use geom::{MIN_H, MIN_W};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tao::dpi::{LogicalSize, PhysicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Window, WindowBuilder};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{WM_COPYDATA, WM_NCDESTROY};
use wry::{http, WebContext, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

const UI_HTML: &str = include_str!("../../../ui.html");
const SHIM: &str = include_str!("shim.js");
// Wry 0.55 remaps this internal custom scheme to this exact WebView2
// HTTPS URL. Its response comes from memory; it is not a network server.
const DASHBOARD_SCHEME: &str = "sig4a-bundled";
const DASHBOARD_BUNDLE_URL: &str = "sig4a-bundled://localhost/dashboard.html";
const DASHBOARD_DOCUMENT_URL: &str = "https://sig4a-bundled.localhost/dashboard.html";
const QUICK_CHECK_DOCUMENT_URL: &str = "https://sig4a-bundled.localhost/dashboard.html?view=quick-check";
const QUICK_CHECK_BUNDLE_URL: &str = "sig4a-bundled://localhost/dashboard.html?view=quick-check";


const PERSIST_DELAY: Duration = Duration::from_millis(800);
const READY_TIMEOUT: Duration = Duration::from_secs(4);
const QUICK_PRESENT_TIMEOUT: Duration = Duration::from_secs(8);
const LIVE_LEASE: Duration = Duration::from_secs(3);

enum Ev {
    Call(u64, String, Vec<Value>),
    DiagnosticsPreview { id: u64, valid_args: bool },
    Done(u64, Result<Value, String>),
    QcCall(quick_check::Call, u64, bool),
    QcDone(quick_check::Call, u64, Value),
    QuickTool(String, String),
    OpenLive,
    LiveNavigation { replaces_document: bool },
    OcrDone(Option<u64>, Result<Option<region::Capture>, String>),
}

fn bundled_document(uri: &str) -> bool {
    matches!(uri, DASHBOARD_DOCUMENT_URL | QUICK_CHECK_DOCUMENT_URL)
}

fn qc_reply(call: &quick_check::Call, epoch: u64, value: Value) -> String {
    // Distinct from generic __cu_resolve. The document witness prevents an
    // asynchronously evaluating script from settling a new document's reused id.
    format!("window.__cu_qc_resolve?.({},{},{},{value})", call.id,
        json!(call.document), json!(format!("{epoch:016x}")))
}

fn revoke_page_for_navigation(page: &mut Option<String>, heartbeat: &mut Option<Instant>, replaces_document: bool) {
    *heartbeat = None;
    if replaces_document { *page = None; }
}

fn bridge_result(id: u64, result: Result<Value, String>) -> String {
    match result {
        Ok(value) => format!("__cu_resolve({id},true,{value})"),
        Err(error) => format!("__cu_resolve({id},false,{})", json!(error)),
    }
}
static OCR_BUSY: AtomicBool = AtomicBool::new(false);
static AI_BUSY: AtomicBool = AtomicBool::new(false);

struct QuickCheckAiSlot;
impl Drop for QuickCheckAiSlot {
    fn drop(&mut self) { AI_BUSY.store(false, Ordering::Release); }
}

/// Only the current hidden view can authorize showing the native popup.
#[derive(Default)]
struct QuickPresentation {
    generation: u64,
    pending: Option<u64>,
    deadline: Option<Instant>,
}

impl QuickPresentation {
    /// Accepting a crop blocks another picker even before WebView can receive a token.
    fn await_render(&mut self, now: Instant) {
        self.deadline.get_or_insert(now + QUICK_PRESENT_TIMEOUT);
    }

    fn awaiting_render(&self) -> bool {
        self.deadline.is_some()
    }

    fn begin(&mut self) -> u64 {
        self.await_render(Instant::now());
        self.generation += 1;
        self.pending = Some(self.generation);
        self.generation
    }

    fn invalidate(&mut self) {
        self.pending = None;
        self.deadline = None;
    }

    fn acknowledge(&mut self, token: Option<u64>) -> bool {
        if token.is_none() || self.pending != token {
            return false;
        }
        self.invalidate();
        true
    }
}

fn anchor_capture(hwnd: isize, bounds: [i32; 4]) {
    let area = win::capture_work_area(bounds, hwnd);
    // Move the hidden HWND to its destination before measuring that monitor's DPI.
    win::place(hwnd, geom::capture_popup(bounds, area, 1.0));
    let scale = win::window_scale(hwnd);
    win::place(hwnd, geom::capture_popup(bounds, area, scale));
}

fn start_capture(id: Option<u64>, window: &Window, proxy: &EventLoopProxy<Ev>) -> bool {
    if OCR_BUSY.swap(true, Ordering::AcqRel) {
        return false;
    }
    window.set_visible(false);
    let proxy = proxy.clone();
    std::thread::spawn(move || {
        let _ = proxy.send_event(Ev::OcrDone(id, region::capture()));
    });
    true
}


unsafe extern "system" fn quick_subclass(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wp: usize,
    lp: isize,
    _id: usize,
    data: usize,
) -> isize {
    if msg == cu_core::hotkeys::LIVE_OPEN_MESSAGE && data != 0 {
        let _ = (&*(data as *const EventLoopProxy<Ev>)).send_event(Ev::OpenLive);
        return 1;
    }
    if msg == WM_COPYDATA && data != 0 && lp != 0 {
        let cds = &*(lp as *const COPYDATASTRUCT);
        if cds.dwData == 0x4b5442 && cds.cbData <= 32 * 1024 && !cds.lpData.is_null() {
            let bytes = std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize);
            if let Ok(v) = serde_json::from_slice::<[String; 2]>(bytes) {
                if v[0].len() <= 32
                    && v[1].len() <= 32 * 1024
                    && matches!(v[0].as_str(), "grammar" | "translation" | "ocr")
                {
                    let _ = (&*(data as *const EventLoopProxy<Ev>))
                        .send_event(Ev::QuickTool(v[0].clone(), v[1].clone()));
                    return 1;
                }
            }
        }
    }
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(quick_subclass), 1);
        drop(Box::from_raw(data as *mut EventLoopProxy<Ev>));
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

struct Geo {
    user_sized: bool,
    maximized: bool,
    normal: Option<[i32; 4]>,
    persist_at: Option<Instant>,
}

struct App {
    core: Core,
    hwnd: isize,
    quick_mode: bool,
    anchored: bool,
    geo: Geo,
    ready: bool,
    live: live::Live,
    model_setup: model_setup::ModelSetup,
    qc: quick_check::View,
    live_page: Option<String>,
    live_heartbeat: Option<Instant>,
    live_pending: bool,
    quick_pending: Option<(String, String)>,
    /// `--e2e` result path: multi-stage scripts hand control to the test through `<out>.<stage>` files.
    #[cfg(any(debug_assertions, feature = "e2e"))]
    e2e_out: Option<String>,
}

impl App {
    fn persist_soon(&mut self) {
        self.geo.persist_at = Some(Instant::now() + PERSIST_DELAY);
    }

    /// Remember the size the user picked (the normal rect while maximized). Only when the user chose one.
    fn persist_now(&mut self) {
        self.geo.persist_at = None;
        if !self.geo.user_sized {
            return;
        }
        let r = match (self.geo.maximized, self.geo.normal) {
            (true, Some(n)) => n,
            _ => win::rect(self.hwnd),
        };
        if r[2] < MIN_W / 2 || r[3] < MIN_H / 2 {
            return; // window already gone: keep the last good size
        }
        self.core.set_dash_rect(Some(r));
    }

    /// `hide`: hide at once (feels instant), save the size, end the process.
    fn close(&mut self) -> ! {
        win::hide(self.hwnd);
        self.live.close();
        self.model_setup.view_lost();
        self.qc.invalidate();
        if !self.quick_mode { self.persist_now(); }
        win::terminate()
    }

    fn restore_saved(&mut self) {
        let (sw, sh) = win::screen();
        if let Some(r) = geom::restore_rect(&self.core.saved_rect(), sw, sh) {
            win::place(self.hwnd, r);
            self.geo.user_sized = true;
        }
    }

    fn check_live_lease(&mut self, now: Instant) {
        let visible = win::visible_live_window(self.hwnd);
        let waiting_for_post_modal = self.live_page.as_deref().is_some_and(|page| self.model_setup.awaiting_heartbeat(page, now));
        if !visible || (self.live_heartbeat.is_none_or(|seen| now.saturating_duration_since(seen) >= LIVE_LEASE) && !waiting_for_post_modal) {
            self.live_heartbeat = None;
            self.live.view_lost();
            self.model_setup.view_lost();
        }
    }

    fn record_live_heartbeat(&mut self, now: Instant) {
        if win::visible_live_window(self.hwnd) {
            self.live_heartbeat = Some(now);
            self.live.renew_view(now + LIVE_LEASE);
            self.model_setup.renew_view(now + LIVE_LEASE);
        }
    }

    fn live_token(value: Option<&Value>) -> Option<&str> {
        value.and_then(Value::as_str).filter(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
    }

    fn live_page_matches(&self, value: Option<&Value>) -> bool {
        Self::live_token(value).is_some_and(|token| self.live_page.as_deref() == Some(token))
    }

    fn call(&mut self, window: &dyn window_ops::WindowOps, m: &str, a: &[Value]) -> Result<Value, String> {
        let f = |i: usize| a.get(i).and_then(Value::as_f64).unwrap_or(0.0);
        let c = &self.core;
        Ok(match m {
            "shortcut_status" => {
                use cu_core::hotkeys as hk;
                match win::tray_call(hk::STATUS_MESSAGE, None) {
                    Some(n) if (hk::STATUS..hk::STATUS + hk::STATUS_COUNT).contains(&n) => json!({"code":"ok","unavailable":n - hk::STATUS}),
                    Some(hk::DISABLED) => json!({"code":"disabled"}),
                    _ => json!({"code":"tray"}),
                }
            }
            "shortcut_save" => {
                use cu_core::hotkeys as hk;
                let bindings = match hk::parse(a.first().unwrap_or(&Value::Null)) {
                    Ok(bindings) => bindings,
                    Err((i, duplicate)) => return Ok(json!({"code":if duplicate {"duplicate"} else {"invalid"}, "action":hk::KEYS[i]})),
                };
                let bindings = hk::value(bindings);
                match win::tray_call(WM_COPYDATA, Some(bindings.to_string().as_bytes())) {
                    Some(hk::OK) => json!({"code":"ok","bindings":bindings}),
                    Some(hk::IO_ERROR) => json!({"code":"io"}),
                    Some(hk::DISABLED) => json!({"code":"disabled"}),
                    Some(n) if (hk::CONFLICT..hk::CONFLICT + hk::COUNT).contains(&n) => json!({"code":"conflict","action":hk::KEYS[n - hk::CONFLICT]}),
                    _ => json!({"code":"tray"}),
                }
            }
            "live_view" if !self.quick_mode => {
                let Some(token) = Self::live_token(a.get(1)) else { return Ok(Value::Null); };
                if a.first().and_then(Value::as_bool) == Some(true) {
                    // Startup readiness may be finishing its read-only inventory on the
                    // shared helper. Release that bounded worker before Live owns the page.
                    if self.live.call("live_state", &Value::Null)["listing"].as_bool() == Some(true) {
                        self.live.close();
                    }
                    if self.live_page.as_deref() != Some(token) {
                        self.live.view_lost();
                    self.model_setup.view_lost();
                        self.live_page = Some(token.to_owned());
                    }
                    self.record_live_heartbeat(Instant::now());
                } else if self.live_page.as_deref() == Some(token) {
                    self.live_page = None;
                    self.live_heartbeat = None;
                    self.live.stop(false);
                    self.model_setup.view_lost();
                    window.set_topmost(false);
                }
                self.live.call("live_state", &Value::Null)
            }
            "live_heartbeat" if !self.quick_mode && self.live_page_matches(a.first()) => {
                let now = Instant::now();
                self.check_live_lease(now);
                self.record_live_heartbeat(now);
                Value::Null
            }
            "live_pin" if !self.quick_mode && self.live_page_matches(a.get(1)) => {
                window.set_topmost(a.first().and_then(Value::as_bool).unwrap_or(false));
                Value::Bool(true)
            }
            "live_list" | "live_start" | "live_stop" | "live_pause" | "live_state" |
            "live_check_start" | "live_check_stop" | "live_check_clear"
                if !self.quick_mode && self.live_page_matches(a.get(1)) =>
            {
                self.check_live_lease(Instant::now());
                if matches!(m, "live_start" | "live_check_start") && self.live_heartbeat.is_none() {
                    return Ok(self.live.call("live_state", &Value::Null));
                }
                let install_pending = self.live_page.as_deref().is_some_and(|page| self.model_setup.awaiting_heartbeat(page, Instant::now()));
                if matches!(m, "live_list" | "live_start" | "live_check_start") && (self.model_setup.busy() || install_pending) {
                    return Ok(json!({"phase":"idle","code":"busy","devices":[],"checking":false,"check":null,"en":"","vi":null}));
                }
                self.live.call(m, a.first().unwrap_or(&Value::Null))
            }
            "live_model_state" if !self.quick_mode && self.live_page_matches(a.first()) && a.len()==1 => {
                self.check_live_lease(Instant::now());
                if self.live_heartbeat.is_none() { return Ok(json!({"active":false,"state":"unchecked"})); }
                self.model_setup.state()
            }
            "live_model_install" if !self.quick_mode && self.live_page_matches(a.first()) && a.len()==1 => {
                self.check_live_lease(Instant::now());
                let now=Instant::now();
                let state=self.live.call("live_state",&Value::Null);
                if !win::visible_live_window(self.hwnd) || self.live_heartbeat.is_none_or(|seen|now.saturating_duration_since(seen)>=LIVE_LEASE)
                    || state["phase"].as_str()!=Some("idle") || state["listing"].as_bool()==Some(true) || state["checking"].as_bool()==Some(true) || self.model_setup.busy() {
                    return Ok(json!({"active":false,"state":"failed","code":"busy"}));
                }
                let accepted=win::confirm_model_install(self.hwnd);
                if let Some((session,challenge))=self.model_setup.confirm_install(self.live_page.as_deref().unwrap_or(""),accepted,Instant::now()) {
                    json!({"active":false,"state":"awaiting_heartbeat","session":session,"challenge":challenge})
                } else if accepted { json!({"active":false,"state":"failed","code":"installer_internal"}) }
                else { json!({"active":false,"state":"declined"}) }
            }
            "live_model_heartbeat" if !self.quick_mode && self.live_page_matches(a.first()) && a.len()==2 => {
                // Only this fresh, post-dialog challenge heartbeat can resume the grant.
                // Capture its absolute lease deadline before launch; slow startup cannot extend it.
                let challenge=a.get(1).and_then(Value::as_str).unwrap_or("");
                let now=Instant::now();
                if win::visible_live_window(self.hwnd) {
                    let page=self.live_page.as_deref().unwrap_or("");
                    let live_state=self.live.call("live_state",&Value::Null);
                    let view_deadline=now+LIVE_LEASE;
                    if live_state["phase"].as_str()==Some("idle") && live_state["listing"].as_bool()!=Some(true)
                        && live_state["checking"].as_bool()!=Some(true) && !self.model_setup.busy()
                        && self.model_setup.heartbeat(page,challenge,now,view_deadline,self.hwnd) { self.record_live_heartbeat(now); }
                    else { self.model_setup.reject_pending(page,challenge,now); }
                }
                self.model_setup.state()
            }
            "live_model_verify" if !self.quick_mode && self.live_page_matches(a.first()) && a.len()==1 => {
                self.check_live_lease(Instant::now());
                let state=self.live.call("live_state",&Value::Null); let now=Instant::now();
                if !win::visible_live_window(self.hwnd) || self.live_heartbeat.is_none_or(|seen|now.saturating_duration_since(seen)>=LIVE_LEASE)
                    || state["phase"].as_str()!=Some("idle") || state["listing"].as_bool()==Some(true) || state["checking"].as_bool()==Some(true) || self.model_setup.busy() {
                    return Ok(json!({"active":false,"state":"failed","code":"busy"}));
                }
                let view_deadline=self.live_heartbeat.map(|seen|seen+LIVE_LEASE).unwrap_or(now);
                if self.model_setup.verify(view_deadline,self.hwnd).is_some() { self.model_setup.state() }
                else { json!({"active":false,"state":"failed","code":"busy"}) }
            }
            "live_model_cancel" if !self.quick_mode && self.live_page_matches(a.first()) && a.len()==2 => {
                let session=a.get(1).and_then(Value::as_u64).unwrap_or(0); self.model_setup.cancel(session); self.model_setup.state()
            }
            "open_toolbox" => Value::Bool(win::open_toolbox()),
            "state" => c.state(),
            "local_ai_settings" => c.local_ai_settings(),
            "local_ai_setup_status" if !self.quick_mode && a.is_empty() => setup::status(),
            "local_ai_setup_start" if !self.quick_mode && a.is_empty() => setup::start(),
            "local_ai_setup_wake" if !self.quick_mode && a.is_empty() => setup::wake(),
            "startup_readiness" if !self.quick_mode && a.len() == 1 && a[0].is_boolean() => {
                let refresh_audio = a[0].as_bool() == Some(true);
                let live = if refresh_audio { self.live.call("live_list", &Value::Null) } else { self.live.call("live_state", &Value::Null) };
                let snapshot = self.core.state();
                let cache_ready = snapshot["cache"]["profiles"].as_object().is_some_and(|p| !p.is_empty());
                let settings = self.core.local_ai_settings();
                let ai = json!({"local_ai_endpoint":settings["local_ai_endpoint"],"local_ai_backend":settings["local_ai_backend"],"local_ai_model":settings["local_ai_model"],"local_ai_managed":settings["local_ai_managed"]});
                let root = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
                let gemma_model = if settings["local_ai_backend"].as_str() == Some("ollama")
                    && settings["local_ai_endpoint"].as_str() == Some("http://127.0.0.1:11434")
                    && settings["local_ai_model"].as_str() == Some("gemma4:e2b") {
                    "configured; verified on Live Start"
                } else { "not_configured" };
                let english_model = root.as_ref().map_or("missing", |dir| {
                    let models = dir.join("live-translate").join("models");
                    if models.join("zipformer.current").exists() || models.join("zipformer").exists() { "installed_unverified" } else { "missing" }
                });
                let devices = live["devices"].as_array().map_or(0, Vec::len);
                json!({"claude": {"state":if cache_ready {"cached"} else {"missing"}}, "local_ai": ai,
                    "audio": {"phase": live["phase"], "listing": live["listing"], "device_count": devices, "code": live["code"]},
                    "english_model":english_model, "gemma_model":gemma_model})
            }
            "local_ai_setup_cancel" if !self.quick_mode && a.is_empty() => setup::cancel(),
            "test_notify" => c.flag(&c.paths.testflag),
            "refresh" => c.flag(&c.paths.flag),
            "hook_status" => c.hook_status(),
            "hook_install" => c.hook_install(),
            "hook_uninstall" => c.hook_uninstall(),
            "cleaner_scan" => c.cleaner_scan(Some(a.first().unwrap_or(&Value::Null))),
            "cleaner_status" => c.cleaner_status(),
            "cleaner_dups_scan" => c.cleaner_dups_scan(Some(a.first().unwrap_or(&Value::Null))),
            "cleaner_dups_status" => c.cleaner_dups_status(),
            "cleaner_tree_scan" => c.cleaner_tree_scan(a.first()),
            "cleaner_tree_cancel" => c.cleaner_tree_cancel(),
            "cleaner_tree_status" => c.cleaner_tree_status(),
            "cleaner_tree_children" => c.cleaner_tree_children(a.first().and_then(Value::as_u64)),
            "cleaner_tree_review" => c.cleaner_tree_review(a.first().and_then(Value::as_array).map_or(&[][..], |v| v.as_slice())),
            "cleaner_tree_cancel_review" => c.cleaner_tree_cancel_review(a.first().and_then(Value::as_str).unwrap_or("")),
            "cleaner_tree_delete" => c.cleaner_tree_delete(
                a.first().and_then(Value::as_array).map_or(&[][..], |v| v.as_slice()),
                a.get(1).and_then(Value::as_str).unwrap_or(""),
                a.get(2).and_then(Value::as_u64),
                a.get(3).and_then(Value::as_u64),
            ),
            "cleaner_tree_open" => c.cleaner_tree_open(a.first().and_then(Value::as_u64).unwrap_or(u64::MAX)),
            "cleaner_cancel_review" => c.cleaner_cancel_review(a.first().and_then(Value::as_str).unwrap_or("")),
            "cleaner_review" | "cleaner_clean" => {
                let ids: &[Value] = a
                    .first()
                    .and_then(Value::as_array)
                    .map_or(&[][..], |v| v.as_slice());
                let mode = a.get(1).and_then(Value::as_str).unwrap_or("");
                let scan_id = a.get(2).and_then(Value::as_str).unwrap_or("");
                if m == "cleaner_review" {
                    c.cleaner_review(ids, mode, scan_id)
                } else {
                    c.cleaner_clean(
                        ids, mode, scan_id, a.get(3).and_then(Value::as_str).unwrap_or(""),
                        a.get(4).and_then(Value::as_u64), a.get(5).and_then(Value::as_u64),
                    )
                }
            }
            "widget_unlock" => c.widget_unlock(),
            "widget_reset" => c.widget_reset(),
            "save" => c.save(a.first().unwrap_or(&Value::Null)),
            "hide" => self.close(),
            "minimize" => {
                window.minimize();
                Value::Null
            }
            "rect" => json!(win::rect(self.hwnd)),
            "set_rect" => {
                // resize by the user (edge handles): from now on the window no longer follows the content height
                self.geo.user_sized = true;
                self.geo.maximized = false;
                let r = [f(0) as i32, f(1) as i32, f(2) as i32, f(3) as i32];
                win::place(self.hwnd, [r[0], r[1], r[2].max(MIN_W), r[3].max(MIN_H)]);
                self.persist_soon();
                Value::Bool(true)
            }
            "work_area" => json!(win::work_area(self.hwnd)),
            "toggle_max" => {
                match (self.geo.maximized, self.geo.normal) {
                    (true, Some(n)) => {
                        win::place(self.hwnd, n);
                        self.geo.maximized = false;
                    }
                    _ => {
                        self.geo.normal = Some(win::rect(self.hwnd));
                        win::place(self.hwnd, win::work_area(self.hwnd));
                        self.geo.maximized = true;
                        self.geo.user_sized = true;
                    }
                }
                self.persist_soon();
                Value::Bool(true)
            }
            "auto_fit" => {
                // forget the chosen size: the window follows the content again
                self.geo.user_sized = false;
                self.geo.maximized = false;
                self.core.set_dash_rect(None);
                Value::Bool(true)
            }
            "win_state" => {
                json!({"user_sized": self.geo.user_sized, "maximized": self.geo.maximized})
            }
            // e2e only: `e2e_stage(name, data)` writes `<out>.<name>` (the test inspects the sandbox, edits files,
            // then creates `<out>.<name>.go`); `e2e_go(name)` tells whether the test released the stage.
            #[cfg(any(debug_assertions, feature = "e2e"))]
            "e2e_stage" | "e2e_go" => {
                let Some(out) = &self.e2e_out else {
                    return Err("not in e2e mode".into());
                };
                let name = a.first().and_then(Value::as_str).unwrap_or("");
                if m == "e2e_stage" {
                    let _ = std::fs::write(
                        format!("{out}.{name}"),
                        a.get(1).map_or("null".into(), Value::to_string),
                    );
                    Value::Bool(true)
                } else {
                    Value::Bool(std::path::Path::new(&format!("{out}.{name}.go")).exists())
                }
            }
            "page_ready" => {
                self.ready = true;
                Value::Bool(true)
            }
            "fit" => {
                if self.anchored || self.geo.user_sized || self.geo.maximized {
                    return Ok(Value::Bool(false)); // the user's size wins
                }
                let scale = window.scale_factor();
                let cur = win::rect(self.hwnd);
                win::place(self.hwnd, geom::fit_rect_in_area(cur, f(0), scale, win::work_area(self.hwnd)));
                Value::Bool(true)
            }
            _ => return Err(format!("unknown method: {m}")),
        })
    }
}

/// WebView2 data folder for this run inside our own data dir; older ones (left behind because the process is
/// killed on close) are swept in the background. A folder still in use is locked and simply stays.
fn storage_dir(data: &Path) -> PathBuf {
    let root = data.join("webview");
    let mine = root.join(std::process::id().to_string());
    let keep = mine.clone();
    std::thread::spawn(move || {
        if let Ok(rd) = std::fs::read_dir(&root) {
            for e in rd.flatten() {
                if e.path() != keep && e.path().is_dir() {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        }
    });
    mine
}

fn storage_dir_named(data: &Path, name: &str) -> PathBuf {
    let root = data.join(name);
    let mine = root.join(std::process::id().to_string());
    let keep = mine.clone();
    std::thread::spawn(move || {
        if let Ok(rd) = std::fs::read_dir(&root) {
            for e in rd.flatten() {
                if e.path() != keep && e.path().is_dir() {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        }
    });
    mine
}

fn arg_after(flag: &str) -> Option<(String, String)> {
    let v: Vec<String> = std::env::args().collect();
    let i = v.iter().position(|a| a == flag)?;
    Some((v.get(i + 1)?.clone(), v.get(i + 2)?.clone()))
}

fn quick_tool() -> Option<(String, String)> {
    // `--native` may come first: `--native --quick-tool <tool>` runs the egui popup.
    let mut it = std::env::args().skip(1).filter(|a| a != "--native" && a != "--webview");
    if it.next()?.as_str() != "--quick-tool" {
        return None;
    }
    let tool = it.next()?;
    if !matches!(tool.as_str(), "grammar" | "translation" | "ocr") {
        return None;
    }
    use std::io::Read;
    let mut text = String::new();
    std::io::stdin()
        .take(32 * 1024)
        .read_to_string(&mut text)
        .ok()?;
    Some((tool, text))
}

/// The egui dashboard is the default. The legacy WebView2 UI stays reachable for one release as a fallback:
/// `--webview`, `SIG4A_DASHBOARD=webview`, or the debug-only `--e2e` JS hook (its tests drive ui.html).
fn use_webview() -> bool {
    std::env::args().skip(1).any(|a| a == "--webview" || a == "--e2e")
        || std::env::var("SIG4A_DASHBOARD").is_ok_and(|v| v.eq_ignore_ascii_case("webview"))
}

fn main() {
    let Ok(paths) = cu_core::paths::Paths::from_env() else {
        std::process::exit(1);
    };
    // The egui shell owns its own winit event loop: never build a tao loop in the same process.
    if !use_webview() {
        match quick_tool() {
            Some((tool, text)) => native::run_quick(paths, tool, text),
            None => native::run(paths),
        }
        return;
    }
    let quick = quick_tool();
    let quick_mode = quick.is_some();
    let startup_live = !quick_mode && std::env::args().skip(1).find(|a| a != "--webview").as_deref() == Some("--live-translate");
    let startup_ocr = quick.as_ref().is_some_and(|(tool, _)| tool == "ocr");
    let instance_class = if quick_mode { win::QUICK_CLASS } else { win::CLASS };
    if let Some(existing) = win::find_existing(instance_class) {
        // A running native (egui) dashboard answers this probe itself; `focus` below would show its hidden stub.
        if !quick_mode && native::activate_existing(existing, startup_live) { return; }
        if let Some((tool, text)) = quick.clone() {
            if let Ok(payload) = serde_json::to_vec(&[tool, text]) {
                if win::send_quick(existing, &payload) { return; }
            }
        }
        // A quick process owns its visibility. In particular a timeout sending
        // WM_COPYDATA while the first picker is active must not unhide that HWND.
        if !quick_mode {
            if startup_live {
                win::request_live_page(existing);
            }
            win::focus(existing);
        }
        return;
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let core = Core::new(
        paths,
        cu_core::paths::home_dir(),
        exe.with_file_name("claude-usage.exe"),
        !cfg!(debug_assertions) && std::env::var_os("CU_NO_AUTOSTART").is_none(),
    );
    #[cfg(any(debug_assertions, feature = "e2e"))]
    let e2e = arg_after("--e2e");
    #[cfg(not(any(debug_assertions, feature = "e2e")))]
    let e2e: Option<(String, String)> = {
        let _ = arg_after;
        None
    };

    let n_profiles = core
        .cfg()
        .get("profiles")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let scale = win::system_scale();
    let width = if quick_mode { 420 } else { geom::initial_width(n_profiles, f64::from(win::screen().0) / scale) };

    let event_loop = EventLoopBuilder::<Ev>::with_user_event().build();
    let proxy: EventLoopProxy<Ev> = event_loop.create_proxy();
    let mut window_builder = WindowBuilder::new()
        .with_title("Kane's Tool Box")
        .with_decorations(false)
        .with_undecorated_shadow(false)
        .with_visible(false)
        .with_inner_size(LogicalSize::new(f64::from(width), if quick_mode { 315.0 } else { 640.0 }))
        .with_min_inner_size(PhysicalSize::new(if quick_mode { 1 } else { MIN_W as u32 }, if quick_mode { 1 } else { MIN_H as u32 }))
        .with_window_classname(instance_class);
    if quick_mode { window_builder = window_builder.with_skip_taskbar(true); }
    let window = match window_builder.build(&event_loop)
    {
        Ok(w) => w,
        Err(e) => fail(&core, &format!("window: {e}")),
    };
    let quick_proxy = Box::into_raw(Box::new(proxy.clone())) as usize;
    if !win::install_quick_subclass(window.hwnd() as isize, Some(quick_subclass), quick_proxy) {
        unsafe {
            drop(Box::from_raw(quick_proxy as *mut EventLoopProxy<Ev>));
        }
    }

    if quick_mode {
        let wa = win::work_area(window.hwnd() as isize);
        let w = (420.0 * scale) as i32;
        let h = (315.0 * scale) as i32;
        win::place(window.hwnd() as isize, [wa[0] + (wa[2] - w).max(0) / 2, wa[1] + (wa[3] - h).max(0) / 3, w, h]);
    }
    // Cold Ctrl+Alt+O presents the picker immediately, before any WebView2 setup.
    // The picker already has its own Win32 thread/message loop; wait for its result
    // directly instead of posting a Tao event that could be pumped during WebView
    // construction. A first Escape never constructs WebView or leaves a hidden app.
    let initial_capture = if startup_ocr {
        match region::capture() {
            Ok(None) => win::terminate(),
            Ok(Some(capture)) => {
                anchor_capture(window.hwnd() as isize, capture.bounds);
                Some(Ok(capture.image))
            }
            Err(error) => Some(Err(error)),
        }
    } else {
        None
    };
    let mut ctx = WebContext::new(Some(if quick_mode { storage_dir_named(&core.paths.data, "webview-quick") } else { storage_dir(&core.paths.data) }));
    let handler_proxy = proxy.clone();
    let nav_proxy = proxy.clone();
    let qc_gate = quick_check::Gate::default();
    let qc_ipc_gate = qc_gate.clone();
    let qc_nav_gate = qc_gate.clone();
    let mode_script = format!("window.__SIG4A_RUST_LIVE__=true;window.__QUICK_MODE__={};window.__E2E_MODE__={};", if quick_mode { "true" } else { "false" }, if e2e.is_some() { "true" } else { "false" });
    let page = core.page(UI_HTML, quick_mode).into_bytes();
    let built = WebViewBuilder::new_with_web_context(&mut ctx)
        .with_https_scheme(true)
        .with_custom_protocol(DASHBOARD_SCHEME.into(), move |_, request| {
            // Windows Wry reverts the URL to the custom scheme in this callback.
            let allowed = request.method() == http::Method::GET &&
                matches!(request.uri().to_string().as_str(), DASHBOARD_BUNDLE_URL | QUICK_CHECK_BUNDLE_URL);
            let mut response = http::Response::builder()
                .header("Cache-Control", "no-store")
                .header("X-Content-Type-Options", "nosniff");
            if allowed {
                response = response
                    .header("Content-Type", "text/html; charset=utf-8")
                    .header("Content-Security-Policy", "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'; frame-src 'none'");
                response.body(std::borrow::Cow::Owned(page.clone())).unwrap()
            } else {
                response.status(404).body(std::borrow::Cow::<'static, [u8]>::Borrowed(&[])).unwrap()
            }
        })
        .with_url(DASHBOARD_BUNDLE_URL)
        .with_initialization_script(SHIM)
        .with_initialization_script(&mode_script)
        .with_background_color((10, 10, 10, 255))
        .with_incognito(true)
        .with_navigation_handler(move |uri| {
            // Allow only the fixed bundled Windows URL. A navigation request
            // may differ from a committed document origin (e.g. NavigateToString).
            let replaces_document = bundled_document(&uri);
            // Covers same-URL reload synchronously even when Source does not change.
            qc_nav_gate.invalidate();
            let _ = nav_proxy.send_event(Ev::LiveNavigation { replaces_document });
            replaces_document
        })
        .with_ipc_handler(move |req| {
            // The script bridge is globally injected by Wry; validate the actual WebView2 source.
            let source = req.uri().to_string();
            if !bundled_document(&source) { return; }
            let body = req.body();
            if body.starts_with(quick_check::PREFIX) {
                if let Some(call) = quick_check::parse(body) {
                    let _ = handler_proxy.send_event(Ev::QcCall(call, qc_ipc_gate.epoch(), source == QUICK_CHECK_DOCUMENT_URL));
                }
                return;
            }
            if let Ok(v) = serde_json::from_str::<Value>(body) {
                let m = v["m"].as_str().unwrap_or("");
                // The generic bridge cannot invoke the structured Quick Check methods.
                if m.starts_with("qc_") { return; }
                let id = v["id"].as_u64().unwrap_or(0);
                if m == "diagnostics_export_preview" {
                    let _ = handler_proxy.send_event(Ev::DiagnosticsPreview {
                        id, valid_args: diagnostics_export::has_exact_empty_args(&v),
                    });
                    return;
                }
                let m = m.to_string();
                let a = v["a"].as_array().cloned().unwrap_or_default();
                let _ = handler_proxy.send_event(Ev::Call(id, m, a));
            }
        })
        .build(&window);
    let webview = match built {
        Ok(w) => w,
        Err(e) => fail(
            &core,
            &format!("WebView2 không khởi động được: {e}\nCài Microsoft Edge WebView2 Runtime rồi mở lại."),
        ),
    };

    let qc_source_gate = qc_gate.clone();
    let mut qc_source_event = 0;
    // Wry's navigation handler does not cover same-document history transitions.
    // Track actual CoreWebView2 Source changes too; no string provided by the renderer
    // can mint a native scope for another committed URL.
    let qc_route_supported = unsafe {
        webview.webview().add_SourceChanged(
            &webview2_com::SourceChangedEventHandler::create(Box::new(move |_, _| {
                qc_source_gate.invalidate();
                Ok(())
            })),
            &mut qc_source_event,
        ).is_ok()
    };

    let mut app = App {
        hwnd: window.hwnd() as isize,
        core,
        quick_mode,
        anchored: startup_ocr,
        geo: Geo {
            user_sized: false,
            maximized: false,
            normal: None,
            persist_at: None,
        },
        ready: false,
        live: live::Live::default(),
        model_setup: model_setup::ModelSetup::default(),
        qc: quick_check::View::default(),
        live_page: None,
        live_heartbeat: None,
        live_pending: startup_live,
        quick_pending: quick.filter(|(tool, _)| tool != "ocr"),
        #[cfg(any(debug_assertions, feature = "e2e"))]
        e2e_out: e2e.as_ref().map(|(_, o)| o.clone()),
    };
    if !quick_mode { app.restore_saved(); }
    let started = Instant::now();
    let mut shown = false;
    let mut e2e_started = false;
    #[cfg(debug_assertions)]
    let mut qc_scripted_fixture = false;
    // "shown" means a panel has previously been presented; it stays true
    // while a new native picker temporarily hides that panel.
    let mut hidden_for_picker = startup_ocr;
    let mut want_reveal = false;
    let mut present = QuickPresentation::default();
    let mut hotkey_result = initial_capture;
    if hotkey_result.is_some() {
        present.await_render(started);
    }

    event_loop.run(move |event, _, flow| {
        app.check_live_lease(Instant::now());
        if !win::visible_live_window(app.hwnd) { app.qc.invalidate(); }
        match event {
            Event::UserEvent(Ev::QcCall(call, epoch, quick_source)) => {
                use quick_check::Action;
                let committed = qc_route_supported && quick_source && epoch == qc_gate.epoch() &&
                    webview.url().is_ok_and(|uri| uri == QUICK_CHECK_DOCUMENT_URL);
                let scoped = || app.qc.matches(epoch, &call.document, call.scope.as_deref());
                let reply = match call.action {
                    _ if app.quick_mode || !committed || !win::visible_live_window(app.hwnd) => json!({"code":"view_lost"}),
                    Action::Enter => match app.qc.enter(epoch, call.document.clone()) {
                        Some(scope) => json!({"code":"ready","scope":scope}),
                        None => json!({"code":"view_lost"}),
                    },
                    Action::Exit => {
                        if scoped() { app.qc.invalidate(); }
                        Value::Null
                    }
                    Action::Work(_) if !scoped() => json!({"code":"view_lost"}),
                    Action::Work(_) if setup::status()["active"].as_bool() == Some(true) => json!({"code":"busy"}),
                    Action::Work(_) if AI_BUSY.swap(true, Ordering::AcqRel) => json!({"code":"busy"}),
                    Action::Work(operation) => {
                        let active = app.qc.admit(call.id, &qc_gate, epoch);
                        let path = app.core.paths.config.clone();
                        let sender = proxy.clone();
                        #[cfg(debug_assertions)]
                        let scripted_fixture = qc_scripted_fixture;
                        let reply_on_failure = qc_reply(&call, epoch, json!({"code":"internal"}));
                        let launched = std::thread::Builder::new().name("sig4a-quick-check".into()).spawn(move || {
                            let slot = QuickCheckAiSlot;
                            #[cfg(debug_assertions)]
                            let result = if scripted_fixture {
                                quick_check::scripted_fixture(operation, &active)
                            } else { quick_check::execute(operation, &path, &active) };
                            #[cfg(not(debug_assertions))]
                            let result = quick_check::execute(operation, &path, &active);
                            drop(slot);
                            let _ = sender.send_event(Ev::QcDone(call, epoch, result));
                        });
                        if launched.is_err() {
                            app.qc.cancel_work();
                            AI_BUSY.store(false, Ordering::Release);
                            let _ = webview.evaluate_script(&reply_on_failure);
                        }
                        return;
                    }
                };
                let _ = webview.evaluate_script(&qc_reply(&call, epoch, reply));
            }
            Event::UserEvent(Ev::QcDone(call, epoch, result)) => {
                if epoch == qc_gate.epoch() && win::visible_live_window(app.hwnd) &&
                    webview.url().is_ok_and(|uri| uri == QUICK_CHECK_DOCUMENT_URL) &&
                    app.qc.finish(call.id, epoch, &call.document, call.scope.as_deref())
                {
                    let _ = webview.evaluate_script(&qc_reply(&call, epoch, result));
                }
            }
            Event::UserEvent(Ev::LiveNavigation { replaces_document }) => {
                app.qc.invalidate();
                app.live.view_lost();
                app.model_setup.view_lost();
                // An accepted replacement forgets the old renderer nonce, even for
                // a same-URI reload. A blocked attempt leaves the current document
                // in place; it can acquire a fresh lease but never restart on its own.
                revoke_page_for_navigation(&mut app.live_page, &mut app.live_heartbeat, replaces_document);
                if replaces_document && !app.quick_mode { win::set_topmost(app.hwnd, false); }
            }
            Event::UserEvent(Ev::OpenLive) => {
                if !app.quick_mode { app.live_pending = true; }
            }
            Event::UserEvent(Ev::QuickTool(tool, text)) => {
                if tool == "ocr" {
                    if !present.awaiting_render() && start_capture(None, &window, &proxy) {
                        hidden_for_picker = true;
                        want_reveal = false;
                        present.invalidate();
                        app.quick_pending = None;
                        hotkey_result = None;
                    }
                } else {
                    app.quick_pending = Some((tool, text));
                }
            }
            Event::UserEvent(Ev::OcrDone(id, result)) => {
                OCR_BUSY.store(false, Ordering::Release);
                if !app.quick_mode {
                    // The regular dashboard still receives exactly the original bridge result.
                    if let Some(id) = id {
                        let reply = result.map(|v| json!(v.map(|capture| capture.image)));
                        let _ = webview.evaluate_script(&bridge_result(id, reply));
                    }
                    want_reveal = shown;
                } else {
                    match result {
                        Ok(Some(capture)) => {
                            present.await_render(Instant::now());
                            app.anchored = true;
                            anchor_capture(app.hwnd, capture.bounds);
                            hotkey_result = Some(Ok(capture.image));
                            if let Some(id) = id {
                                // Button and hotkey use the same guarded presentation path.
                                let _ = webview.evaluate_script(&bridge_result(id, Ok(json!({"presenting":true}))));
                            }
                        }
                        Ok(None) => {
                            if let Some(id) = id {
                                let _ = webview.evaluate_script(&bridge_result(id, Ok(Value::Null)));
                            }
                            if app.quick_pending.is_none() {
                                if !shown { app.close(); }
                                hidden_for_picker = false;
                                want_reveal = true;
                            } else {
                                // A queued regular shortcut may still be waiting for WebView startup.
                                present.await_render(Instant::now());
                            }
                        }
                        Err(error) => {
                            if let Some(id) = id {
                                let _ = webview.evaluate_script(&bridge_result(id, Err(error)));
                                if app.quick_pending.is_none() {
                                    hidden_for_picker = false;
                                    want_reveal = shown;
                                } else {
                                    present.await_render(Instant::now());
                                }
                            } else {
                                present.await_render(Instant::now());
                                hotkey_result = Some(Err(error));
                            }
                        }
                    }
                }
            }
            Event::UserEvent(Ev::DiagnosticsPreview { id, valid_args }) => {
                if id != 0 {
                    let reply = if !valid_args || app.quick_mode {
                        Err("diagnostics_unavailable".into())
                    } else {
                        diagnostics_export::preview()
                    };
                    let _ = webview.evaluate_script(&bridge_result(id, reply));
                }
            }
            Event::UserEvent(Ev::Done(id, r)) => {
                AI_BUSY.store(false, Ordering::Release);
                if id != 0 {
                    let js = bridge_result(id, r);
                    let _ = webview.evaluate_script(&js);
                }
            }
            Event::UserEvent(Ev::Call(id, m, a)) => {
                if m == "save" {
                    app.qc.cancel_work();
                    let _ = webview.evaluate_script("window.__cu_qc_forget?.()");
                }
                #[cfg(debug_assertions)]
                if m == "__e2e_quick_check_fixture" && e2e.is_some() && a.is_empty() {
                    qc_scripted_fixture = true;
                    let _ = webview.evaluate_script(&bridge_result(id, Ok(Value::Bool(true))));
                    return;
                }
                #[cfg(any(debug_assertions, feature = "e2e"))]
                if m == "__e2e_suspend_tao" && e2e.is_some() {
                    // Prove the watchdog can kill the helper with neither renderer beats
                    // nor dashboard event-loop progress. Never present in ordinary release.
                    std::thread::sleep(Duration::from_millis(4800));
                    return;
                }
                // Native UI tests provide controlled JS bridge data. Never install a
                // package or pull weights from a scripted E2E dashboard process.
                if e2e.is_some() && matches!(m.as_str(), "local_ai_setup_start" | "local_ai_setup_wake" | "local_ai_setup_cancel") {
                    let _ = webview.evaluate_script(&bridge_result(id, Ok(json!({"accepted":false,"code":"test_disabled"}))));
                    return;
                }
                if m == "__quick_presented" {
                    if app.quick_mode
                        && !OCR_BUSY.load(Ordering::Acquire)
                        && app.quick_pending.is_none()
                        && present.acknowledge(a.first().and_then(Value::as_u64))
                    {
                        hidden_for_picker = false;
                        want_reveal = true;
                    }
                } else if m == "__drag" {
                    if !app.geo.maximized {
                        let _ = window.drag_window();
                    }
                } else if m == "__log" {
                    let msg = a.first().and_then(Value::as_str).unwrap_or("");
                    cu_core::log::log(&app.core.paths, &format!("dashboard js error: {}", msg.chars().take(300).collect::<String>()));
                } else if m == "__e2e" {
                    if let Some((_, out)) = &e2e {
                        let _ = std::fs::write(out, a.first().map_or("null".into(), Value::to_string));
                    }
                } else {
                    if m == "ocr_capture" {
                        if !present.awaiting_render() && start_capture(Some(id), &window, &proxy) {
                            if app.quick_mode {
                                hidden_for_picker = true;
                                want_reveal = false;
                                present.invalidate();
                                hotkey_result = None;
                            }
                        } else if id != 0 {
                            let _ = webview.evaluate_script(&bridge_result(id, Err("OCR đang chạy".into())));
                        }
                        return;
                    }
                    if m == "local_grammar" {
                        let text = a.first().and_then(Value::as_str).unwrap_or("");
                        if id != 0 { let _ = webview.evaluate_script(&format!("__cu_resolve({id},true,{})", api::local_grammar(text))); }
                        return;
                    }
                    if matches!(m.as_str(), "local_models" | "local_chat" | "local_ai_diagnostics") {
                        if m == "local_chat" {
                            let o = a.first().and_then(Value::as_object);
                            let too_big = o.and_then(|x| x.get("text")).and_then(Value::as_str).is_some_and(|s| s.len() > 32 * 1024)
                                || o.and_then(|x| x.get("image")).and_then(Value::as_str).is_some_and(|s| s.len() > api::MAX_IMAGE_DATA_URL_BYTES);
                            if too_big { if id != 0 { let _ = webview.evaluate_script(&format!("__cu_resolve({id},true,{})", json!({"code":"request_too_large","error":"Yêu cầu quá lớn"}))); } return; }
                        }
                        if AI_BUSY.swap(true, Ordering::AcqRel) {
                            if id != 0 { let _ = webview.evaluate_script(&format!("__cu_resolve({id},true,{})", json!({"code":"busy","error":"Local AI đang xử lý yêu cầu khác"}))); }
                            return;
                        }
                        let p = proxy.clone();
                        std::thread::spawn(move || {
                            let r = match m.as_str() {
                                "local_ai_diagnostics" => Ok(api::local_ai_diagnostics(
                                    a.first().and_then(Value::as_str).unwrap_or(""),
                                    a.get(1).and_then(Value::as_str).unwrap_or(""),
                                    a.get(2).and_then(Value::as_str).unwrap_or(""),
                                )),
                                "local_models" => Ok(api::local_models(a.first().and_then(Value::as_str).unwrap_or("http://127.0.0.1:11434"), a.get(1).and_then(Value::as_str).unwrap_or("ollama"))),
                                _ => {
                                    let o = a.first().and_then(Value::as_object);
                                    Ok(api::local_chat(o.and_then(|x| x.get("endpoint")).and_then(Value::as_str).unwrap_or("http://127.0.0.1:11434"), o.and_then(|x| x.get("backend")).and_then(Value::as_str).unwrap_or("ollama"), o.and_then(|x| x.get("model")).and_then(Value::as_str).unwrap_or(""), o.and_then(|x| x.get("task")).and_then(Value::as_str).unwrap_or("grammar"), o.and_then(|x| x.get("text")).and_then(Value::as_str).unwrap_or(""), o.and_then(|x| x.get("target")).and_then(Value::as_str), o.and_then(|x| x.get("image")).and_then(Value::as_str), o.and_then(|x| x.get("prompt")).and_then(Value::as_str)))
                                }
                            };
                            let _ = p.send_event(Ev::Done(id, r));
                        });
                        return;
                    }
                    let r = app.call(&window, &m, &a);
                    if id != 0 {
                        let js = bridge_result(id, r);
                        let _ = webview.evaluate_script(&js);
                    }
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => app.close(), // Alt+F4 / taskbar "close": same fast path as the ✕ button
            _ => {}
        }
        // A quick OCR panel can only open after the picker has closed. Keep it
        // hidden during capture, even if WebView initialization exceeds the timeout.
        let capturing = OCR_BUSY.load(Ordering::Acquire);
        app.live.tick(Instant::now());
        app.model_setup.state();
        if app.ready && app.live_pending && !capturing {
            app.live_pending = false;
            let _ = webview.evaluate_script("toolTab('live')");
        }

        if app.ready && !capturing {
            if let Some((tool, text)) = app.quick_pending.take() {
                hotkey_result = None;
                app.anchored = false;
                // Text quick tools are also transient popups. Keep them in the
                // topmost band while the user moves back to the source window,
                // otherwise a normal external click immediately covers the
                // result and makes Grammar/Translate appear not to open.
                // OCR applies its explicit preference below when a capture is
                // actually revealed.
                win::set_topmost(app.hwnd, true);
                let mut js = format!("openQuickTool({},{});", json!(tool), json!(text));
                if hidden_for_picker {
                    let token = present.begin();
                    js.push_str(&format!("notifyQuickPresented({token});"));
                }
                let _ = webview.evaluate_script(&js);
                if shown && !hidden_for_picker { win::focus(app.hwnd); }
            } else if let Some(result) = hotkey_result.take() {
                let (image, error) = match result {
                    Ok(image) => (Some(image), None),
                    Err(error) => (None, Some(error)),
                };
                let token = present.begin();
                let js = format!("showQuickCapture({},{},{token});", json!(image), json!(error));
                let _ = webview.evaluate_script(&js);
            }
        }
        if !capturing && present.deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            // Fail closed if WebView never acknowledges. Never expose old or centered content.
            cu_core::log::log(&app.core.paths, "OCR popup render was not acknowledged");
            app.close();
        }
        if !capturing && !hidden_for_picker
            && (want_reveal || (!shown && (app.ready || started.elapsed() >= READY_TIMEOUT)))
        {
            shown = true;
            want_reveal = false;
            if e2e.is_none() || e2e_visible() {
                if app.quick_mode && app.anchored {
                    let topmost = cu_core::config::ocr_popup_always_on_top(&app.core.cfg());
                    win::set_topmost(app.hwnd, topmost);
                }
                window.set_visible(true);
                window.set_focus();
            }
        }
        if let Some((script, _)) = &e2e {
            if shown && !e2e_started {
                e2e_started = true;
                let body = std::fs::read_to_string(script).unwrap_or_default();
                let _ = webview.evaluate_script(&format!(
                    "(async()=>{{try{{const r=await (async()=>{{{body}\n}})();__cu_send('__e2e',[r])}}catch(e){{__cu_send('__e2e',[{{error:String(e)}}])}}}})()"
                ));
            }
        }
        if !app.quick_mode && app.geo.persist_at.is_some_and(|t| Instant::now() >= t) {
            app.persist_now();
        }
        let mut next: Option<Instant> = app.geo.persist_at;
        if app.live.active_worker() {
            let t = Instant::now() + Duration::from_millis(25);
            next = Some(next.map_or(t, |n| n.min(t)));
        }
        if let Some(t) = present.deadline {
            next = Some(next.map_or(t, |n| n.min(t)));
        }
        if !shown && !capturing && !hidden_for_picker {
            let t = started + READY_TIMEOUT;
            next = Some(next.map_or(t, |n| n.min(t)));
        }
        *flow = next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil);
    });
}

/// Test-only (debug builds / `--features e2e`): `CU_E2E_VISIBLE=1` shows the window even under `--e2e`, so a test
/// can drive it with the real mouse. Not compiled into the shipped release.
#[cfg(any(debug_assertions, feature = "e2e"))]
fn e2e_visible() -> bool {
    std::env::var_os("CU_E2E_VISIBLE").is_some()
}
#[cfg(not(any(debug_assertions, feature = "e2e")))]
fn e2e_visible() -> bool {
    false
}

/// Startup failure: say so (events.log + a message box), never crash silently.
fn fail(core: &Core, msg: &str) -> ! {
    cu_core::log::log(&core.paths, &format!("dashboard: {msg}"));
    win::message_box(msg);
    std::process::exit(1)
}

#[cfg(test)]
mod quick_presentation_tests {
    use super::{Instant, QuickPresentation, QUICK_PRESENT_TIMEOUT};

    #[test]
    fn only_the_latest_ready_token_can_reveal_the_popup_once() {
        let mut present = QuickPresentation::default();
        assert!(!present.acknowledge(None));
        let first = present.begin();
        present.invalidate(); // presentation was abandoned
        assert!(!present.acknowledge(Some(first)));
        let second = present.begin();
        assert_ne!(first, second);
        assert!(!present.acknowledge(Some(first)));
        assert!(present.acknowledge(Some(second)));
        assert!(!present.acknowledge(Some(second)));
    }

    #[test]
    fn another_picker_is_blocked_between_acceptance_and_render_ack() {
        let mut present = QuickPresentation::default();
        let accepted_at = Instant::now();
        assert!(!present.awaiting_render());
        present.await_render(accepted_at);
        // A repeat before WebView is ready cannot start a picker that may cancel.
        assert!(present.awaiting_render());
        assert!(!present.acknowledge(None));
        let token = present.begin();
        assert!(present.awaiting_render());
        assert_eq!(present.deadline, Some(accepted_at + QUICK_PRESENT_TIMEOUT));
        assert!(!present.acknowledge(Some(token + 1)));
        assert!(present.awaiting_render());
        assert!(present.acknowledge(Some(token)));
        assert!(!present.awaiting_render()); // OCR model inference need not have finished
        assert_eq!(present.deadline, None);
    }
}

#[cfg(test)]
mod live_navigation_tests {
    use super::*;

    #[test]
    fn replacement_revokes_old_nonce_and_denied_navigation_only_revokes_lease() {
        let mut page = None;
        let mut lease = None;
        revoke_page_for_navigation(&mut page, &mut lease, bundled_document(DASHBOARD_DOCUMENT_URL));
        assert!(page.is_none() && lease.is_none(), "initial bundled navigation starts without a nonce");

        let old = "8e4de8659de000dadb17df7800a17dae";
        page = Some(old.to_owned());
        lease = Some(Instant::now());
        revoke_page_for_navigation(&mut page, &mut lease, bundled_document("https://sig4a.invalid/"));
        assert_eq!(page.as_deref(), Some(old), "blocked navigation leaves the same document");
        assert!(lease.is_none());

        lease = Some(Instant::now());
        revoke_page_for_navigation(&mut page, &mut lease, bundled_document(DASHBOARD_DOCUMENT_URL));
        assert_ne!(page.as_deref(), Some(old), "old-document heartbeats cannot match after reload");
        assert!(page.is_none() && lease.is_none());
        assert!(!bundled_document("about:blank"));
        assert!(!bundled_document("data:text/html,foreign"));
        assert!(!bundled_document("https://sig4a-bundled.localhost/other"));
        assert!(!bundled_document("https://sig4a-bundled.localhost/dashboard.html?foreign"));
    }
}
