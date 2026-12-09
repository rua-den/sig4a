//! Live Translate (native port of the ui.html `#tool-live` page).
//!
//! Backend: the same `live_*` dispatcher the WebView bridge uses, through [`LiveApi`]. The JS page lease
//! (random token + 600 ms heartbeat + `live_view(false)` on leave) becomes a native lease: the page holds a
//! token while it is the selected page, heartbeats only while the window is visible and not minimized, and the
//! shell calls [`Page::on_leave`] / [`Page::on_visibility`] when the page is deselected, the window is hidden,
//! minimized or closing. Opening the page only calls `live_view(true)`, `live_state` and `live_model_state`
//! (read-only); devices are listed, helpers started and models installed only after an explicit click.

use super::{Page, PageCx};
use crate::native::controller::Controller;
use crate::native::theme::{self, Theme};
use egui::{Color32, RichText};
use egui_phosphor::regular as ph;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

#[path = "live_copy.rs"]
mod copy;

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;

const POLL: Duration = Duration::from_millis(160);
const HEARTBEAT: Duration = Duration::from_millis(600);
const MODEL_POLL: Duration = Duration::from_millis(700);
const GAINS: [u64; 5] = [0, 6, 12, 18, 24];
const MODEL_TOTAL: u64 = 310_414_022;
const GAIN_KEYS: [&str; 2] = ["live_gain_playback", "live_gain_mic"];

/// What the page needs from the backend (implemented by [`Controller`]; faked in tests).
pub trait LiveApi {
    fn call(&mut self, method: &str, args: &[Value]) -> Result<Value, String>;
    /// The dashboard window is shown and not minimized.
    fn window_visible(&self) -> bool;
}

impl LiveApi for Controller {
    fn call(&mut self, method: &str, args: &[Value]) -> Result<Value, String> {
        Controller::call(self, method, args)
    }

