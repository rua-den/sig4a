//! "Dọn ổ": native port of the cleaner area of ui.html. Sub-tabs: artefact scan + review (recycle / permanent),
//! read-only duplicates finder, and (in `disk.rs`) the read-only disk size analysis.
//!
//! Every operation goes through `Controller::call("cleaner_*", ..)`, the same dispatcher the WebView bridge uses, so
//! scan ids, one-time review tickets and scope revalidation are enforced by the backend exactly as before. The UI
//! additionally mirrors ui.html: controls are disabled whenever the scan no longer matches the saved scope, a failed
//! clean marks its scan as unusable, and any change of the selection or the scope cancels an armed review.

use super::disk::DiskView;
use super::{Page, PageCx};
use crate::native::theme;
use egui::{Align, Color32, Layout, Rect, RichText, Sense, Ui, UiBuilder, Vec2};
use egui_phosphor::regular as ph;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

pub(super) const POLL: Duration = Duration::from_millis(300);
const ROW_H: f32 = 22.0;
const LIST_ROWS: f32 = 10.0;

// ---------------------------------------------------------------------------------------------------------------
// Shared helpers (also used by disk.rs)

/// `fmtSize` of ui.html.
pub(super) fn fmt_size(n: u64) -> String {
    let f = n as f64;
    if n >= 1 << 30 {
        format!("{:.2} GB", f / 1_073_741_824.0)
    } else if n >= 1 << 20 {
        format!("{:.1} MB", f / 1_048_576.0)
    } else if n >= 1 << 10 {
        format!("{:.0} KB", f / 1024.0)
    } else {
        format!("{n} B")
    }
}

/// `shortPath` of ui.html: the last three components with a leading ellipsis.
pub(super) fn short_path(p: &str) -> String {
    let parts: Vec<&str> = p.split(['\\', '/']).filter(|s| !s.is_empty()).collect();
    if parts.len() > 3 {
        format!("…\\{}", parts[parts.len() - 3..].join("\\"))
    } else {
        p.to_owned()
    }
}

pub(super) fn u(v: &Value, k: &str) -> u64 {
    v[k].as_u64().unwrap_or(0)
}

pub(super) fn strings(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default()
}

pub(super) fn call(cx: &mut PageCx, method: &str, args: &[Value]) -> Value {
    cx.controller.call(method, args).unwrap_or(Value::Null)
}

/// Button; `primary` tints the label with the accent (`.b.p`).
pub(super) fn button(ui: &mut Ui, cx: &PageCx, enabled: bool, primary: bool, text: &str) -> bool {
    let rt = if primary { RichText::new(text).color(cx.theme.accent) } else { RichText::new(text) };
    ui.add_enabled(enabled, egui::Button::new(rt)).clicked()
}

/// Left-aligned (or right-aligned) single-line label clipped to `rect`.
pub(super) fn put_text(ui: &mut Ui, rect: Rect, text: impl Into<String>, color: Color32, right: bool, hover: Option<&str>) {
    let layout = if right { Layout::right_to_left(Align::Center) } else { Layout::left_to_right(Align::Center) };
    let r = ui.scope_builder(UiBuilder::new().max_rect(rect).layout(layout), |ui| {
        ui.add(egui::Label::new(RichText::new(text.into()).color(color)).truncate().selectable(false))
    });
    if let Some(h) = hover {
        r.inner.on_hover_text(h.to_owned());
    }
}

/// A horizontal bar (`.track` + `i`) filled to `frac` in `color`.
pub(super) fn bar(ui: &Ui, rect: Rect, frac: f32, color: Color32) {
    let r = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), 7.0));
    ui.painter().rect_filled(r, 2.0, theme::TRACK);
    let w = r.width() * frac.clamp(0.0, 1.0);
    if w > 0.0 {
        ui.painter().rect_filled(Rect::from_min_size(r.min, Vec2::new(w, r.height())), 2.0, color);
    }
}

/// `.cbar` row: shortened path | bar | size.
fn cbar(ui: &mut Ui, path: &str, size: u64, max: u64, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 18.0), Sense::hover());
    let size_w = 64.0;
    let col = ((rect.width() - size_w - 12.0) / 2.0).max(10.0);
    let label = Rect::from_min_size(rect.min, Vec2::new(col, rect.height()));
    let track = Rect::from_min_size(egui::pos2(rect.left() + col + 6.0, rect.top()), Vec2::new(col, rect.height()));
    let sz = Rect::from_min_max(egui::pos2(rect.right() - size_w, rect.top()), rect.max);
    put_text(ui, label, short_path(path), theme::FG, false, Some(path));
    bar(ui, track, size as f32 / max.max(1) as f32, color);
    put_text(ui, sz, fmt_size(size), theme::DIM, true, None);
}

