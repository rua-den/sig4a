//! Disk size analysis tab of "Dọn ổ" (`#clean-tree` of ui.html): a read-only size tree with lazily loaded children
//! (`cleaner_tree_children`), plus recycling of up to 20 folders chosen from the tree through the same two-step
//! review ticket (`cleaner_tree_review` -> `cleaner_tree_delete`). The expanded tree is a flat `Vec<TRow>` drawn with
//! `ScrollArea::show_rows`, so a tree with many thousands of expanded rows stays cheap.

use super::cleaner::{bar, button, call, fmt_size, outcomes_ui, put_text, strings, u, POLL};
use super::PageCx;
use crate::native::theme;
use egui::{Rect, RichText, Sense, Ui, Vec2};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

const ROW_H: f32 = 22.0;
const INDENT: f32 = 16.0;
const TREE_POLL: Duration = Duration::from_millis(400);
const MAX_PICK: usize = 20;

#[derive(Clone, Debug)]
struct TRow {
    id: Option<u64>,
    kind: String,
    name: String,
    size: u64,
    pct: f64,
    files: u64,
    has_children: bool,
    depth: usize,
    expanded: bool,
    /// `… và N mục nhỏ hơn` placeholder: (hidden count, hidden bytes).
    more: Option<(u64, u64)>,
}

struct TReview {
    ids: Vec<u64>,
    ticket: String,
    count: u64,
    bytes: u64,
    items: Vec<(String, u64)>,
}

enum TAct {
    Toggle(usize),
    Pick(u64, u64, String, bool),
    Open(u64),
}

#[derive(Default)]
pub struct DiskView {
    roots_text: String,
    status: Value,
    phase: String,
    rows: Vec<TRow>,
    sel: BTreeMap<u64, (u64, String)>,
    review: Option<TReview>,
    seq: Option<u64>,
    deleting: bool,
    big: Vec<(String, u64)>,
    last_poll: Option<Instant>,
}

impl DiskView {
    fn busy(&self) -> bool {
        self.deleting || self.phase != "done"
    }

    fn sel_ids(&self) -> Vec<u64> {
        self.sel.keys().copied().collect()
    }

    pub fn cancel_review(&mut self, cx: &mut PageCx) {
        if let Some(r) = self.review.take() {
            if !r.ticket.is_empty() {
                call(cx, "cleaner_tree_cancel_review", &[json!(r.ticket)]);
            }
        }
    }

    /// Entering the page: pick up a scan that is running or finished (`tab('clean')` of ui.html).
    pub fn on_enter(&mut self, cx: &mut PageCx) {
        let s = call(cx, "cleaner_tree_status", &[]);
        if s["phase"].is_string() && s["phase"] != "idle" {
            if s["phase"] == "done" && self.rows.is_empty() {
                self.phase = "scanning".into(); // makes the scanning -> done transition load the roots
            }
            self.apply(cx, s);
        }
    }

    pub fn poll(&mut self, cx: &mut PageCx) {
        if self.phase == "scanning" || self.deleting {
            cx.request_repaint_after(TREE_POLL);
            if self.last_poll.is_none_or(|t| t.elapsed() >= TREE_POLL) {
                self.last_poll = Some(Instant::now());
                let s = call(cx, "cleaner_tree_status", &[]);
                self.apply(cx, s);
            }
        }
    }