    fn window_visible(&self) -> bool {
        Controller::window_visible(self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Playback,
    Mic,
}

impl Source {
    fn key(self) -> &'static str {
        match self {
            Source::Playback => "playback",
            Source::Mic => "mic",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Source::Playback => copy::SRC_PLAYBACK,
            Source::Mic => copy::SRC_MIC,
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Device {
    id: String,
    name: String,
    source: String,
    is_default: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Snapshot {
    phase: String,
    listing: bool,
    checking: bool,
    code: Option<String>,
    devices: Vec<Device>,
    check: Option<Value>,
    en: String,
    vi_seq: u64,
}

impl Snapshot {
    /// `renderLive` accepts only a well-formed state.
    fn parse(v: &Value) -> Option<Snapshot> {
        let devices = v["devices"].as_array()?;
        let phase = v["phase"].as_str().filter(|p| copy::lamp(p).is_some())?;
        Some(Snapshot {
            phase: phase.to_owned(),
            listing: v["listing"].as_bool() == Some(true),
            checking: v["checking"].as_bool() == Some(true),
            code: v["code"].as_str().map(str::to_owned),
            devices: devices
                .iter()
                .filter_map(|d| {
                    Some(Device {
                        id: d["id"].as_str()?.to_owned(),
                        name: d["name"].as_str()?.to_owned(),
                        source: d["source"].as_str()?.to_owned(),
                        is_default: d["is_default"].as_bool() == Some(true),
                    })
                })
                .collect(),
            check: v["check"].is_object().then(|| v["check"].clone()),
            en: v["en"].as_str().unwrap_or("").to_owned(),
            vi_seq: v["vi_seq"].as_u64().unwrap_or(0),
        })
    }

    fn idle() -> Snapshot {
        Snapshot { phase: "idle".into(), ..Snapshot::default() }
    }

    fn active(&self) -> bool {
        matches!(self.phase.as_str(), "starting" | "listening" | "stopping")
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Row {
    seq: Option<u64>,
    en: String,
    vi: String,
    skipped: bool,
    skip_reason: String,
}

#[derive(Clone, Debug, PartialEq)]
struct ModelState {
    active: bool,
    state: String,
    session: Option<u64>,
    code: Option<String>,
    received: Option<u64>,
}

impl ModelState {
    fn unchecked() -> ModelState {
        ModelState { active: false, state: "unchecked".into(), session: None, code: None, received: None }
    }

    fn parse(v: &Value) -> Option<ModelState> {
        let state = v["state"].as_str()?;
        const BUSY: [&str; 8] = ["awaiting_heartbeat", "starting", "downloading", "checking_archive", "extracting", "checking_files", "committing", "cancelling"];
        Some(ModelState {
            active: v["active"].as_bool() == Some(true) || BUSY.contains(&state),
            state: state.to_owned(),
            session: v["session"].as_u64(),
            code: v["code"].as_str().map(str::to_owned),
            received: v["received"].as_u64(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ModelAction {
    Install,
    Verify,
}

/// Which controls are enabled (`syncLiveControls`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Controls {
    pub start: bool,
    pub pause: bool,
    pub stop: bool,
    pub source: bool,
    pub gain: bool,
    pub translate: bool,
    pub english_only: bool,
    pub refresh: bool,
    pub check_start: bool,
    pub check_stop: bool,
    pub model_verify: bool,
    pub model_install: bool,
    pub model_cancel: bool,
    pub resume: bool,
}

/// Button the user pressed (applied after the frame is drawn).
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Start,
    Pause,
    Stop,
    Refresh,
    CheckStart,
    CheckStop,
    ModelVerify,
    ModelInstall,
    ModelCancel,
    Source(Source),
    Device(Option<String>),
    Gain(u64),
    Translate(bool),
    EnglishOnly,
    Pin(bool),
}

fn new_token() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let mut a = RandomState::new().build_hasher();
    a.write_u8(1);
    let mut b = RandomState::new().build_hasher();
    b.write_u8(2);
    format!("{:016x}{:016x}", a.finish(), b.finish())
}

/// All state and behaviour of the page except drawing.
pub struct LiveView {
    token: Option<String>,
    state: Option<Snapshot>,
    model: ModelState,
    model_pending: Option<ModelAction>,
    model_status_override: Option<String>,
    source: Source,
    device: [Option<String>; 2],
    gain: [u64; 2],
    translate: bool,
    pin: bool,
    status_override: Option<String>,
    rows: Vec<Row>,
    transcript_version: u64,
    hidden: bool,
    last_poll: Option<Instant>,
    last_beat: Option<Instant>,
    last_model_poll: Option<Instant>,
    settings_open: bool,
}

impl LiveView {
    pub fn new() -> LiveView {
        LiveView {
            token: None,
            state: None,
            model: ModelState::unchecked(),
            model_pending: None,
            model_status_override: None,
            source: Source::Playback,
            device: [None, None],
            gain: [0, 0],
            translate: true,
            pin: false,
            status_override: None,
            rows: Vec::new(),
            transcript_version: 0,
            hidden: false,
            last_poll: None,
            last_beat: None,
            last_model_poll: None,
            settings_open: false,
        }
    }

    pub fn is_open(&self) -> bool {
        self.token.is_some()
    }

    fn snap(&self) -> Snapshot {
        self.state.clone().unwrap_or_else(Snapshot::idle)
    }

    /// Acquire the page lease: `openLiveView`. Read-only on the backend (no device listing, no helper, no download).
    pub fn open(&mut self, api: &mut dyn LiveApi, cfg: &serde_json::Map<String, Value>) {
        for (i, key) in GAIN_KEYS.iter().enumerate() {
            self.gain[i] = cfg.get(*key).and_then(Value::as_u64).filter(|g| GAINS.contains(g)).unwrap_or(0);
        }
        *self = LiveView { gain: self.gain, ..LiveView::new() };
        let token = new_token();
        self.token = Some(token.clone());
        match api.call("live_view", &[json!(true), json!(token)]) {
            Ok(state) => self.render(&state),
            Err(_) => self.status_override = Some(copy::STATUS_OFFLINE.into()),
        }
        let now = Instant::now();
        self.heartbeat(api, now);
        self.poll_model(api, now);
    }

    /// `leaveLiveView`: release the lease. The backend stops capture (`live_view(false)` = `live.stop(false)`).
    pub fn leave(&mut self, api: &mut dyn LiveApi) {
        if let Some(token) = self.token.take() {
            let _ = api.call("live_view", &[json!(false), json!(token)]);
        }
        let gain = self.gain;
        *self = LiveView { gain, ..LiveView::new() };
    }

    /// Window shown/hidden or minimized. Hidden: heartbeats stop and the backend's own lease check ends the session
    /// (`view_lost`); nothing is restarted when the window comes back.
    pub fn visibility(&mut self, api: &mut dyn LiveApi, visible: bool) {
        if self.token.is_none() {
            return;
        }
        if !visible && !self.hidden {
            self.hidden = true;
            self.poll(api, Instant::now());
        } else if visible && self.hidden {
            self.hidden = false;
            self.last_beat = None;
        }
    }

    fn page_args(&self, payload: Value) -> Option<[Value; 2]> {
        Some([payload, json!(self.token.as_deref()?)])
    }

    fn command(&mut self, api: &mut dyn LiveApi, method: &str, payload: Value) {
        let Some(args) = self.page_args(payload) else { return };
        if method.starts_with("live_check_") {
            self.clear_check();
        }
        if matches!(method, "live_stop" | "live_pause") || (matches!(method, "live_check_stop" | "live_check_clear") && self.snap().checking) {
            self.clear_captions();
        }
        match api.call(method, &args) {
            Ok(state) => {
                self.status_override = None;
                self.render(&state);
            }
            Err(_) => self.status_override = Some(copy::STATUS_OFFLINE.into()),
        }
    }

    fn clear_check(&mut self) {
        if let Some(s) = &mut self.state {
            s.check = None;
        }
    }

    fn clear_captions(&mut self) {
        self.rows.clear();
        self.transcript_version = 0;
    }

    /// `renderLive` + `renderLiveTranscript`.
    fn render(&mut self, v: &Value) {
        let Some(snapshot) = Snapshot::parse(v) else { return };
        let showing = snapshot.phase == "listening" && !snapshot.checking;
        if showing {
            if let Some(rows) = v["transcript"].as_array() {
                self.transcript_version = v["transcript_version"].as_u64().unwrap_or(0);
                self.rows = rows
                    .iter()
                    .map(|r| Row {
                        seq: r["seq"].as_u64(),
                        en: r["en"].as_str().unwrap_or("").to_owned(),
                        vi: r["vi"].as_str().unwrap_or("").to_owned(),
                        skipped: r["vi_skipped"].as_bool() == Some(true),
                        skip_reason: r["vi_skip_reason"].as_str().unwrap_or("length").to_owned(),
                    })
                    .collect();
            }
        } else {
            self.clear_captions();
        }
        // Old helpers can still give one unsequenced English cue, never a guessed pairing.
        if showing && self.rows.is_empty() && !snapshot.en.is_empty() {
            self.rows.push(Row { seq: None, en: snapshot.en.clone(), vi: String::new(), skipped: false, skip_reason: String::new() });
        }
        // Selecting a different source/device is not a restart: unknown devices drop their selection.
        for src in [Source::Playback, Source::Mic] {
            if let Some(id) = &self.device[src.index()] {
                let known = snapshot.devices.iter().any(|d| d.source == src.key() && &d.id == id);
                if !known && !snapshot.devices.is_empty() {
                    self.device[src.index()] = None;
                }
            }
        }
        self.state = Some(snapshot);
    }

    fn heartbeat(&mut self, api: &mut dyn LiveApi, now: Instant) {
        if self.hidden || !api.window_visible() {
            return;
        }
        if self.last_beat.is_none_or(|t| now.duration_since(t) >= HEARTBEAT) {
            if let Some(token) = &self.token {
                let _ = api.call("live_heartbeat", &[json!(token)]);
            }
            self.last_beat = Some(now);
        }
    }

    fn poll(&mut self, api: &mut dyn LiveApi, now: Instant) {
        self.last_poll = Some(now);
        let Some(args) = self.page_args(json!({"transcript_since": self.transcript_version})) else { return };
        if let Ok(state) = api.call("live_state", &args) {
            self.render(&state);
        }
    }

    fn poll_model(&mut self, api: &mut dyn LiveApi, now: Instant) {
        self.last_model_poll = Some(now);
        let Some(token) = self.token.clone() else { return };
        if let Ok(state) = api.call("live_model_state", &[json!(token)]) {
            self.render_model(&state);
        }
    }

    fn render_model(&mut self, v: &Value) {
        let Some(next) = ModelState::parse(v) else { return };
        if let (Some(new), Some(old)) = (next.session, self.model.session) {
            if new != old && self.model.active {
                return;
            }
        }
        self.model_status_override = None;
        self.model = next;
    }

    /// Frame-driven timers: heartbeat 600 ms, state 160 ms, model 700 ms, plus a model action queued by a click.
    pub fn tick(&mut self, api: &mut dyn LiveApi, now: Instant) {
        if self.token.is_none() {
            return;
        }
        if let Some(action) = self.model_pending.take() {
            self.run_model(api, action);
        }
        self.heartbeat(api, now);
        if self.last_poll.is_none_or(|t| now.duration_since(t) >= POLL) {
            self.poll(api, now);
        }
        if self.model_pending.is_none() && self.last_model_poll.is_none_or(|t| now.duration_since(t) >= MODEL_POLL) {
            self.poll_model(api, now);
        }
    }

    fn run_model(&mut self, api: &mut dyn LiveApi, action: ModelAction) {
        let Some(token) = self.token.clone() else { return };
        let method = if action == ModelAction::Install { "live_model_install" } else { "live_model_verify" };
        match api.call(method, &[json!(token)]) {
            Ok(response) => {
                let challenge = response["challenge"].as_str().filter(|c| c.len() == 32 && c.bytes().all(|b| b.is_ascii_hexdigit()));
                if response["state"].as_str() == Some("awaiting_heartbeat") && response["session"].as_u64().is_some() && challenge.is_some() {
                    let mut pending = response.clone();
                    pending["active"] = json!(true);
                    self.render_model(&pending);
                    // The grant nonce did not exist before the Windows dialog returned. Only this fresh scoped
                    // message can start the installer; ordinary heartbeats never carry a grant.
                    match api.call("live_model_heartbeat", &[json!(token), json!(challenge)]) {
                        Ok(granted) => self.render_model(&granted),
                        Err(_) => self.model_status_override = Some(copy::STATUS_OFFLINE.into()),
                    }
                } else {
                    self.render_model(&response);
                }
            }
            Err(_) => self.model_status_override = Some(copy::STATUS_OFFLINE.into()),
        }
        self.model_status_override.get_or_insert_with(String::new).clear();
        if self.model_status_override.as_deref() == Some("") {
            self.model_status_override = None;
        }
    }

    fn cancel_model(&mut self, api: &mut dyn LiveApi) {
        let (Some(token), Some(session)) = (self.token.clone(), self.model.session) else { return };
        let pending = ModelState { state: "cancelling".into(), active: true, ..self.model.clone() };
        self.model = pending;
        match api.call("live_model_cancel", &[json!(token), json!(session)]) {
            Ok(result) => self.render_model(&result),
            Err(_) => self.model_status_override = Some(copy::MODEL_CANCEL_FAILED.into()),
        }
    }

    fn model_work(&self) -> bool {
        self.model_pending.is_some() || self.model.active
    }

    pub fn controls(&self) -> Controls {
        let s = self.snap();
        let active = s.active();
        let work = active || s.listing;
        let mic_without_device = self.source == Source::Mic && self.device[Source::Mic.index()].is_none();
        let model_work = self.model_work();
        let paused = s.phase == "paused";
        Controls {
            // A source/device change may cancel a check; regular capture still locks the selectors.
            source: !((active && !s.checking) || s.listing || model_work),
            gain: !(work || model_work),
            translate: !work,
            english_only: !(work || model_work),
            start: !(work || model_work || mic_without_device),
            resume: paused,
            pause: s.phase == "listening" && !s.checking,
            stop: !(s.checking || (!active && !paused) || s.phase == "stopping"),
            refresh: !work,
            check_start: !(work || model_work || mic_without_device || paused),
            check_stop: !(model_work || !s.checking || s.phase == "stopping"),
            model_verify: !(work || model_work || s.phase != "idle"),
            model_install: !(work || model_work || s.phase != "idle"),
            model_cancel: self.model.active && self.model.state != "cancelling",
        }
    }

    fn payload(&self, with_translate: bool) -> Value {
        let src = self.source;
        let mut v = json!({"source": src.key(), "device_id": self.device[src.index()], "gain_db": self.gain[src.index()]});
        if with_translate {
            v["translate"] = json!(self.translate);
            v["consent"] = json!(false);
        }
        v
    }

    /// Apply one user action. Returns the gain to persist, when it changed.
    pub fn apply(&mut self, api: &mut dyn LiveApi, act: Act) -> Option<(usize, u64)> {
        self.token.as_ref()?;
        let c = self.controls();
        match act {
            Act::Start if c.start => {
                let p = self.payload(true);
                self.command(api, "live_start", p);
            }
            Act::Pause if c.pause => self.command(api, "live_pause", Value::Null),
            Act::Stop if c.stop => self.command(api, "live_stop", Value::Null),
            Act::Refresh if c.refresh => self.command(api, "live_list", Value::Null),
            Act::CheckStart if c.check_start => {
                let p = self.payload(false);
                self.command(api, "live_check_start", p);
            }
            Act::CheckStop if c.check_stop => self.command(api, "live_check_stop", Value::Null),
            Act::ModelVerify if c.model_verify => self.begin_model(ModelAction::Verify),
            Act::ModelInstall if c.model_install => self.begin_model(ModelAction::Install),
            Act::ModelCancel if c.model_cancel => self.cancel_model(api),
            Act::Source(src) if c.source && src != self.source => {
                self.clear_check_on_selection(api);
                self.source = src;
            }
            Act::Device(id) if c.source && self.device[self.source.index()] != id => {
                self.clear_check_on_selection(api);
                self.device[self.source.index()] = id;
            }
            Act::Gain(db) if c.gain && GAINS.contains(&db) && self.gain[self.source.index()] != db => {
                let i = self.source.index();
                self.gain[i] = db;
                self.clear_check_on_selection(api);
                return Some((i, db));
            }
            Act::Translate(on) if c.translate => self.translate = on,
            Act::EnglishOnly if c.english_only => self.translate = false,
            Act::Pin(on) => {
                self.pin = on;
                if let Some(args) = self.page_args(json!(on)) {
                    let _ = api.call("live_pin", &args);
                }
            }
            _ => {}
        }
        None
    }

    fn begin_model(&mut self, action: ModelAction) {
        self.model_pending = Some(action);
        self.model_status_override = Some(if action == ModelAction::Install { copy::MODEL_ASKING_INSTALL } else { copy::MODEL_ASKING_VERIFY }.into());
    }

    fn clear_check_on_selection(&mut self, api: &mut dyn LiveApi) {
        let s = self.snap();
        if s.checking || s.check.is_some() {
            self.command(api, "live_check_clear", Value::Null);
        }
        self.clear_check();
    }

    // ---- derived text -------------------------------------------------------------------------------------

    fn lamp(&self) -> (&'static str, bool) {
        let s = self.snap();
        let listening = s.phase == "listening";
        let text = if s.checking && listening { copy::LAMP_CHECKING } else { copy::lamp(&s.phase).unwrap_or("") };
        (text, listening)
    }

    fn status(&self) -> String {
        if let Some(o) = &self.status_override {
            return o.clone();
        }
        let Some(s) = &self.state else { return copy::STATUS_INITIAL.into() };
        if let Some(code) = &s.code {
            copy::error(code).into()
        } else if s.listing {
            copy::STATUS_LISTING.into()
        } else if s.phase == "idle" {
            copy::STATUS_IDLE.into()
        } else if s.phase == "paused" {
            copy::STATUS_PAUSED.into()
        } else {
            String::new()
        }
    }

    fn model_status(&self) -> String {
        if let Some(o) = &self.model_status_override {
            return o.clone();
        }
        if self.model.state == "unchecked" && self.model.session.is_none() && !self.model.active {
            return copy::MODEL_INITIAL.into();
        }
        let m = &self.model;
        let base = match &m.code {
            Some(code) => copy::model_error(code),
            None => copy::model_message(&m.state),
        };
        match (m.state.as_str(), m.received) {
            ("downloading", Some(r)) => format!("{base} {} / 310 MB", (r as f64 / 1_000_000.0).round() as u64),
            _ => base.into(),
        }
    }

    fn vi_text(&self, row: &Row) -> String {
        if !row.vi.is_empty() {
            return row.vi.clone();
        }
        let s = self.snap();
        if row.skipped {
            copy::skip_label(&row.skip_reason).into()
        } else if s.code.as_deref() == Some("translation_unavailable") {
            copy::VI_UNAVAILABLE.into()
        } else if row.seq.is_some_and(|q| q < s.vi_seq) {
            copy::VI_SKIPPED.into()
        } else {
            copy::VI_PENDING.into()
        }
    }

    fn vi_placeholder(&self) -> &'static str {
        if self.snap().checking {
            copy::VI_CHECKING
        } else if self.translate {
            copy::VI_WAITING
        } else {
            copy::VI_OFF
        }
    }
}

impl Default for LiveView {
    fn default() -> Self {
        LiveView::new()
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Page

pub struct Live {
    view: LiveView,
}

impl Live {
    pub fn new() -> Live {
        Live { view: LiveView::new() }
    }
}

impl Page for Live {
    fn id(&self) -> &'static str {
        "live"
    }

    fn title(&self) -> &str {
        copy::TITLE
    }

    fn icon(&self) -> &'static str {
        ph::SUBTITLES
    }

    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PageCx) {
        if !self.view.is_open() {
            let cfg = cx.controller.config().clone();
            self.view.open(cx.controller, &cfg);
        }
        self.view.tick(cx.controller, Instant::now());
        let mut acts = Vec::new();
        draw(ui, &mut self.view, cx.theme, &mut acts);
        for act in acts {
            if let Some((i, db)) = self.view.apply(cx.controller, act) {
                cx.save_config(json!({ GAIN_KEYS[i]: db }));
            }
        }
        // Poll while the page is shown; a queued Windows dialog / installer step runs on the next frame.
        cx.request_repaint_after(if self.view.model_pending.is_some() { Duration::from_millis(16) } else { POLL });
    }

    fn on_leave(&mut self, cx: &mut PageCx) {
        self.view.leave(cx.controller);
    }

    fn on_visibility(&mut self, visible: bool, cx: &mut PageCx) {
        self.view.visibility(cx.controller, visible);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Drawing

fn primary(theme: &Theme, text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_owned()).color(theme::BG).strong()).fill(theme.accent)
}

fn pane(ui: &mut egui::Ui, (id, code, title): (&str, &str, &str), theme: &Theme, height: f32, placeholder: &str, rows: &[(Option<u64>, String, bool)]) {
    egui::Frame::new().fill(theme::BG).stroke(egui::Stroke::new(1.0, theme::LINE)).corner_radius(8.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let code_color = if code == "VI" { theme.accent } else { theme::FG };
            ui.label(RichText::new(code).small().strong().color(code_color).background_color(theme.sel));
            ui.label(RichText::new(title).strong());
        });
        ui.separator();
        egui::ScrollArea::vertical().id_salt(id).stick_to_bottom(true).auto_shrink([false, false]).max_height(height).min_scrolled_height(height).show(ui, |ui| {
            ui.add_space(2.0);
            if rows.is_empty() {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui.label(RichText::new(placeholder).color(theme::DIM));
                });
            }
            for (seq, text, pending) in rows {
                ui.horizontal_top(|ui| {
                    ui.add_space(8.0);
                    ui.allocate_ui_with_layout(egui::vec2(30.0, 18.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.label(RichText::new(seq.map(|s| s.to_string()).unwrap_or_default()).small().color(theme::DIM));
                    });
                    let w = (ui.available_width() - 10.0).max(40.0);
                    ui.allocate_ui_with_layout(egui::vec2(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        let color = if *pending { theme::DIM } else { theme::FG };
                        ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
                    });
                });
                ui.separator();
            }
        });
    });
}

fn draw(ui: &mut egui::Ui, v: &mut LiveView, theme: &Theme, acts: &mut Vec<Act>) {
    let c = v.controls();
    let snap = v.snap();
    let width = ui.available_width();

    // Header
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(copy::KICKER.to_uppercase()).small().color(theme::DIM));
            ui.heading(RichText::new(copy::TITLE).color(theme::FG));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            egui::Frame::new().stroke(egui::Stroke::new(1.0, theme::LINE)).corner_radius(12.0).inner_margin(egui::Margin::symmetric(9, 3)).show(ui, |ui| {
                ui.label(v.source.label());
            });
        });
    });
    ui.add_space(8.0);

    // Primary actions
    ui.horizontal(|ui| {
        let start_label = if c.resume { copy::RESUME } else { copy::START };
        if ui.add_enabled(c.start, primary(theme, start_label).min_size(egui::vec2(0.0, 30.0))).clicked() {
            acts.push(Act::Start);
        }
        if ui.add_enabled(c.pause, egui::Button::new(copy::PAUSE).min_size(egui::vec2(0.0, 30.0))).clicked() {
            acts.push(Act::Pause);
        }
        if ui.add_enabled(c.stop, egui::Button::new(copy::STOP).min_size(egui::vec2(0.0, 30.0))).clicked() {
            acts.push(Act::Stop);
        }
        let (lamp, listening) = v.lamp();
        ui.label(RichText::new(lamp).color(if listening { Color32::from_rgb(0x72, 0xd6, 0x9b) } else { theme::DIM }));
    });
    ui.add_space(4.0);
    ui.label(RichText::new(v.status()).small().color(theme::DIM));
    ui.add_space(4.0);

    // Two panes
    let height = (ui.ctx().content_rect().height() * 0.36).clamp(150.0, 440.0);
    let en_rows: Vec<(Option<u64>, String, bool)> = v.rows.iter().map(|r| (r.seq, r.en.clone(), false)).collect();
    let vi_rows: Vec<(Option<u64>, String, bool)> = if v.translate { v.rows.iter().map(|r| (r.seq, v.vi_text(r), r.vi.is_empty())).collect() } else { Vec::new() };
    let vi_placeholder = v.vi_placeholder();
    let gap = 12.0;
    let w = ((width - gap) / 2.0).floor().max(120.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        ui.allocate_ui_with_layout(egui::vec2(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
            pane(ui, ("live-en", "EN", "English"), theme, height, copy::EN_PLACEHOLDER, &en_rows);
        });
        ui.allocate_ui_with_layout(egui::vec2(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
            pane(ui, ("live-vi", "VI", "Tiếng Việt"), theme, height, vi_placeholder, &vi_rows);
        });
    });
    ui.add_space(6.0);
    ui.label(RichText::new(copy::PRIVACY).small().color(theme::DIM));
    ui.add_space(8.0);

    let resp = egui::CollapsingHeader::new(RichText::new(copy::SETTINGS).strong()).id_salt("live-settings").open(Some(v.settings_open)).show(ui, |ui| settings(ui, v, theme, &snap, acts));
    if resp.header_response.clicked() {
        v.settings_open = !v.settings_open;
    }
}