fn charts(ui: &mut Ui, label: &str, list: &Value, color: Color32) {
    ui.label(RichText::new(label).size(11.0).color(theme::DIM));
    let arr = list.as_array().cloned().unwrap_or_default();
    if arr.is_empty() {
        ui.label(RichText::new("không có dữ liệu").color(theme::DIM));
    }
    let max = arr.iter().map(|e| u(e, "size")).max().unwrap_or(0);
    for e in &arr {
        cbar(ui, e["path"].as_str().unwrap_or(""), u(e, "size"), max, color);
    }
}

fn wrapped(ui: &mut Ui, text: impl Into<String>, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text.into()).color(color)).wrap());
}

/// "Thành công: n · Lỗi ..." plus one line per outcome (ui.html `#cresult`).
pub(super) fn outcomes_ui(ui: &mut Ui, outs: &[Value], header: impl Fn(usize, usize) -> String) {
    if outs.is_empty() {
        return;
    }
    let ok = outs.iter().filter(|o| o["ok"] == true).count();
    ui.label(RichText::new(header(ok, outs.len() - ok)).strong());
    for o in outs {
        let id = o["id"].as_str().filter(|s| !s.is_empty()).map(|s| format!("{s}: ")).unwrap_or_default();
        let (txt, col) = if o["ok"] == true {
            ("✓ Thành công".to_owned(), theme::OK)
        } else {
            (format!("⚠ {}", o["err"].as_str().unwrap_or("Lỗi")), theme::BAD)
        };
        wrapped(ui, format!("{id}{txt}"), col);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Saved cleaner scope

#[derive(Clone, Debug, PartialEq, Default)]
struct CleanCfg {
    roots: Vec<String>,
    days: u64,
    min: u64,
}

impl CleanCfg {
    fn json(&self) -> Value {
        json!({"roots": self.roots, "days": self.days, "min": self.min})
    }
}

fn lines(text: &str) -> Vec<String> {
    text.split('\n').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Artifacts,
    Dups,
    Tree,
}

#[derive(Clone, Debug)]
struct Item {
    id: String,
    path: String,
    kind: String,
    size: u64,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Recycle,
    Permanent,
}

impl Mode {
    fn key(self) -> &'static str {
        if self == Mode::Permanent { "permanent" } else { "recycle" }
    }
}

/// An armed (reviewed) selection awaiting confirmation.
struct Review {
    mode: Mode,
    scan: String,
    ids: Vec<String>,
    ticket: String,
    count: u64,
    bytes: u64,
    items: Vec<Item>,
}

enum Act {
    Save,
    Scan,
    Arm(Mode),
    Cancel,
    Confirm,
    DupsScan,
}

pub struct Cleaner {
    tab: Tab,
    loaded: bool,
    last_pass: u64,
    entered: bool,
    saved: CleanCfg,
    roots_text: String,
    days_text: String,
    min_text: String,
    // artefacts
    status: Value,
    items: Vec<Item>,
    sig: String,
    scanned: bool,
    failed_scan: Option<String>,
    sel: BTreeSet<String>,
    review: Option<Review>,
    last_poll: Option<Instant>,
    // duplicates
    dups: Value,
    dup_rows: Vec<(bool, String)>,
    last_dups_poll: Option<Instant>,
    disk: DiskView,
}

impl Default for Cleaner {
    fn default() -> Self {
        Cleaner {
            tab: Tab::Artifacts,
            loaded: false,
            last_pass: 0,
            entered: false,
            saved: CleanCfg::default(),
            roots_text: String::new(),
            days_text: "0".into(),
            min_text: "0".into(),
            status: Value::Null,
            items: Vec::new(),
            sig: String::new(),
            scanned: false,
            failed_scan: None,
            sel: BTreeSet::new(),
            review: None,
            last_poll: None,
            dups: Value::Null,
            dup_rows: Vec::new(),
            last_dups_poll: None,
            disk: DiskView::default(),
        }
    }
}

impl Page for Cleaner {
    fn id(&self) -> &'static str {
        "cleaner"
    }

    fn title(&self) -> &str {
        "Dọn ổ"
    }

    fn icon(&self) -> &'static str {
        ph::BROOM
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PageCx) {
        self.lifecycle(cx);
        self.poll(cx);
        ui.heading(RichText::new("Dọn ổ").color(theme::FG));
        ui.add_space(6.0);
        self.config_ui(ui, cx);
        ui.add_space(6.0);
        self.tabs_ui(ui, cx);
        ui.add_space(6.0);
        match self.tab {
            Tab::Artifacts => self.artifacts_ui(ui, cx),
            Tab::Dups => self.dups_ui(ui, cx),
            Tab::Tree => self.disk.ui(ui, cx),
        }
    }
}

