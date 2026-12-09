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

pub(crate) fn app_in(dir: &std::path::Path) -> NativeApp {
    NativeApp::new(Controller::new(core_in(dir), NativeWindow { hwnd: 0 }))
}

pub(crate) fn harness(app: NativeApp) -> Harness<'static, NativeApp> {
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
        assert!(labels >= 2 || matches!(*id, "workspace" | "terminal" | "live" | "cleaner" | "grammar" | "translation" | "ocr" | "localai" | "settings"), "page {title} did not render a heading ({labels} matches)");
        if matches!(*id, "workspace" | "terminal" | "live" | "cleaner" | "grammar" | "translation" | "ocr" | "localai" | "settings") {
            continue; // real pages, covered by their own tests
        }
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
    // Grammar page: the first multi-line box is the input, the second the result.
    let edit = h.get_all_by_role(Role::MultilineTextInput).next().unwrap();
    edit.focus();
    h.run();
    h.event(egui::Event::Ime(egui::ImeEvent::Preedit { text: "viêt".into(), active_range_chars: None }));
    h.event(egui::Event::Ime(egui::ImeEvent::Commit("việt".into())));
    h.run();
    assert_eq!(h.get_all_by_role(Role::MultilineTextInput).next().unwrap().value().as_deref(), Some("việt"));
}

// ---- Workspace and Terminal pages ----

use super::term_state::{self as ts, TermState};
use super::workspace_data as wd;
use cu_term::{DetectedShell, ShellKind};
use cu_workspace::{Command, Project, ProjectKind, Repo};
use egui_phosphor::regular as ph;

fn cmd_shell() -> DetectedShell {
    DetectedShell { kind: ShellKind::Cmd, program: std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".into()) }
}

fn synthetic_repo(root: &std::path::Path, name: &str, worktree_of: Option<&std::path::Path>) -> Repo {
    let path = root.join(name);
    std::fs::create_dir_all(&path).unwrap();
    let cmd = |id: &str, label: &str, primary: bool| Command {
        id: id.into(),
        label: label.into(),
        program: "cmd".into(),
        args: vec!["/c".into(), "echo".into(), "hi".into()],
        cwd: path.clone(),
        env: vec![],
        primary,
    };
    Repo {
        path: path.clone(),
        name: name.into(),
        branch: Some("main".into()),
        worktree_of: worktree_of.map(|p| p.to_path_buf()),
        projects: vec![
            Project {
                kind: ProjectKind::Dotnet,
                name: format!("{name}.Api"),
                path: path.clone(),
                commands: vec![cmd(&format!("{name}|run"), "dotnet run", true), cmd(&format!("{name}|watch"), "dotnet watch", false)],
                notes: None,
            },
            Project {
                kind: ProjectKind::Python,
                name: format!("{name}-tool"),
                path: path.join("tool"),
                commands: vec![],
                notes: Some("Không đoán được lệnh chạy".into()),
            },
        ],
    }
}

/// App whose Workspace page shows `alpha` (+ one worktree of it) from a synthetic cached scan, with a cmd-only
/// terminal manager whose sessions only ever run `echo hi`.
fn workspace_app(dir: &std::path::Path, profiles: serde_json::Value) -> NativeApp {
    let root = dir.join("src");
    std::fs::create_dir_all(&root).unwrap();
    let alpha = synthetic_repo(&root, "alpha", None);
    let wt = synthetic_repo(&root, "alpha-wt", Some(&alpha.path));
    let scan = wd::RootScan { root: root.display().to_string(), repos: vec![alpha, wt], dirs_seen: 3, entries_seen: 9, truncated: false, scanned_at: 1 };
    assert!(wd::save_cache(dir, &[scan]));
    let cfg = serde_json::json!({ wd::ROOTS_KEY: [root.display().to_string()], "profiles": profiles });
    std::fs::write(dir.join("config.json"), cfg.to_string()).unwrap();
    let mut app = app_in(dir);
    *app.term_mut() = TermState::with_shells(vec![cmd_shell()], cmd_shell());
    app.term_mut().line_override = Some("echo hi".into());
    assert!(app.select("workspace"));
    app
}

#[test]
fn workspace_renders_synthetic_scan_and_start_opens_a_pane() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = harness(workspace_app(dir.path(), serde_json::json!([])));
    h.run();
    h.get_by_label("alpha");
    h.get_by_label("alpha.Api");
    h.get_by_label("alpha-tool");
    h.get_by_label("1 worktree"); // worktree copy is grouped and collapsed
    assert!(h.query_by_label("alpha-wt").is_none());
    let start = format!("{} Start", ph::PLAY);
    assert_eq!(h.query_all_by_label(&start).count(), 1, "only the project with a primary command has Start");
    h.get_by_label(&start).click();
    h.run();
    assert_eq!(h.state().current_id(), "terminal", "Start navigates to the Terminal page");
    let key = "alpha|run";
    assert!(h.state_mut().term_mut().pane_for_key(key).is_some(), "session registered for the command");
    assert_eq!(h.state_mut().term_mut().alive_count(), 1);
    // Back on Workspace the button reflects the running session.
    assert!(h.state_mut().select("workspace"));
    h.run();
    h.get_by_label(&format!("{} Stop", ph::STOP));
    assert!(h.query_by_label(&start).is_none());
    // Closing the window now only hides it (terminals survive).
    assert!(h.state_mut().hides_on_close());
    h.state_mut().term_mut().kill_all();
}

