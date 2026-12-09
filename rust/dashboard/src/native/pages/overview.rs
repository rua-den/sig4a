//! Tổng quan (read-only): "QUOTA ƯU TIÊN" cards from the same `state()` the WebView overview renders
//! (`usageRows`/`quotaCard` in ui.html), plus the shortcut tiles that navigate to the other pages.

use super::{Page, PageCx};
use crate::native::theme::{self, Theme};
use egui::{Color32, FontId, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};
use egui_phosphor::regular as ph;
use serde_json::{Map, Value};

// ---------------------------------------------------------------------------------------------------------------
// Data: port of `usageRows` (ui.html)

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Attention {
    Blocking,
    Login,
    Threshold,
    Stale,
    Error,
    Near,
    Refreshing,
    Normal,
    Waiting,
}

impl Attention {
    /// `ATTENTION` rank table of ui.html (stale and error share rank 3).
    fn rank(self) -> u8 {
        match self {
            Attention::Blocking => 0,
            Attention::Login => 1,
            Attention::Threshold => 2,
            Attention::Stale | Attention::Error => 3,
            Attention::Near => 4,
            Attention::Refreshing => 5,
            Attention::Normal => 6,
            Attention::Waiting => 7,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Attention::Blocking => "Hook đang chặn",
            Attention::Login => "Cần đăng nhập",
            Attention::Threshold => "Chạm ngưỡng",
            Attention::Stale => "Dữ liệu cũ",
            Attention::Error => "Lỗi cập nhật",
            Attention::Near => "Gần ngưỡng",
            Attention::Refreshing => "Đang cập nhật",
            Attention::Normal => "Bình thường",
            Attention::Waiting => "Chờ dữ liệu",
        }
    }

    fn color(self, theme: &Theme) -> Color32 {
        match self {
            Attention::Blocking | Attention::Login | Attention::Threshold | Attention::Error => theme::BAD,
            Attention::Stale | Attention::Near => theme::WARN,
            Attention::Normal => theme::OK,
            Attention::Refreshing => theme.accent,
            Attention::Waiting => theme::DIM,
        }
    }
}

#[derive(Clone, Debug)]
pub struct UsageRow {
    pub name: String,
    pub five: Option<f64>,
    pub week: Option<f64>,
    pub five_reset: Option<String>,
    pub week_reset: Option<String>,
    pub max: Option<f64>,
    pub hook: String,
    pub attention: Attention,
    pub warn: f64,
    pub block: f64,
    pub refreshing: bool,
    pub stale: bool,
    pub login: bool,
}

fn finite(v: Option<&Value>) -> Option<f64> {
    v.and_then(Value::as_f64).filter(|n| n.is_finite())
}

fn hook_label(kind: &str) -> &'static str {
    match kind {
        "blocking" => "Hook sẽ chặn theo cache",
        "ready" => "Hook dùng được · không chặn",
        "policy_off" => "Hook: cache đang tắt chặn",
        "cache_unusable" => "Hook: cache chưa có hoặc đã hết hiệu lực",
        "missing" => "Chưa cài hook",
        "unreadable" => "Không đọc được cấu hình hook",
        "disabled" => "Hook đã tắt trong profile",
        "unusable" => "Hook cũ hoặc không xác minh được",
        _ => "Chưa xác minh hook",
    }
}