impl Cleaner {
    // ---- lifecycle / polling -----------------------------------------------------------------------------------

    fn lifecycle(&mut self, cx: &mut PageCx) {
        let pass = cx.ctx.cumulative_pass_nr();
        let reentered = self.entered && pass > self.last_pass + 3;
        self.last_pass = pass;
        if !self.loaded && cx.state().get("cfg").is_some_and(Value::is_object) {
            self.loaded = true;
            self.load_config(cx);
        }
        if !self.entered || reentered {
            // Leaving the route cancels armed confirmations (ui.html `toolTab`); status is fetched again on entry.
            self.cancel_review(cx);
            self.disk.cancel_review(cx);
            self.entered = true;
            let s = call(cx, "cleaner_status", &[]);
            self.apply_status(cx, s);
            let d = call(cx, "cleaner_dups_status", &[]);
            self.apply_dups(d);
            self.disk.on_enter(cx);
        }
    }

    fn poll(&mut self, cx: &mut PageCx) {
        let phase = self.status["phase"].as_str().unwrap_or("");
        if matches!(phase, "scanning" | "cleaning") {
            cx.request_repaint_after(POLL);
            if self.last_poll.is_none_or(|t| t.elapsed() >= POLL) {
                self.last_poll = Some(Instant::now());
                let s = call(cx, "cleaner_status", &[]);
                self.apply_status(cx, s);
            }
        }
        if self.dups["phase"] == "scanning" {
            cx.request_repaint_after(POLL);
            if self.last_dups_poll.is_none_or(|t| t.elapsed() >= POLL) {
                self.last_dups_poll = Some(Instant::now());
                let d = call(cx, "cleaner_dups_status", &[]);
                self.apply_dups(d);
            }
        }
        self.disk.poll(cx);
    }

    fn load_config(&mut self, cx: &PageCx) {
        let cfg = cx.config();
        let roots = cfg.get("cleaner_roots").map(strings).unwrap_or_default().into_iter().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect();
        self.saved = CleanCfg {
            roots,
            days: cfg.get("cleaner_skip_recent_days").and_then(Value::as_u64).unwrap_or(0),
            min: cfg.get("cleaner_dups_min_kb").and_then(Value::as_u64).unwrap_or(0),
        };
        self.roots_text = self.saved.roots.join("\n");
        self.days_text = self.saved.days.to_string();
        self.min_text = self.saved.min.to_string();
    }

    fn draft(&self) -> CleanCfg {
        CleanCfg {
            roots: lines(&self.roots_text),
            days: self.days_text.trim().parse::<u64>().unwrap_or(0).min(365),
            min: self.min_text.trim().parse::<u64>().unwrap_or(0),
        }
    }

    fn phase(&self) -> &str {
        self.status["phase"].as_str().unwrap_or("")
    }

    fn busy(&self) -> bool {
        matches!(self.phase(), "scanning" | "cleaning")
    }

    fn scan_id(&self) -> Option<&str> {
        self.status["scan_id"].as_str()
    }

    /// `cleanScopeValid`: the scan is finished, not interrupted/failed and was made for exactly the saved scope.
    fn scope_valid(&self) -> bool {
        let s = &self.status;
        self.scan_id().is_some_and(|id| {
            s["phase"] == "done"
                && s["interrupted"] != true
                && self.failed_scan.as_deref() != Some(id)
                && strings(&s["scope"]) == self.saved.roots
                && s["skip_recent_days"].as_u64() == Some(self.saved.days)
                && self.draft() == self.saved
        })
    }

    fn can_act(&self) -> bool {
        self.scope_valid() && !self.busy() && self.tab == Tab::Artifacts
    }

    fn selected_items(&self) -> Vec<&Item> {
        self.items.iter().filter(|i| self.sel.contains(&i.id)).collect()
    }