#[test]
fn claude_button_uses_remembered_profile_and_opens_titled_pane() {
    let dir = tempfile::tempdir().unwrap();
    let profiles = serde_json::json!([
        { "name": "main", "path": dir.path().join("p-main").display().to_string() },
        { "name": "work", "path": dir.path().join("p-work").display().to_string() },
    ]);
    let mut h = harness(workspace_app(dir.path(), profiles));
    h.run();
    let claude = format!("{} Claude", ph::SPARKLE);
    // First one-click use: no remembered profile, so the first one.
    h.get_by_label_contains(&claude).click();
    h.run();
    let spec = {
        let t = h.state_mut().term_mut();
        t.panes.iter().filter_map(|p| p.spec.clone()).next().expect("claude pane")
    };
    assert_eq!(spec.title.as_deref(), Some("claude · main"));
    assert_eq!(spec.cwd.as_deref(), Some(dir.path().join("src").join("alpha").as_path()));
    assert!(spec.line.as_deref().unwrap().ends_with("claude"), "{spec:?}");
    h.state_mut().term_mut().kill_all();
}

#[test]
fn terminal_page_toolbar_presets_quit_confirmation_and_hide_on_close() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_in(dir.path());
    *app.term_mut() = TermState::with_shells(vec![cmd_shell()], cmd_shell());
    assert!(app.select("terminal"));
    let mut h = harness(app);
    h.run();
    h.get_by_label("Ô trống");
    h.get_by_label_contains("Terminal mới").click();
    h.run();
    assert_eq!(h.state_mut().term_mut().alive_count(), 1);
    // A session keeps the app alive: the title-bar close only hides the window.
    let cmds = click_and_collect(&mut h, "Đóng");
    assert!(cmds.iter().any(|c| matches!(c, egui::ViewportCommand::Visible(false))), "{cmds:?}");
    assert!(!cmds.iter().any(|c| matches!(c, egui::ViewportCommand::Close)));
    // Presets rebuild the grid without dropping the running pane.
    h.get_by_label("2x3").click();
    h.run();
    assert_eq!(h.state_mut().term_mut().root.leaves().len(), 6);
    assert_eq!(h.state_mut().term_mut().alive_count(), 1);
    // "Thoát hẳn" with live sessions asks first.
    h.get_by_label_contains("Thoát hẳn").click();
    h.run();
    h.get_by_label("Thoát hẳn?");
    assert!(!h.state_mut().term_mut().quit);
    h.get_by_label("Huỷ").click();
    h.run();
    assert!(!h.state_mut().term_mut().quit);
    h.get_by_label_contains("Thoát hẳn").click();
    h.run();
    h.get_by_label_contains("Thoát và đóng hết").click();
    let mut all = Vec::new();
    for _ in 0..3 {
        h.step();
        if let Some(v) = h.output().viewport_output.get(&egui::ViewportId::ROOT) {
            all.extend(v.commands.iter().cloned());
        }
    }
    assert!(h.state_mut().term_mut().quit);
    assert!(all.iter().any(|c| matches!(c, egui::ViewportCommand::Close)), "{all:?}");
    h.state_mut().term_mut().kill_all();
}

#[test]
fn saved_layout_is_stored_in_config_and_restores_without_running_commands() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_in(dir.path());
    let mut t = TermState::with_shells(vec![cmd_shell()], cmd_shell());
    t.line_override = Some("echo hi".into());
    t.apply_preset(1, 2);
    let first = t.root.leaves()[0];
    t.open_in(first, ts::PaneSpec { cwd: Some(dir.path().to_path_buf()), line: Some("echo keep".into()), title: Some("dev".into()), ..ts::PaneSpec::shell_only() }).unwrap();
    let layout = t.snapshot_layout("mine");
    *app.term_mut() = TermState::with_shells(vec![cmd_shell()], cmd_shell());
    let cfg = serde_json::json!({ ts::LAYOUTS_KEY: [layout.clone()] });
    let parsed = ts::parse_layouts(cfg.as_object().unwrap());
    assert_eq!(parsed, vec![layout.clone()]);
    let errors = app.term_mut().restore_layout(&layout);
    assert!(errors.is_empty(), "{errors:?}");
    let term = app.term_mut();
    assert_eq!(term.root.leaves().len(), 2);
    assert_eq!(term.alive_count(), 0, "the saved command must not run on restore");
    let waiting = term.panes.iter().filter(|p| p.session.is_none() && p.spec.as_ref().is_some_and(|s| s.line.as_deref() == Some("echo keep"))).count();
    assert_eq!(waiting, 1);
    t.kill_all();
}