fn settings(ui: &mut egui::Ui, v: &LiveView, theme: &Theme, snap: &Snapshot, acts: &mut Vec<Act>) {
    let c = v.controls();
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        field(ui, copy::FIELD_SOURCE, |ui, label| {
            ui.add_enabled_ui(c.source, |ui| {
                egui::ComboBox::from_id_salt("live-source").selected_text(v.source.label()).width(200.0).show_ui(ui, |ui| {
                    for src in [Source::Playback, Source::Mic] {
                        if ui.selectable_label(v.source == src, src.label()).clicked() {
                            acts.push(Act::Source(src));
                        }
                    }
                })
                .response
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, label));
            });
        });
        field(ui, copy::FIELD_DEVICE, |ui, label| {
            let current = v.device[v.source.index()].clone();
            let entries: Vec<&Device> = snap.devices.iter().filter(|d| d.source == v.source.key()).collect();
            let default_label = if v.source == Source::Playback { copy::DEVICE_DEFAULT_PLAYBACK } else { copy::DEVICE_PICK_MIC };
            let selected = entries.iter().find(|d| Some(&d.id) == current.as_ref()).map_or_else(|| default_label.to_owned(), |d| device_label(d));
            ui.add_enabled_ui(c.source, |ui| {
                egui::ComboBox::from_id_salt(format!("live-device-{}", v.source.key())).selected_text(selected).width(260.0).show_ui(ui, |ui| {
                    if ui.selectable_label(current.is_none(), default_label).clicked() {
                        acts.push(Act::Device(None));
                    }
                    for d in &entries {
                        if ui.selectable_label(current.as_ref() == Some(&d.id), device_label(d)).clicked() {
                            acts.push(Act::Device(Some(d.id.clone())));
                        }
                    }
                })
                .response
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, label));
            });
        });
        field(ui, copy::FIELD_GAIN, |ui, label| {
            let db = v.gain[v.source.index()];
            ui.add_enabled_ui(c.gain, |ui| {
                egui::ComboBox::from_id_salt("live-gain").selected_text(gain_label(db)).width(140.0).show_ui(ui, |ui| {
                    for g in GAINS {
                        if ui.selectable_label(g == db, gain_label(g)).clicked() {
                            acts.push(Act::Gain(g));
                        }
                    }
                })
                .response
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, label));
            });
        });
    });
    ui.label(RichText::new(if v.source == Source::Playback { copy::HINT_PLAYBACK } else { copy::HINT_MIC }).small().color(theme::DIM));
    ui.label(RichText::new(copy::HINT_GAIN).small().color(theme::DIM));
    ui.add_space(8.0);

    ui.horizontal_wrapped(|ui| {
        let mut translate = v.translate;
        if ui.add_enabled(c.translate, egui::Checkbox::new(&mut translate, copy::TRANSLATE)).changed() {
            acts.push(Act::Translate(translate));
        }
        if ui.add_enabled(c.english_only, egui::Button::new(copy::ENGLISH_ONLY)).clicked() {
            acts.push(Act::EnglishOnly);
        }
        let mut pin = v.pin;
        if ui.add(egui::Checkbox::new(&mut pin, copy::PIN)).changed() {
            acts.push(Act::Pin(pin));
        }
    });
    if v.translate {
        ui.label(RichText::new(copy::VI_WARNING).small().color(theme::DIM));
    }
    ui.add_space(8.0);

    // Model card
    egui::Frame::new().fill(theme::PANEL).stroke(egui::Stroke::new(1.0, theme::LINE)).corner_radius(6.0).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(copy::MODEL_HEADING).strong());
        ui.label(RichText::new(copy::MODEL_INFO).small().color(theme::DIM));
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(c.model_verify, egui::Button::new(copy::MODEL_VERIFY)).clicked() {
                acts.push(Act::ModelVerify);
            }
            if ui.add_enabled(c.model_install, primary(theme, copy::MODEL_INSTALL)).clicked() {
                acts.push(Act::ModelInstall);
            }
            if v.model.active && ui.add_enabled(c.model_cancel, egui::Button::new(copy::MODEL_CANCEL)).clicked() {
                acts.push(Act::ModelCancel);
            }
        });
        if v.model.state == "downloading" {
            let got = v.model.received.unwrap_or(0).min(MODEL_TOTAL);
            ui.add(egui::ProgressBar::new(got as f32 / MODEL_TOTAL as f32).desired_height(12.0).fill(theme.accent));
        }
        ui.label(RichText::new(v.model_status()).small().color(if v.model.code.is_some() { theme::BAD } else { theme::DIM }));
    });
    ui.add_space(8.0);

    if ui.add_enabled(c.refresh, egui::Button::new(copy::REFRESH)).clicked() {
        acts.push(Act::Refresh);
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let start = ui.add_enabled(c.check_start, egui::Button::new(copy::CHECK_START));
        let start = if snap.phase == "paused" { start.on_disabled_hover_text(copy::CHECK_PAUSED_TIP) } else { start };
        if start.clicked() {
            acts.push(Act::CheckStart);
        }
        if ui.add_enabled(c.check_stop, egui::Button::new(copy::CHECK_STOP)).clicked() {
            acts.push(Act::CheckStop);
        }
    });
    if let Some(check) = &snap.check {
        check_result(ui, theme, check);
    }
}