    // ---- state application ---------------------------------------------------------------------------------------

    fn apply_status(&mut self, cx: &mut PageCx, s: Value) {
        if s.is_null() {
            return;
        }
        if s["scan_id"].is_string() {
            self.scanned = true;
        }
        let items: Vec<Item> = s["items"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|i| Item {
                        id: i["id"].as_str().unwrap_or("").into(),
                        path: i["path"].as_str().unwrap_or("").into(),
                        kind: i["kind"].as_str().unwrap_or("").into(),
                        size: u(i, "size"),
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.status = s;
        if self.review.as_ref().is_some_and(|r| !self.scope_valid() || Some(r.scan.as_str()) != self.scan_id()) {
            self.cancel_review(cx);
        }
        let sig = format!("{}|{}", self.scan_id().unwrap_or(""), items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>().join(","));
        if sig != self.sig {
            self.sig = sig;
            self.cancel_review(cx);
            self.sel.clear(); // identical rows in a new manifest still start unchecked
        }
        self.items = items;
    }

    fn apply_dups(&mut self, d: Value) {
        if d.is_null() {
            return;
        }
        self.dup_rows.clear();
        for g in d["groups"].as_array().map(Vec::as_slice).unwrap_or_default() {
            let files = strings(&g["files"]);
            self.dup_rows.push((
                true,
                format!(
                    "{} bản · {} mỗi bản · lãng phí {} · {}",
                    files.len(),
                    fmt_size(u(g, "size_each")),
                    fmt_size(u(g, "wasted")),
                    g["hash"].as_str().unwrap_or("")
                ),
            ));
            self.dup_rows.extend(files.into_iter().map(|f| (false, f)));
        }
        self.dups = d;
    }

    fn cancel_review(&mut self, cx: &mut PageCx) {
        if let Some(r) = self.review.take() {
            if !r.ticket.is_empty() {
                call(cx, "cleaner_cancel_review", &[json!(r.ticket)]);
            }
        }
    }

    // ---- UI ---------------------------------------------------------------------------------------------------------

    fn config_ui(&mut self, ui: &mut Ui, cx: &mut PageCx) {
        let before = (self.roots_text.clone(), self.days_text.clone(), self.min_text.clone());
        ui.label("Thư mục cần quét (mỗi dòng một đường dẫn)");
        ui.add(
            egui::TextEdit::multiline(&mut self.roots_text)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("Nhập đường dẫn thư mục muốn quét"),
        );
        ui.label(RichText::new("Phạm vi đã lưu").strong());
        if self.saved.roots.is_empty() {
            ui.label(RichText::new("• Chưa chọn thư mục. Nhập và lưu trước khi quét.").color(theme::DIM));
        }
        for r in &self.saved.roots {
            wrapped(ui, format!("• {r}"), theme::FG);
        }
        let dirty = self.draft() != self.saved;
        if dirty {
            wrapped(ui, "Có thay đổi chưa lưu. Lưu cấu hình trước khi quét hoặc dọn.", theme::WARN);
        }
        ui.horizontal(|ui| {
            let l = ui.label("Bỏ qua project vừa build trong N ngày (0 = không bỏ qua)");
            ui.add(egui::TextEdit::singleline(&mut self.days_text).desired_width(60.0)).labelled_by(l.id);
        });
        ui.horizontal(|ui| {
            let l = ui.label("File trùng: bỏ qua file nhỏ hơn (KB, 0 = mọi file)");
            ui.add(egui::TextEdit::singleline(&mut self.min_text).desired_width(80.0)).labelled_by(l.id);
        });
        if before != (self.roots_text.clone(), self.days_text.clone(), self.min_text.clone()) {
            self.cancel_review(cx);
        }
        let dups_busy = self.dups["phase"] == "scanning";
        if button(ui, cx, !self.busy() && !dups_busy, false, "Lưu cấu hình dọn ổ") {
            self.act(cx, Act::Save);
        }
    }

    fn tabs_ui(&mut self, ui: &mut Ui, cx: &mut PageCx) {
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            for (tab, label) in [
                (Tab::Artifacts, "Artefact có thể dọn"),
                (Tab::Dups, "File trùng (chỉ đọc)"),
                (Tab::Tree, "Phân tích dung lượng (chỉ đọc)"),
            ] {
                if ui.selectable_label(self.tab == tab, label).clicked() {
                    pick = Some(tab);
                }
            }
        });
        if let Some(tab) = pick {
            if tab != self.tab {
                self.cancel_review(cx);
            }
            if tab != Tab::Tree {
                self.disk.cancel_review(cx);
            }
            self.tab = tab;
        }
    }