    fn rows_from(res: &Value, depth: usize) -> Vec<TRow> {
        let mut out: Vec<TRow> = res["rows"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|r| TRow {
                        id: r["id"].as_u64(),
                        kind: r["kind"].as_str().unwrap_or("dir").into(),
                        name: r["name"].as_str().unwrap_or("").into(),
                        size: u(r, "size"),
                        pct: r["pct"].as_f64().unwrap_or(0.0),
                        files: u(r, "files"),
                        has_children: r["has_children"] == true,
                        depth,
                        expanded: false,
                        more: None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        if u(res, "hidden") > 0 {
            out.push(TRow {
                id: None,
                kind: "more".into(),
                name: format!("… và {} mục nhỏ hơn", u(res, "hidden")),
                size: u(res, "hidden_bytes"),
                pct: 0.0,
                files: 0,
                has_children: false,
                depth,
                expanded: false,
                more: Some((u(res, "hidden"), u(res, "hidden_bytes"))),
            });
        }
        out
    }

    fn load_roots(&mut self, cx: &mut PageCx) {
        let res = call(cx, "cleaner_tree_children", &[Value::Null]);
        if res["ok"] == true {
            self.rows = Self::rows_from(&res, 0);
        }
    }

    fn set_big(&mut self, s: &Value) {
        self.big = s["top_files"].as_array().map(|a| a.iter().map(|f| (f["path"].as_str().unwrap_or("").to_owned(), u(f, "size"))).collect()).unwrap_or_default();
    }

    /// `applyTree`.
    fn apply(&mut self, cx: &mut PageCx, s: Value) {
        if s.is_null() {
            return;
        }
        let was_deleting = self.deleting;
        self.deleting = s["deleting"] == true;
        let seq = s["seq"].as_u64();
        if self.seq.is_some() && seq != self.seq {
            self.sel.clear();
            self.cancel_review(cx);
        }
        self.seq = seq;
        if was_deleting && !self.deleting {
            self.load_roots(cx);
            self.set_big(&s);
        }
        let prev = std::mem::replace(&mut self.phase, s["phase"].as_str().unwrap_or("").to_owned());
        if prev == "scanning" && self.phase == "done" {
            self.load_roots(cx);
            self.set_big(&s);
        }
        self.status = s;
    }

    fn status_text(&self) -> String {
        let s = &self.status;
        if s.is_null() {
            return "Chưa quét".into();
        }
        let sec = format!("{:.1}", u(s, "elapsed_ms") as f64 / 1000.0);
        if self.phase == "scanning" {
            return format!("Đang quét… {} thư mục · {} file · {} · {}s", u(s, "dirs"), u(s, "files"), fmt_size(u(s, "bytes")), sec);
        }
        if self.phase != "done" {
            return "Chưa quét".into();
        }
        let head = if s["cancelled"] == true {
            "⚠ Đã dừng, kết quả chưa đầy đủ"
        } else if s["truncated"] == true {
            "⚠ Quá nhiều thư mục, kết quả chưa đầy đủ"
        } else {
            "Xong"
        };
        let errs: Vec<String> = strings(&s["errors"]).into_iter().filter(|e| !e.is_empty()).collect();
        let mut t = format!("{head} · tổng {} · {} thư mục · {} file · bỏ qua {} · {sec}s", fmt_size(u(s, "total")), u(s, "dirs"), u(s, "files"), u(s, "skipped"));
        if !errs.is_empty() {
            t += &format!(" · lỗi: {}", errs.iter().take(3).cloned().collect::<Vec<_>>().join("; "));
            if errs.len() > 3 {
                t += &format!(" (+{})", errs.len() - 3);
            }
        }
        t
    }

    // ---- UI ---------------------------------------------------------------------------------------------------------

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PageCx) {
        ui.add(egui::Label::new("Phân tích dung lượng. Kích thước là dung lượng file (như cột Size của Explorer); junction và symlink không được đi theo. Có thể chọn thư mục con để đưa vào Thùng rác; thư mục hệ thống, thư mục của SIG4A và các thư mục chính trong hồ sơ người dùng bị chặn.").wrap());
        ui.label("Thư mục cần phân tích (mỗi dòng một đường dẫn, ví dụ C:\\ hoặc D:\\)");
        ui.add(egui::TextEdit::multiline(&mut self.roots_text).desired_rows(2).desired_width(f32::INFINITY).hint_text("Nhập đường dẫn thư mục hoặc ổ"));
        let run = self.phase == "scanning";
        let (mut scan, mut stop) = (false, false);
        ui.horizontal_wrapped(|ui| {
            scan = button(ui, cx, !run && !self.deleting, true, if run { "Đang quét…" } else { "Phân tích" });
            if run {
                stop = button(ui, cx, true, false, "Dừng");
            }
            ui.add(egui::Label::new(self.status_text()).wrap());
        });
        if scan {
            self.scan(cx);
        }
        if stop {
            call(cx, "cleaner_tree_cancel", &[]);
        }
        let mut acts = Vec::new();
        self.tree_ui(ui, &mut acts);
        for a in acts {
            self.apply_act(cx, a);
        }
        let n = self.sel.len();
        let bytes: u64 = self.sel.values().map(|v| v.0).sum();
        let (mut arm, mut clear) = (false, false);
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Đã chọn {n} thư mục · {}", fmt_size(bytes)));
            arm = button(ui, cx, !self.busy() && n > 0 && n <= MAX_PICK, false, "Đưa vào Thùng rác…");
            clear = button(ui, cx, n > 0, false, "Bỏ chọn");
        });
        if arm {
            self.arm(cx);
        }
        if clear {
            self.sel.clear();
            self.cancel_review(cx);
        }
        self.review_ui(ui, cx);
        if self.status["interrupted"] == true {
            ui.add(egui::Label::new(RichText::new("⚠ Lần đưa vào Thùng rác trước bị ngắt. Kiểm tra Thùng rác và phân tích lại.").color(theme::WARN)).wrap());
        }
        if self.deleting {
            ui.label(RichText::new("Đang đưa vào Thùng rác…").strong());
        } else {
            outcomes_ui(ui, self.status["outcomes"].as_array().map(Vec::as_slice).unwrap_or_default(), |ok, bad| {
                format!("Đã đưa vào Thùng rác: {ok} · Lỗi hoặc bị chặn: {bad}")
            });
        }
        if !self.big.is_empty() {
            let big = self.big.clone();
            egui::CollapsingHeader::new("File nặng nhất").show(ui, |ui| {
                for (path, size) in &big {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 18.0), Sense::hover());
                    let sz = Rect::from_min_max(egui::pos2(rect.right() - 80.0, rect.top()), rect.max);
                    put_text(ui, Rect::from_min_max(rect.min, egui::pos2(sz.left() - 6.0, rect.bottom())), path.clone(), theme::FG, false, Some(path));
                    put_text(ui, sz, fmt_size(*size), theme::DIM, true, None);
                }
            });
        }
    }

    fn tree_ui(&mut self, ui: &mut Ui, acts: &mut Vec<TAct>) {
        if self.rows.is_empty() {
            if self.phase == "done" {
                ui.label("Không có dữ liệu.");
            }
            return;
        }
        let busy = self.busy();
        let n = self.rows.len();
        egui::ScrollArea::vertical().id_salt("tree_rows").max_height(ROW_H * 16.0).auto_shrink([false, true]).show_rows(ui, ROW_H, n, |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for idx in range {
                let r = &self.rows[idx];
                let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::hover());
                let y = |x0: f32, x1: f32| Rect::from_min_max(egui::pos2(x0, rect.top()), egui::pos2(x1, rect.bottom()));
                // columns from the right: Mở | file | % | size | bar
                let open_w = if r.kind == "dir" { 44.0 } else { 0.0 };
                let x_open = rect.right() - open_w;
                let x_files = x_open - 64.0;
                let x_pct = x_files - 48.0;
                let x_size = x_pct - 76.0;
                let x_bar = x_size - 104.0;
                if let Some((_, bytes)) = r.more {
                    put_text(ui, y(rect.left() + 42.0 + r.depth as f32 * INDENT, x_bar - 6.0), r.name.clone(), theme::DIM, false, None);
                    put_text(ui, y(x_size, x_pct - 6.0), fmt_size(bytes), theme::DIM, true, None);
                    continue;
                }
                let mut x = rect.left() + r.depth as f32 * INDENT;
                if r.kind == "dir" && r.depth > 0 {
                    let mut on = r.id.is_some_and(|id| self.sel.contains_key(&id));
                    let was = on;
                    let label = format!("Chọn {}", r.name);
                    let resp = ui.put(y(x, x + 22.0), |ui: &mut Ui| ui.add_enabled(!busy, egui::Checkbox::without_text(&mut on)));
                    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, !busy, on, label.clone()));
                    if on != was {
                        if let Some(id) = r.id {
                            acts.push(TAct::Pick(id, r.size, r.name.clone(), on));
                        }
                    }
                }
                x += 22.0;
                if r.has_children {
                    let label = format!("{} {}", if r.expanded { "Thu" } else { "Bung" }, r.name);
                    let resp = ui.put(y(x, x + 20.0), egui::Button::new(if r.expanded { "▾" } else { "▸" }).frame(false));
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone()));
                    if resp.clicked() {
                        acts.push(TAct::Toggle(idx));
                    }
                } else {
                    put_text(ui, y(x, x + 20.0), "·", theme::DIM, false, None);
                }
                x += 22.0;
                put_text(ui, y(x, x_bar - 6.0), r.name.clone(), theme::FG, false, Some(&r.name));
                let color = if r.kind == "files" { theme::WARN } else { ui.visuals().hyperlink_color };
                bar(ui, y(x_bar, x_size - 6.0), (r.pct / 100.0) as f32, color);
                put_text(ui, y(x_size, x_pct - 6.0), fmt_size(r.size), theme::FG, true, Some(&format!("{} B", r.size)));
                put_text(ui, y(x_pct, x_files - 6.0), format!("{:.1}%", r.pct), theme::DIM, true, None);
                put_text(ui, y(x_files, x_open - 6.0), format!("{} file", r.files), theme::DIM, true, None);
                if let (true, Some(id)) = (r.kind == "dir", r.id) {
                    let label = format!("Mở {} trong Explorer", r.name);
                    let resp = ui.put(y(x_open, rect.right()), egui::Button::new("Mở"));
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone()));
                    if resp.clicked() {
                        acts.push(TAct::Open(id));
                    }
                }
            }
        });
    }

    fn apply_act(&mut self, cx: &mut PageCx, act: TAct) {
        match act {
            TAct::Pick(id, size, name, on) => {
                if on {
                    self.sel.insert(id, (size, name));
                } else {
                    self.sel.remove(&id);
                }
                self.cancel_review(cx);
            }
            TAct::Open(id) => {
                let r = call(cx, "cleaner_tree_open", &[json!(id)]);
                if r["ok"] != true {
                    cx.toast(r["error"].as_str().unwrap_or("Không mở được thư mục.").to_owned());
                }
            }
            TAct::Toggle(idx) => {
                let Some(row) = self.rows.get(idx).cloned() else { return };
                if row.expanded {
                    let end = self.rows[idx + 1..].iter().position(|r| r.depth <= row.depth).map_or(self.rows.len(), |p| idx + 1 + p);
                    self.rows.drain(idx + 1..end);
                    self.rows[idx].expanded = false;
                    return;
                }
                let Some(id) = row.id else { return };
                let res = call(cx, "cleaner_tree_children", &[json!(id)]);
                if res["ok"] == true {
                    let kids = Self::rows_from(&res, row.depth + 1);
                    self.rows[idx].expanded = true;
                    self.rows.splice(idx + 1..idx + 1, kids);
                } else {
                    cx.toast(res["error"].as_str().unwrap_or("Không đọc được thư mục.").to_owned());
                }
            }
        }
    }

    fn scan(&mut self, cx: &mut PageCx) {
        let roots: Vec<String> = self.roots_text.split('\n').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect();
        if roots.is_empty() {
            cx.toast("Nhập thư mục cần phân tích.");
            return;
        }
        let r = call(cx, "cleaner_tree_scan", &[json!(roots)]);
        if r["ok"] == true || r["error"] == "đang chạy" {
            self.sel.clear();
            self.cancel_review(cx);
            self.rows.clear();
            self.big.clear();
            self.phase = "scanning".into();
            let s = call(cx, "cleaner_tree_status", &[]);
            self.apply(cx, s);
            self.last_poll = Some(Instant::now());
            cx.request_repaint_after(POLL);
        } else {
            cx.toast(r["error"].as_str().unwrap_or("Không phân tích được.").to_owned());
        }
    }

    /// Step 1: the backend rebuilds the paths from the ids, applies the block list and hands out a ticket.
    fn arm(&mut self, cx: &mut PageCx) {
        if self.busy() || self.sel.is_empty() {
            return;
        }
        self.cancel_review(cx);
        let ids = self.sel_ids();
        if ids.len() > MAX_PICK {
            cx.toast("Chọn tối đa 20 thư mục mỗi lần.");
            return;
        }
        let r = call(cx, "cleaner_tree_review", &[json!(ids)]);
        let ticket = r["ticket"].as_str().unwrap_or("").to_owned();
        if r["ok"] != true || ticket.is_empty() {
            cx.toast(r["error"].as_str().unwrap_or("Không kiểm tra được lựa chọn.").to_owned());
            return;
        }
        let items = r["items"].as_array().map(|a| a.iter().map(|i| (i["path"].as_str().unwrap_or("").to_owned(), u(i, "size"))).collect()).unwrap_or_default();
        self.review = Some(TReview { ids, ticket, count: u(&r, "count"), bytes: u(&r, "bytes"), items });
    }

    /// Step 2: send exactly the reviewed ids + count + bytes; every folder is re-checked right before deletion.
    fn confirm(&mut self, cx: &mut PageCx) {
        let Some(r) = self.review.take() else { return };
        if self.busy() || r.ids != self.sel_ids() {
            call(cx, "cleaner_tree_cancel_review", &[json!(r.ticket)]);
            return;
        }
        match cx.controller.call("cleaner_tree_delete", &[json!(r.ids), json!(r.ticket), json!(r.count), json!(r.bytes)]) {
            Ok(v) if v["ok"] == true => {
                self.sel.clear();
                self.deleting = true;
                let s = call(cx, "cleaner_tree_status", &[]);
                self.apply(cx, s);
                self.last_poll = Some(Instant::now());
                cx.request_repaint_after(TREE_POLL);
            }
            Ok(v) => cx.toast(v["error"].as_str().unwrap_or("Không đưa được vào Thùng rác.").to_owned()),
            Err(_) => {
                cx.toast("Không nhận được kết quả. Kiểm tra Thùng rác trước khi thử lại.");
                cx.request_repaint_after(TREE_POLL);
            }
        }
    }

    fn review_ui(&mut self, ui: &mut Ui, cx: &mut PageCx) {
        let Some(r) = &self.review else { return };
        let summary = format!(
            "{} thư mục · {} ({} B) sẽ được đưa vào Thùng rác. Có thể khôi phục từ Thùng rác. Nếu Windows báo không thể đưa vào Thùng rác, hãy huỷ lời nhắc đó để không xoá vĩnh viễn.",
            r.count,
            fmt_size(r.bytes),
            r.bytes
        );
        let paths: Vec<String> = r.items.iter().map(|(p, s)| format!("{p} · {}", fmt_size(*s))).collect();
        let confirmable = !self.busy();
        let (mut cancel, mut confirm) = (false, false);
        egui::Frame::new().fill(theme::PANEL).stroke(egui::Stroke::new(1.0, theme::LINE)).corner_radius(6.0).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Xác nhận đưa vào Thùng rác").strong());
            ui.add(egui::Label::new(summary).wrap());
            egui::ScrollArea::vertical().id_salt("tree_review_paths").max_height(18.0 * 8.0).auto_shrink([false, true]).show_rows(ui, 18.0, paths.len(), |ui, range| {
                for p in &paths[range] {
                    ui.add(egui::Label::new(format!("• {p}")).truncate()).on_hover_text(p.clone());
                }
            });
            ui.horizontal_wrapped(|ui| {
                cancel = button(ui, cx, true, false, "Huỷ xác nhận");
                confirm = button(ui, cx, confirmable, true, "Xác nhận đưa vào Thùng rác");
            });
        });
        if cancel {
            self.cancel_review(cx);
        }
        if confirm {
            self.confirm(cx);
        }
    }
}