/// `usageRows(cache, cfg, hooks, now)`: one row per profile, most urgent first.
pub fn usage_rows(cache: &Value, cfg: &Map<String, Value>, hooks: &Value, now: f64) -> Vec<UsageRow> {
    let warn = finite(cache.get("warn_pct")).or_else(|| finite(cfg.get("warn_pct"))).unwrap_or(80.0);
    let block = finite(cache.get("block_pct")).or_else(|| finite(cfg.get("block_pct"))).unwrap_or(95.0);
    let interval = finite(cfg.get("interval_sec")).filter(|n| *n != 0.0).unwrap_or(180.0);
    let stale_after = interval.max(90.0) * 2.0 + 30.0;
    let busy: Vec<&str> = cache.get("busy").and_then(Value::as_array).map_or(vec![], |a| a.iter().filter_map(Value::as_str).collect());
    let mut rows: Vec<UsageRow> = cache
        .get("profiles")
        .and_then(Value::as_object)
        .map(|profiles| {
            profiles
                .iter()
                .map(|(name, p)| {
                    let hook = hooks.get(name).and_then(Value::as_str).unwrap_or("unknown").to_owned();
                    let (five, week) = (finite(p.get("five")), finite(p.get("week")));
                    let max = match (five, week) {
                        (Some(a), Some(b)) => Some(a.max(b)),
                        (a, b) => a.or(b),
                    };
                    let fetched = finite(p.get("fetched_at"));
                    let seen = fetched.is_some_and(|t| t > 0.0);
                    let err = p.get("err").and_then(Value::as_str).unwrap_or("");
                    let low = err.to_lowercase();
                    let login = p.get("status").and_then(Value::as_f64) == Some(401.0)
                        || ["credentials", "/login", "đăng nhập", "token hết hạn"].iter().any(|k| low.contains(k));
                    let refreshing = busy.contains(&name.as_str());
                    let has = max.is_some();
                    let stale = has && (!err.is_empty() || !seen || now - fetched.unwrap_or(0.0) > stale_after);
                    let m = max.unwrap_or(f64::NEG_INFINITY);
                    let attention = if hook == "blocking" {
                        Attention::Blocking
                    } else if login {
                        Attention::Login
                    } else if !stale && m >= block {
                        Attention::Threshold
                    } else if stale {
                        Attention::Stale
                    } else if !err.is_empty() {
                        Attention::Error
                    } else if m >= warn {
                        Attention::Near
                    } else if refreshing {
                        Attention::Refreshing
                    } else if has {
                        Attention::Normal
                    } else {
                        Attention::Waiting
                    };
                    UsageRow {
                        name: name.clone(),
                        five,
                        week,
                        five_reset: p.get("five_reset").and_then(Value::as_str).map(str::to_owned),
                        week_reset: p.get("week_reset").and_then(Value::as_str).map(str::to_owned),
                        max,
                        hook,
                        attention,
                        warn,
                        block,
                        refreshing,
                        stale,
                        login,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    rows.sort_by(|a, b| {
        a.attention
            .rank()
            .cmp(&b.attention.rank())
            .then_with(|| b.max.unwrap_or(f64::NEG_INFINITY).total_cmp(&a.max.unwrap_or(f64::NEG_INFINITY)))
            .then_with(|| a.name.cmp(&b.name))
    });
    rows
}

/// `reset(iso)` of ui.html: time left until the quota window resets.
pub fn reset_text(iso: Option<&str>, now: f64) -> String {
    let Some(ts) = iso.filter(|s| !s.is_empty()).and_then(cu_core::iso::iso_ts) else { return "—".into() };
    let secs = ts - now;
    if secs <= 0.0 {
        return "đến giờ".into();
    }
    let mut minutes = (secs / 60.0).floor() as i64;
    let mut hours = minutes / 60;
    minutes %= 60;
    let days = hours / 24;
    hours %= 24;
    if days > 0 { format!("{days}d{hours}h") } else { format!("{hours}h{minutes:02}m") }
}

fn now_secs() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

// ---------------------------------------------------------------------------------------------------------------
// UI

const CARD_MIN: f32 = 290.0;
const TILE_MIN: f32 = 210.0;
const GAP: f32 = 10.0;

/// (page id, title, hotkey key in `state().shortcuts`, description)
const TILES: &[(&str, &str, Option<&str>, &str)] = &[
    ("grammar", "Grammar", Some("grammar"), "Kiểm tra ngữ pháp tiếng Anh, chỉnh sửa và sao chép kết quả."),
    ("translation", "Translation", Some("translation"), "Dịch nhanh, mặc định sang tiếng Việt; có thể chọn English."),
    ("ocr", "OCR", Some("ocr"), "Dán ảnh để nhận chữ. Dùng Win+Shift+S để chụp vùng màn hình."),
    ("usage", "Claude Usage", None, "Theo dõi quota, tài khoản và thông báo hiện có."),
    ("cleaner", "Dọn ổ", None, "Quét artefact và file trùng, với xác nhận trước khi xoá."),
    ("settings", "Cài đặt", None, "Điều chỉnh refresh, widget và hook."),
    ("localai", "Local AI", None, "Kiểm tra cấu hình model cục bộ trong Cài đặt."),
    ("workspace", "Workspace", None, "Các solution/repo và thư mục làm việc (đang phát triển)."),
    ("terminal", "Terminal", None, "Lưới terminal nhúng trong Tool Box (đang phát triển)."),
];

fn columns_for(width: f32, min: f32) -> usize {
    (((width + GAP) / (min + GAP)).floor() as usize).max(1)
}

fn section(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.label(RichText::new(label).small().color(theme::DIM));
    egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::LINE))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

/// One row of `ui.available_width()` with `left` at the start and `right` at the end. Uses real labels placed
/// with `ui.put` (accessible, testable) instead of a nested right-to-left layout, which can grab more than its row.
fn split_row(ui: &mut egui::Ui, left: (&str, FontId, Color32), right: Option<(&str, FontId, Color32, Option<Color32>)>) {
    let measure = |text: &str, font: &FontId| ui.painter().layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE).size() + Vec2::new(1.0, 0.0);
    let ls = measure(left.0, &left.1);
    let rs = right.as_ref().map_or(Vec2::ZERO, |r| measure(r.0, &r.1));
    let h = ls.y.max(rs.y) + 2.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
    let lrect = Rect::from_min_size(egui::pos2(rect.left(), rect.center().y - ls.y / 2.0), ls);
    ui.put(lrect, egui::Label::new(RichText::new(left.0).font(left.1).color(left.2)).selectable(false));
    if let Some((text, font, color, bg)) = right {
        let rrect = Rect::from_min_size(egui::pos2(rect.right() - rs.x, rect.center().y - rs.y / 2.0), rs);
        if let Some(bg) = bg {
            ui.painter().rect_filled(rrect.expand2(Vec2::new(4.0, 1.0)), 3.0, bg);
        }
        ui.put(rrect, egui::Label::new(RichText::new(text).font(font).color(color)).selectable(false));
    }
}

/// A fixed-width, top-down cell inside a horizontal row.
fn cell<R>(ui: &mut egui::Ui, w: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.allocate_ui_with_layout(Vec2::new(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.set_width(w);
        add(ui)
    })
    .inner
}

fn meter(ui: &mut egui::Ui, label: &str, pct: Option<f64>, reset_iso: Option<&str>, row: &UsageRow, now: f64) {
    let (tone, band) = match pct {
        None => (theme::DIM, "Chưa có số"),
        Some(p) if p >= row.block => (theme::BAD, "Chạm ngưỡng"),
        Some(p) if p >= row.warn => (theme::WARN, "Gần ngưỡng"),
        Some(_) => (theme::OK, "Trong hạn"),
    };
    ui.vertical(|ui| {
        ui.set_width(ui.available_width());
        let value = pct.map_or("—".to_owned(), |p| format!("{}%", p.round() as i64));
        split_row(ui, (label, FontId::proportional(11.0), theme::DIM), Some((&value, FontId::proportional(15.0), tone, None)));
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), Sense::hover());
        ui.painter().rect_filled(rect, 5.0, theme::TRACK);
        if let Some(p) = pct {
            let w = rect.width() * (p.clamp(0.0, 100.0) as f32 / 100.0);
            if w > 0.0 {
                ui.painter().rect_filled(Rect::from_min_size(rect.min, Vec2::new(w, rect.height())), 5.0, tone);
            }
        }
        ui.label(RichText::new(band).size(10.0).color(tone));
        ui.label(RichText::new(format!("Reset {}", reset_text(reset_iso, now))).size(10.0).color(theme::DIM));
    });
}

fn quota_card(ui: &mut egui::Ui, row: &UsageRow, theme: &Theme, now: f64) {
    egui::Frame::new()
        .fill(theme::BG)
        .stroke(Stroke::new(1.0, theme::LINE))
        .corner_radius(7.0)
        .inner_margin(9.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let c = row.attention.color(theme);
            split_row(
                ui,
                (&row.name, FontId::proportional(13.5), theme::FG),
                Some((row.attention.label(), FontId::proportional(10.0), c, Some(c.lerp_to_gamma(theme::BG, 0.87)))),
            );
            ui.add_space(4.0);
            let half = ((ui.available_width() - 12.0) / 2.0).max(1.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for (label, pct, reset) in [("5 giờ", row.five, &row.five_reset), ("7 ngày", row.week, &row.week_reset)] {
                    cell(ui, half, |ui| meter(ui, label, pct, reset.as_deref(), row, now));
                }
            });
            ui.separator();
            let hook_color = if row.hook == "blocking" { theme::BAD } else { theme::DIM };
            ui.label(RichText::new(hook_label(&row.hook)).size(10.0).color(hook_color));
            let extra: Vec<&str> = [
                (row.login && row.attention != Attention::Login).then_some("Cần đăng nhập"),
                (row.stale && row.attention != Attention::Stale).then_some("Dữ liệu cũ"),
                (row.refreshing && row.attention != Attention::Refreshing).then_some("Đang cập nhật"),
            ]
            .into_iter()
            .flatten()
            .collect();
            if !extra.is_empty() {
                ui.label(RichText::new(extra.join(" · ")).size(10.0).color(theme::DIM));
            }
        });
}