    fn ready(&self) -> bool {
        !self.saved.roots.is_empty() && self.draft() == self.saved
    }

    fn artifacts_ui(&mut self, ui: &mut Ui, cx: &mut PageCx) {
        let mut act = None;
        let scanning = self.phase() == "scanning";
        let busy = self.busy();
        let label = if scanning { "Đang quét…" } else if self.scanned { "Quét lại" } else { "Quét artefact" };
        ui.horizontal_wrapped(|ui| {
            if button(ui, cx, !busy && self.ready(), true, label) {
                act = Some(Act::Scan);
            }
            wrapped(ui, self.status_text(), theme::FG);
        });
        let s = &self.status;
        let scope = if strings(&s["roots"]).is_empty() { strings(&s["scope"]) } else { strings(&s["roots"]) };
        if !scope.is_empty() {
            wrapped(ui, format!("Phạm vi phiên quét: {} · bỏ qua build trong {} ngày", scope.join(" · "), u(s, "skip_recent_days")), theme::DIM);
        }
        if self.items_list(ui) {
            act = Some(Act::Cancel);
        }
        if self.items.is_empty() && self.phase() == "done" && self.scan_id().is_some() {
            ui.label("Không tìm thấy artefact phù hợp.");
        }
        let sel = self.selected_items();
        let bytes: u64 = sel.iter().map(|i| i.size).sum();
        let total = format!("Đã chọn {} mục · {}{}", sel.len(), fmt_size(bytes), if bytes >= 1024 { format!(" ({bytes} B)") } else { String::new() });
        let none = sel.is_empty();
        ui.label(total);
        let can = self.can_act() && !none;
        ui.horizontal_wrapped(|ui| {
            if button(ui, cx, can, true, "Đưa vào Thùng rác…") {
                act = Some(Act::Arm(Mode::Recycle));
            }
            if button(ui, cx, can, false, "Xoá vĩnh viễn…") {
                act = Some(Act::Arm(Mode::Permanent));
            }
        });
        self.review_ui(ui, cx, &mut act);
        outcomes_ui(ui, self.status["outcomes"].as_array().map(Vec::as_slice).unwrap_or_default(), |ok, bad| {
            format!("Thành công: {ok} · Lỗi hoặc chưa hoàn tất: {bad}")
        });
        let s = self.status.clone();
        egui::CollapsingHeader::new("Thống kê dung lượng").show(ui, |ui| {
            charts(ui, "THƯ MỤC NẶNG", &s["top_folders"], cx.theme.accent);
            ui.add_space(6.0);
            charts(ui, "FILE NẶNG (trong artefact đã quét)", &s["top_files"], theme::WARN);
        });
        if let Some(a) = act {
            self.act(cx, a);
        }
    }

    fn status_text(&self) -> String {
        let s = &self.status;
        if s.is_null() {
            return "Chưa quét".into();
        }
        let errs: Vec<String> = strings(&s["errors"]).into_iter().filter(|e| !e.is_empty()).collect();
        let scan_errs: Vec<String> = strings(&s["manifest_errors"]).into_iter().filter(|e| !e.is_empty()).collect();
        let phase = match self.phase() {
            "scanning" => "Đang quét…",
            "cleaning" => "Đang dọn…",
            "done" => "Quét xong",
            _ => "Chưa quét",
        };
        let summary = if s["scope"].is_null() {
            String::new()
        } else {
            format!(" · đã quét {} · khớp {} · tổng {} · {} ms", u(s, "scanned"), u(s, "matched"), fmt_size(u(s, "total")), u(s, "elapsed_ms"))
        };
        let partial = if s["truncated"] == true {
            " · ⚠ Quét bị cắt; kết quả chưa đầy đủ."
        } else if !scan_errs.is_empty() {
            " · ⚠ Có mục không quét được."
        } else {
            ""
        };
        let limited = if u(s, "matched") > u(s, "shown_items") {
            format!(" · Chỉ hiện {}/{} mục lớn nhất.", u(s, "shown_items"), u(s, "matched"))
        } else {
            String::new()
        };
        let stale = if self.scan_id().is_some() && !self.scope_valid() && self.phase() == "done" {
            " · Phạm vi hoặc kết quả đã đổi. Quét lại trước khi dọn."
        } else {
            ""
        };
        let mut text = if s["interrupted"] == true { "⚠ Lần dọn trước bị ngắt. Hãy quét lại.".to_owned() } else { format!("{phase}{summary}{partial}{limited}{stale}") };
        if !errs.is_empty() || !scan_errs.is_empty() {
            let all: Vec<String> = errs.into_iter().chain(scan_errs).collect();
            text += &format!(" · lỗi: {}", all.join("; "));
        }
        text
    }