fn field(ui: &mut egui::Ui, label: &str, body: impl FnOnce(&mut egui::Ui, &str)) {
    ui.allocate_ui_with_layout(egui::vec2(280.0, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.label(RichText::new(label).small().color(theme::DIM));
        body(ui, label);
    });
}

fn device_label(d: &Device) -> String {
    if d.is_default { format!("{}{}", d.name, copy::DEVICE_DEFAULT_SUFFIX) } else { d.name.clone() }
}

fn gain_label(db: u64) -> String {
    if db == 0 { "Tắt (0 dB)".into() } else { format!("+{db} dB") }
}

fn check_result(ui: &mut egui::Ui, theme: &Theme, check: &Value) {
    ui.add_space(6.0);
    let phase = check["phase"].as_str().unwrap_or("");
    if phase == "listening" {
        let level = check["level"].as_f64().unwrap_or(0.0).clamp(0.0, 100.0) as f32 / 100.0;
        ui.add(egui::ProgressBar::new(level).desired_height(14.0).fill(theme.accent));
    }
    let outcome = check["outcome"].as_str();
    let msg = match (outcome, phase) {
        (Some(o), _) => copy::check_label(o),
        (None, "listening") => copy::CHECK_LISTENING,
        (None, "starting") => copy::CHECK_STARTING,
        _ => "",
    };
    if !msg.is_empty() {
        ui.label(RichText::new(msg).small().color(theme::DIM));
    }
    if check["model"].as_bool() == Some(false) && outcome != Some("model_unavailable") {
        ui.label(RichText::new(copy::CHECK_NO_MODEL).small().color(theme::DIM));
    }
    if let Some(sample) = check["sample"].as_str().filter(|s| !s.is_empty()) {
        ui.label(RichText::new(sample).size(16.0));
    }
}