fn tile(ui: &mut egui::Ui, width: f32, theme: &Theme, title: &str, hotkey: &str, desc: &str) -> egui::Response {
    let pad = Vec2::new(12.0, 9.0);
    let inner = width - pad.x * 2.0;
    let p = ui.painter();
    let head = p.layout_no_wrap(title.to_owned(), FontId::proportional(13.0), theme::FG);
    let key = (!hotkey.is_empty()).then(|| p.layout_no_wrap(hotkey.to_owned(), FontId::proportional(11.0), theme.accent));
    let body = p.layout(desc.to_owned(), FontId::proportional(11.0), theme::DIM, inner);
    let height = pad.y * 2.0 + head.size().y + 3.0 + body.size().y;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height.max(70.0)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    let hover = resp.hovered();
    let p = ui.painter();
    p.rect_filled(rect, 7.0, if hover { theme.sel } else { theme::PANEL });
    p.rect_stroke(rect, 7.0, Stroke::new(1.0, if hover { theme.accent } else { theme::LINE }), StrokeKind::Inside);
    let origin = rect.min + pad;
    let head_w = head.size().x;
    p.galley(origin, head, theme::FG);
    if let Some(key) = key {
        p.galley(egui::pos2(origin.x + head_w + 8.0, origin.y + 1.0), key, theme.accent);
    }
    p.galley(egui::pos2(origin.x, origin.y + 13.0 + 3.0 + 6.0), body, theme::DIM);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[derive(Default)]
pub struct Overview;

impl Page for Overview {
    fn id(&self) -> &'static str {
        "overview"
    }

    fn title(&self) -> &str {
        "Tổng quan"
    }

    fn icon(&self) -> &'static str {
        ph::SQUARES_FOUR
    }

    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PageCx) {
        let state = cx.state();
        let theme = *cx.theme;
        let now = now_secs();
        ui.heading(RichText::new("Tổng quan").color(theme::FG));
        ui.add_space(8.0);

        section(ui, "QUOTA ƯU TIÊN", |ui| {
            let cache = &state["cache"];
            if cache.is_null() || !cache.is_object() {
                ui.label(RichText::new("Đang chờ lần tải quota đầu tiên…").color(theme::DIM));
                return;
            }
            let empty = Map::new();
            let cfg = state["cfg"].as_object().unwrap_or(&empty);
            let rows = usage_rows(cache, cfg, &state["usage_hooks"], now);
            if rows.is_empty() {
                ui.label(RichText::new("Chưa có tài khoản Claude Usage.").color(theme::DIM));
                return;
            }
            let avail = ui.available_width();
            let cols = columns_for(avail, CARD_MIN);
            let w = (avail - GAP * (cols as f32 - 1.0)) / cols as f32;
            for chunk in rows.chunks(cols) {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    for row in chunk {
                        cell(ui, w, |ui| quota_card(ui, row, &theme, now));
                    }
                });
            }
        });
        ui.add_space(14.0);

        section(ui, "KANE'S TOOL BOX", |ui| {
            let avail = ui.available_width();
            let cols = columns_for(avail, TILE_MIN);
            let w = (avail - GAP * (cols as f32 - 1.0)) / cols as f32;
            for chunk in TILES.chunks(cols) {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    for (id, title, key, desc) in chunk {
                        let hotkey = key.and_then(|k| state["shortcuts"][k].as_str()).unwrap_or("");
                        if tile(ui, w, &theme, title, hotkey, desc).clicked() {
                            cx.navigate(id);
                        }
                    }
                });
            }
        });

        // Keep "reset in ..." and the snapshot fresh while this page is visible.
        cx.request_repaint_after(std::time::Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cfg() -> Map<String, Value> {
        json!({"warn_pct": 80, "block_pct": 95, "interval_sec": 180}).as_object().unwrap().clone()
    }

    #[test]
    fn rows_sort_by_attention_then_usage_and_follow_ui_html_rules() {
        let now = 10_000.0;
        let cache = json!({"profiles": {
            "ok":   {"five": 10, "week": 20, "fetched_at": now - 5.0},
            "near": {"five": 85, "week": 20, "fetched_at": now - 5.0},
            "full": {"five": 96, "week": 20, "fetched_at": now - 5.0},
            "old":  {"five": 10, "week": 20, "fetched_at": now - 5000.0},
            "auth": {"status": 401, "err": "x"},
            "none": {},
            "busy": {"five": 1, "fetched_at": now - 1.0},
        }, "busy": ["busy"]});
        let hooks = json!({"ok": "blocking"});
        let rows = usage_rows(&cache, &cfg(), &hooks, now);
        let got: Vec<(&str, Attention)> = rows.iter().map(|r| (r.name.as_str(), r.attention)).collect();
        assert_eq!(
            got,
            vec![
                ("ok", Attention::Blocking),
                ("auth", Attention::Login),
                ("full", Attention::Threshold),
                ("old", Attention::Stale),
                ("near", Attention::Near),
                ("busy", Attention::Refreshing),
                ("none", Attention::Waiting),
            ]
        );
    }

    #[test]
    fn reset_text_formats_like_the_webview() {
        assert_eq!(reset_text(None, 0.0), "—");
        assert_eq!(reset_text(Some("garbage"), 0.0), "—");
        assert_eq!(reset_text(Some("2026-01-01T00:00:00+00:00"), 1_800_000_000.0), "đến giờ");
        let t0 = cu_core::iso::iso_ts("2026-01-01T03:05:00+00:00").unwrap();
        assert_eq!(reset_text(Some("2026-01-01T03:05:00+00:00"), t0 - 3.0 * 3600.0 - 5.0 * 60.0), "3h05m");
        assert_eq!(reset_text(Some("2026-01-01T03:05:00+00:00"), t0 - 2.0 * 86400.0 - 3600.0), "2d1h");
    }
}