    /// Returns whether the selection changed.
    fn items_list(&mut self, ui: &mut Ui) -> bool {
        if self.items.is_empty() {
            return false;
        }
        let can = self.can_act();
        let w = ui.available_width();
        let (hdr, _) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::hover());
        let (kind_w, size_w) = (110.0, 80.0);
        let cols = |r: Rect| {
            let size = Rect::from_min_max(egui::pos2(r.right() - size_w, r.top()), r.max);
            let kind = Rect::from_min_max(egui::pos2(size.left() - kind_w, r.top()), egui::pos2(size.left() - 6.0, r.bottom()));
            let path = Rect::from_min_max(egui::pos2(r.left() + 28.0, r.top()), egui::pos2(kind.left() - 6.0, r.bottom()));
            (path, kind, size)
        };
        let (p, k, s) = cols(hdr);
        put_text(ui, Rect::from_min_max(hdr.min, egui::pos2(hdr.left() + 28.0, hdr.bottom())), "Chọn", theme::DIM, false, None);
        put_text(ui, p, "Đường dẫn đầy đủ", theme::DIM, false, None);
        put_text(ui, k, "Loại", theme::DIM, false, None);
        put_text(ui, s, "Dung lượng", theme::DIM, true, None);
        let mut changed = false;
        let items = self.items.clone();
        let shown = items.len().min(LIST_ROWS as usize);
        egui::ScrollArea::vertical().id_salt("clean_items").max_height(ROW_H * shown.max(3) as f32).auto_shrink([false, true]).show_rows(ui, ROW_H, items.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for it in &items[range] {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::hover());
                let (p, k, s) = cols(rect);
                let mut on = self.sel.contains(&it.id);
                let cb = Rect::from_min_size(rect.min, Vec2::new(26.0, ROW_H));
                let label = format!("Chọn {}", it.path);
                let r = ui.put(cb, |ui: &mut Ui| ui.add_enabled(can, egui::Checkbox::without_text(&mut on)));
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, can, on, label.clone()));
                if r.changed() {
                    changed = true;
                    if on {
                        self.sel.insert(it.id.clone());
                    } else {
                        self.sel.remove(&it.id);
                    }
                }
                put_text(ui, p, it.path.clone(), theme::FG, false, Some(&it.path));
                put_text(ui, k, it.kind.clone(), theme::DIM, false, None);
                put_text(ui, s, fmt_size(it.size), theme::DIM, true, None);
            }
        });
        changed
    }
}

