//! egui_kittest tests of the native shell. No tray, no network, no window: a temp data dir and a headless harness.

use super::theme::{Accent, Theme, ACCENT_KEY};
use super::{Controller, NativeApp, NativeWindow};
use crate::api::Core;
use cu_core::paths::Paths;
use egui::Role;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

fn core_in(dir: &std::path::Path) -> Core {
    Core::new(Paths::with_root(dir), dir.to_path_buf(), dir.join("claude-usage.exe"), false)
}

fn app_in(dir: &std::path::Path) -> NativeApp {
    NativeApp::new(Controller::new(core_in(dir), NativeWindow { hwnd: 0 }))
}

fn harness(app: NativeApp) -> Harness<'static, NativeApp> {
    Harness::builder().with_size(egui::vec2(1000.0, 700.0)).with_context_setup(super::fonts::install).build_ui_state(
        |ui, app: &mut NativeApp| {
            app.theme().apply(ui.ctx());
            app.show(ui);
        },
        app,
    )
}

/// Click a title-bar button and collect the viewport commands sent over the next few frames.
fn click_and_collect(h: &mut Harness<'_, NativeApp>, label: &str) -> Vec<egui::ViewportCommand> {
    h.get_by_label(label).click();
    let mut all = Vec::new();
    for _ in 0..3 {
        h.step();
        if let Some(v) = h.output().viewport_output.get(&egui::ViewportId::ROOT) {
            all.extend(v.commands.iter().cloned());
        }
    }
    all
}

#[test]
fn every_nav_item_opens_its_page() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness(app_in(dir.path()));
    h.run();
    let ids = h.state().page_ids();
    assert!(ids.len() >= 11, "{ids:?}");
    for id in ["overview", "workspace", "terminal", "grammar", "translation", "ocr", "live", "cleaner", "localai", "settings"] {
        assert!(ids.contains(&id), "missing page {id}");
    }
    let titles: Vec<(&'static str, String)> = {
        let app = h.state();
        ids.iter().map(|id| (*id, app.page_title(id))).collect()
    };
    for (id, title) in &titles {
        h.get_by_role_and_label(Role::Tab, title.as_str()).click();
        h.run();
        assert_eq!(h.state().current_id(), *id, "clicking {title}");
        // The page body shows its own heading (a plain label) next to the nav row.
        let labels = h.query_all_by_label(title.as_str()).count();
        assert!(labels >= 2, "page {title} did not render a heading ({labels} matches)");
        if *id != "overview" {
            h.get_by_label("Đang phát triển");
        } else {
            h.get_by_label("QUOTA ƯU TIÊN");
        }
    }
}

#[test]
fn overview_tiles_navigate() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness(app_in(dir.path()));
    h.run();
    assert_eq!(h.state().current_id(), "overview");
    h.get_by_role_and_label(Role::Button, "OCR").click();
    h.run();
    assert_eq!(h.state().current_id(), "ocr");
}

#[test]
fn overview_shows_quota_from_cache() {
    let dir = tempfile::tempdir().unwrap();
    let now = cu_core::cache::now_ts();
    let cache = serde_json::json!({"ts": now, "profiles": {"demo": {"five": 42.0, "week": 97.0, "fetched_at": now}}});
    std::fs::write(dir.path().join("usage_cache.json"), cache.to_string()).unwrap();
    let mut h = harness(app_in(dir.path()));
    h.run();
    h.get_by_label("demo");
    h.get_by_label("42%");
    h.get_by_label("97%");
}

#[test]
fn accent_switching_changes_theme_and_is_persisted() {
    assert_eq!(Accent::from_key(None), Accent::Orange);
    assert_eq!(Accent::from_key(Some("nope")), Accent::Orange);
    for a in Accent::ALL {
        assert_eq!(Accent::from_key(Some(a.key())), a);
    }
    // ui.html accent table
    assert_eq!(Theme::new(Accent::Orange).accent, egui::Color32::from_rgb(0xfa, 0xb2, 0x83));
    assert_eq!(Theme::new(Accent::Blue).accent, egui::Color32::from_rgb(0x8b, 0xb8, 0xff));
    assert_eq!(Theme::new(Accent::Purple).accent, egui::Color32::from_rgb(0xc7, 0xa0, 0xff));

    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = app_in(dir.path());
    assert_eq!(app.theme().accent_kind, Accent::Orange);
    for a in [Accent::Blue, Accent::Purple, Accent::Orange] {
        app.set_accent(&ctx, a);
        let v = ctx.style_of(egui::Theme::Dark).visuals.clone();
        let t = Theme::new(a);
        assert_eq!(v.hyperlink_color, t.accent);
        assert_eq!(v.selection.bg_fill, t.sel);
        assert_eq!(v.widgets.hovered.fg_stroke.color, t.accent);
        // shared config key with the WebView UI, so a restart (or the other UI) sees it
        let saved = std::fs::read_to_string(dir.path().join("config.json")).unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&saved).unwrap()[ACCENT_KEY], a.key());
        assert_eq!(app_in(dir.path()).theme().accent_kind, a);
    }
}

#[test]
fn close_button_exits_or_hides() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness(app_in(dir.path()));
    h.run();
    let cmds = click_and_collect(&mut h, "Đóng");
    assert!(cmds.iter().any(|c| matches!(c, egui::ViewportCommand::Close)), "{cmds:?}");

    let mut app = app_in(dir.path());
    app.hide_on_close = true;
    let mut h = harness(app);
    h.run();
    let cmds = click_and_collect(&mut h, "Đóng");
    assert!(cmds.iter().any(|c| matches!(c, egui::ViewportCommand::Visible(false))), "{cmds:?}");
    assert!(!cmds.iter().any(|c| matches!(c, egui::ViewportCommand::Close)));
}

#[test]
fn text_edit_accepts_vietnamese_text_and_ime_commit() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_in(dir.path());
    assert!(app.select("grammar"));
    let mut h = harness(app);
    h.run();
    let edit = h.get_by_role(Role::MultilineTextInput);
    edit.focus();
    h.run();
    h.event(egui::Event::Ime(egui::ImeEvent::Preedit { text: "viêt".into(), active_range_chars: None }));
    h.event(egui::Event::Ime(egui::ImeEvent::Commit("việt".into())));
    h.run();
    h.get_by_role(Role::MultilineTextInput);
    assert_eq!(h.get_by_role(Role::MultilineTextInput).value().as_deref(), Some("việt"));
}