impl Cleaner {
    fn review_ui(&mut self, ui: &mut Ui, cx: &mut PageCx, act: &mut Option<Act>) {
        let Some(r) = &self.review else { return };
        let permanent = r.mode == Mode::Permanent;
        let title = if permanent { "Xác nhận xoá vĩnh viễn" } else { "Xác nhận đưa vào Thùng rác" };
        let note = if permanent {
            "Không thể khôi phục từ Thùng rác."
        } else {
            "Nếu Windows không thể đưa vào Thùng rác, hãy huỷ lời nhắc của Windows để không xoá vĩnh viễn."
        };
        let summary = format!("{} mục · {} ({} B). {}", r.count, fmt_size(r.bytes), r.bytes, note);
        let paths: Vec<String> = r.items.iter().map(|it| format!("{} · {} · {}", it.path, it.kind, fmt_size(it.size))).collect();
        let confirmable = self.can_act() && !r.ticket.is_empty();
        egui::Frame::new().fill(theme::PANEL).stroke(egui::Stroke::new(1.0, theme::LINE)).corner_radius(6.0).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).strong().color(if permanent { theme::BAD } else { theme::FG }));
            wrapped(ui, summary, theme::FG);
            egui::ScrollArea::vertical().id_salt("clean_review_paths").max_height(18.0 * 8.0).auto_shrink([false, true]).show_rows(ui, 18.0, paths.len(), |ui, range| {
                for p in &paths[range] {
                    ui.add(egui::Label::new(format!("• {p}")).truncate()).on_hover_text(p.clone());
                }
            });
            ui.horizontal_wrapped(|ui| {
                if button(ui, cx, true, false, "Huỷ xác nhận") {
                    *act = Some(Act::Cancel);
                }
                if button(ui, cx, confirmable, true, title) {
                    *act = Some(Act::Confirm);
                }
            });
        });
    }

    fn act(&mut self, cx: &mut PageCx, act: Act) {
        match act {
            Act::Cancel => self.cancel_review(cx),
            Act::Save => self.save(cx),
            Act::Scan => self.scan(cx),
            Act::Arm(mode) => self.arm(cx, mode),
            Act::Confirm => self.confirm(cx),
            Act::DupsScan => self.dups_scan(cx),
        }
    }

    fn save(&mut self, cx: &mut PageCx) {
        self.cancel_review(cx);
        let draft = self.draft();
        let scope_changed = draft.roots != self.saved.roots || draft.days != self.saved.days;
        let ok = cx.save_config(json!({"cleaner_roots": draft.roots, "cleaner_skip_recent_days": draft.days, "cleaner_dups_min_kb": draft.min}));
        if !ok {
            cx.toast("Không lưu được cấu hình.");
            return;
        }
        if scope_changed {
            self.failed_scan = self.scan_id().map(str::to_owned);
            self.sel.clear();
        }
        self.saved = draft;
        if scope_changed {
            let s = call(cx, "cleaner_status", &[]);
            self.apply_status(cx, s);
        }
        cx.toast("Đã lưu. Kiểm tra phạm vi trước khi quét.");
    }

    fn scan(&mut self, cx: &mut PageCx) {
        self.cancel_review(cx);
        self.sel.clear();
        let r = call(cx, "cleaner_scan", &[self.saved.json()]);
        if r["ok"] == true || r["error"] == "đang chạy" {
            let s = call(cx, "cleaner_status", &[]);
            self.apply_status(cx, s);
            self.last_poll = Some(Instant::now());
            cx.request_repaint_after(POLL);
        } else {
            cx.toast(r["error"].as_str().unwrap_or("Không quét được.").to_owned());
        }
    }

    /// Step 1: the backend validates the selection against the current scan and hands out a one-time ticket.
    fn arm(&mut self, cx: &mut PageCx, mode: Mode) {
        if !self.can_act() || self.sel.is_empty() {
            return;
        }
        self.cancel_review(cx);
        let Some(scan) = self.scan_id().map(str::to_owned) else { return };
        let items: Vec<Item> = self.selected_items().into_iter().cloned().collect();
        let ids: Vec<String> = self.sel.iter().cloned().collect(); // BTreeSet: sorted like ui.html's selectedIds()
        let (count, bytes) = (items.len() as u64, items.iter().map(|i| i.size).sum::<u64>());
        let r = call(cx, "cleaner_review", &[json!(ids), json!(mode.key()), json!(scan)]);
        let ticket = r["ticket"].as_str().unwrap_or("").to_owned();
        if r["ok"] != true || ticket.is_empty() || r["count"].as_u64() != Some(count) || r["bytes"].as_u64() != Some(bytes) {
            if !ticket.is_empty() {
                call(cx, "cleaner_cancel_review", &[json!(ticket)]);
            }
            if r["error"].as_str().is_some_and(|e| e.contains("Hãy quét lại")) {
                self.failed_scan = Some(scan);
            }
            cx.toast(r["error"].as_str().unwrap_or("Không xác nhận được phiên quét.").to_owned());
            return;
        }
        self.review = Some(Review { mode, scan, ids, ticket, count, bytes, items });
    }

    /// Step 2: submit exactly the reviewed ids, count and total; the backend consumes the ticket either way.
    fn confirm(&mut self, cx: &mut PageCx) {
        let Some(r) = self.review.take() else { return };
        let ids_now: Vec<String> = self.sel.iter().cloned().collect();
        if r.ticket.is_empty() || !self.can_act() || Some(r.scan.as_str()) != self.scan_id() || r.ids != ids_now {
            if !r.ticket.is_empty() {
                call(cx, "cleaner_cancel_review", &[json!(r.ticket)]);
            }
            return;
        }
        let res = cx.controller.call("cleaner_clean", &[json!(r.ids), json!(r.mode.key()), json!(r.scan), json!(r.ticket), json!(r.count), json!(r.bytes)]);
        match res {
            Ok(v) if v["ok"] == true => {
                let s = call(cx, "cleaner_status", &[]);
                self.apply_status(cx, s);
                self.last_poll = Some(Instant::now());
                cx.request_repaint_after(POLL);
            }
            Ok(v) => {
                self.failed_scan = Some(r.scan);
                cx.toast(v["error"].as_str().unwrap_or("Không dọn được. Quét lại trước khi thử.").to_owned());
            }
            Err(_) => {
                self.failed_scan = Some(r.scan);
                cx.toast("Không nhận được kết quả. Kiểm tra trạng thái trước khi thử lại.");
                cx.request_repaint_after(POLL);
            }
        }
    }

    // ---- duplicates --------------------------------------------------------------------------------------------------

    fn dups_scan(&mut self, cx: &mut PageCx) {
        if self.dups["phase"] == "scanning" || !self.ready() {
            return;
        }
        let r = call(cx, "cleaner_dups_scan", &[self.saved.json()]);
        if r["ok"] == true || r["error"] == "đang chạy" {
            let d = call(cx, "cleaner_dups_status", &[]);
            self.apply_dups(d);
            self.last_dups_poll = Some(Instant::now());
            cx.request_repaint_after(POLL);
        } else {
            cx.toast(r["error"].as_str().unwrap_or("Không tìm được file trùng.").to_owned());
        }
    }

    fn dups_status_text(&self) -> String {
        let s = &self.dups;
        if s.is_null() {
            return "Chưa quét".into();
        }
        let errs: Vec<String> = strings(&s["errors"]).into_iter().filter(|e| !e.is_empty()).collect();
        let cut = s["truncated"] == true || !errs.is_empty();
        let phase = s["phase"].as_str().unwrap_or("");
        let mut t = match phase {
            "scanning" => "Đang tìm…",
            "done" if cut => "⚠ Bị cắt hoặc chưa đầy đủ",
            "done" => "Xong",
            _ => "Chưa quét",
        }
        .to_owned();
        if phase != "idle" {
            t += &format!(" · đã quét {} file · bỏ qua {} · hash {} · {} ms", u(s, "scanned"), u(s, "skipped"), fmt_size(u(s, "bytes_hashed")), u(s, "elapsed_ms"));
        }
        if u(s, "total_groups") > u(s, "shown_groups") {
            t += &format!(" · Chỉ hiện {}/{} nhóm lớn nhất.", u(s, "shown_groups"), u(s, "total_groups"));
        }
        if !errs.is_empty() {
            t += &format!(" · lỗi: {}", errs.join("; "));
        }
        t
    }

    fn dups_ui(&mut self, ui: &mut Ui, cx: &mut PageCx) {
        ui.label("File trùng · chỉ phát hiện, không xoá.");
        let root_drive = self.saved.roots.iter().any(|p| {
            let b = p.as_bytes();
            b.len() == 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\'
        });
        if root_drive {
            wrapped(ui, "⚠ Quét gốc ổ có thể chậm và kết quả có thể bị cắt.", theme::WARN);
        }
        let scanning = self.dups["phase"] == "scanning";
        let mut go = false;
        ui.horizontal_wrapped(|ui| {
            go = button(ui, cx, !scanning && self.ready(), true, if scanning { "Đang tìm…" } else { "Tìm file trùng" });
            wrapped(ui, self.dups_status_text(), theme::FG);
        });
        let scope = strings(&self.dups["scope"]);
        if !scope.is_empty() {
            wrapped(ui, format!("Phạm vi đã quét: {}", scope.join(" · ")), theme::DIM);
        }
        if self.dup_rows.is_empty() && self.dups["phase"] == "done" {
            ui.label("Không tìm thấy file trùng.");
        }
        let accent = cx.theme.accent;
        egui::ScrollArea::vertical().id_salt("dups_rows").max_height(20.0 * 14.0).auto_shrink([false, true]).show_rows(ui, 20.0, self.dup_rows.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (head, text) in &self.dup_rows[range] {
                if *head {
                    ui.add(egui::Label::new(RichText::new(text).strong().color(accent)).truncate());
                } else {
                    ui.add(egui::Label::new(RichText::new(format!("    {text}")).color(theme::DIM)).truncate()).on_hover_text(text.clone());
                }
            }
        });
        if go {
            self.act(cx, Act::DupsScan);
        }
    }
}

#[cfg(test)]
#[path = "cleaner_tests.rs"]
mod cleaner_tests;
