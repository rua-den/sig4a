//! egui_kittest tests of the Dọn ổ page. Every fixture lives in its own temp dir (outside the data dir, whose
//! parent is a forbidden scan/delete boundary); nothing outside temp dirs is ever scanned or touched. The only
//! delete path is exercised end to end through the backend's debug `RecordingDeleter` (never touches the disk), and
//! recycling is only armed then cancelled, so the real Recycle Bin is never involved.

use crate::api::Core;
use crate::native::{Controller, NativeApp, NativeWindow};
use cu_core::paths::Paths;
use egui::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn app(data: &Path, cfg: serde_json::Value) -> NativeApp {
    std::fs::write(data.join("config.json"), cfg.to_string()).unwrap();
    let core = Core::new(Paths::with_root(data), data.to_path_buf(), data.join("claude-usage.exe"), false);
    let mut app = NativeApp::new(Controller::new(core, NativeWindow { hwnd: 0 }));
    assert!(app.select("cleaner"));
    app
}

fn harness(app: NativeApp) -> Harness<'static, NativeApp> {
    Harness::builder().with_size(egui::vec2(1100.0, 900.0)).with_context_setup(crate::native::fonts::install).build_ui_state(
        |ui, app: &mut NativeApp| {
            app.theme().apply(ui.ctx());
            app.show(ui);
        },
        app,
    )
}

/// Step frames (polling needs wall-clock time) until `cond` holds.
fn wait(h: &mut Harness<'_, NativeApp>, what: &str, cond: impl Fn(&Harness<'_, NativeApp>) -> bool) {
    let t = Instant::now();
    loop {
        h.step();
        if cond(h) {
            return;
        }
        assert!(t.elapsed() < Duration::from_secs(20), "timeout waiting for {what}");
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn has(h: &Harness<'_, NativeApp>, text: &str) -> bool {
    h.query_all_by_label_contains(text).count() > 0
}

fn button(h: &Harness<'_, NativeApp>, label: &str) -> bool {
    h.query_all_by_role_and_label(Role::Button, label).count() > 0
}

fn click_button(h: &mut Harness<'_, NativeApp>, label: &str) {
    h.get_all_by_role_and_label(Role::Button, label).next().unwrap().click();
    h.step();
}

/// Two `node_modules` artefacts (4096 B each) below a fresh temp dir.
fn artefacts() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let mk = |name: &str| {
        let app = root.path().join(name);
        std::fs::create_dir_all(app.join("node_modules")).unwrap();
        std::fs::write(app.join("package.json"), "{}").unwrap();
        std::fs::write(app.join("node_modules").join("payload.bin"), vec![7u8; 4096]).unwrap();
        app.join("node_modules")
    };
    let (a, b) = (mk("app"), mk("second"));
    (root, a, b)
}

fn scanned(data: &Path, root: &Path) -> Harness<'static, NativeApp> {
    let cfg = serde_json::json!({"cleaner_roots": [root.display().to_string()], "cleaner_skip_recent_days": 0});
    let mut h = harness(app(data, cfg));
    h.step();
    assert!(has(&h, "Chưa quét"));
    click_button(&mut h, "Quét artefact");
    wait(&mut h, "scan", |h| has(h, "Quét xong") && button(h, "Quét lại"));
    h
}

#[test]
fn scan_review_and_permanent_delete_flow() {
    let (data, (root, a, b)) = (tempfile::tempdir().unwrap(), artefacts());
    let mut h = scanned(data.path(), root.path());
    assert!(has(&h, "khớp 2"));
    let boxes: Vec<_> = h.query_all_by_role(Role::CheckBox).collect();
    assert_eq!(boxes.len(), 2, "both artefacts listed with a checkbox");
    assert!(!button(&h, "Xoá vĩnh viễn…") || h.get_by_role_and_label(Role::Button, "Xoá vĩnh viễn…").accesskit_node().is_disabled());
    h.get_by_label("Đã chọn 0 mục · 0 B");
    // Select one item: totals update, both actions become available.
    h.query_all_by_role(Role::CheckBox).next().unwrap().click();
    h.step();
    h.get_by_label("Đã chọn 1 mục · 4 KB (4096 B)");

    // Recycle: armed, shows the exact warning, can be cancelled; nothing is touched.
    click_button(&mut h, "Đưa vào Thùng rác…");
    h.step();
    assert!(has(&h, "1 mục · 4 KB (4096 B). Nếu Windows không thể đưa vào Thùng rác, hãy huỷ lời nhắc của Windows để không xoá vĩnh viễn."));
    assert!(button(&h, "Xác nhận đưa vào Thùng rác"));
    click_button(&mut h, "Huỷ xác nhận");
    h.step();
    assert!(!button(&h, "Xác nhận đưa vào Thùng rác"), "cancel closes the confirmation");
    assert!(a.exists() && b.exists());

    // Permanent: needs its own explicit confirmation and then reports exactly one outcome.
    click_button(&mut h, "Xoá vĩnh viễn…");
    h.step();
    assert!(has(&h, "Không thể khôi phục từ Thùng rác."));
    assert!(a.exists() && b.exists(), "arming deletes nothing");
    click_button(&mut h, "Xác nhận xoá vĩnh viễn");
    wait(&mut h, "clean result", |h| has(h, "Thành công: 1 · Lỗi hoặc chưa hoàn tất: 0"));
    // Debug builds use a recording deleter (api.rs `make_deleter`), so the disk is never touched even here.
    assert!(a.exists() && b.exists());
    // The old scan is spent: it cannot be reused until a new scan.
    assert!(button(&h, "Quét lại"));
    assert_eq!(h.query_all_by_role(Role::CheckBox).count(), 0);
}

#[test]
fn stale_scope_is_refused_and_disables_actions() {
    let (data, (root, a, b)) = (tempfile::tempdir().unwrap(), artefacts());
    let mut h = scanned(data.path(), root.path());
    h.query_all_by_role(Role::CheckBox).next().unwrap().click();
    h.step();
    click_button(&mut h, "Xoá vĩnh viễn…");
    h.step();
    assert!(button(&h, "Xác nhận xoá vĩnh viễn"));
    // The saved scope changes behind the page's back (as another window could do): the backend token check refuses.
    let cfg = serde_json::json!({"cleaner_roots": [root.path().display().to_string()], "cleaner_skip_recent_days": 3});
    std::fs::write(data.path().join("config.json"), cfg.to_string()).unwrap();
    click_button(&mut h, "Xác nhận xoá vĩnh viễn");
    h.step();
    h.step();
    assert!(a.exists() && b.exists(), "a refused confirmation deletes nothing");
    assert!(has(&h, "Phạm vi hoặc kết quả đã đổi. Quét lại trước khi dọn."));
    assert!(!button(&h, "Xác nhận xoá vĩnh viễn"), "the review is closed");
    for cb in h.query_all_by_role(Role::CheckBox) {
        assert!(cb.accesskit_node().is_disabled(), "list is locked until a new scan");
    }
}

#[test]
fn unsaved_scope_blocks_scanning() {
    let (data, (root, ..)) = (tempfile::tempdir().unwrap(), artefacts());
    let mut h = harness(app(data.path(), serde_json::json!({})));
    h.step();
    h.get_by_label("• Chưa chọn thư mục. Nhập và lưu trước khi quét.");
    assert!(h.get_by_role_and_label(Role::Button, "Quét artefact").accesskit_node().is_disabled());
    let edit = h.get_by_role(Role::MultilineTextInput);
    edit.focus();
    h.step();
    h.event(egui::Event::Text(root.path().display().to_string()));
    h.step();
    h.step();
    assert!(has(&h, "Có thay đổi chưa lưu. Lưu cấu hình trước khi quét hoặc dọn."));
    assert!(h.get_by_role_and_label(Role::Button, "Quét artefact").accesskit_node().is_disabled());
    click_button(&mut h, "Lưu cấu hình dọn ổ");
    h.step();
    h.step();
    assert!(!has(&h, "Có thay đổi chưa lưu"));
    assert!(!h.get_by_role_and_label(Role::Button, "Quét artefact").accesskit_node().is_disabled());
}

#[test]
fn duplicates_are_grouped_read_only() {
    let data = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let bytes = vec![b'x'; 1 << 20];
    std::fs::create_dir_all(root.path().join("dups")).unwrap();
    for n in ["a.dat", "b.dat"] {
        std::fs::write(root.path().join("dups").join(n), &bytes).unwrap();
    }
    let cfg = serde_json::json!({"cleaner_roots": [root.path().display().to_string()]});
    let mut h = harness(app(data.path(), cfg));
    h.step();
    h.get_by_label("File trùng (chỉ đọc)").click();
    h.step();
    h.get_by_label("File trùng · chỉ phát hiện, không xoá.");
    click_button(&mut h, "Tìm file trùng");
    wait(&mut h, "dups", |h| has(h, "Xong · đã quét"));
    assert!(has(&h, "2 bản · 1.0 MB mỗi bản · lãng phí 1.0 MB"));
    assert!(has(&h, "a.dat") && has(&h, "b.dat"));
    assert!(!button(&h, "Xoá vĩnh viễn…"), "no delete actions on the duplicates tab");
    assert!(root.path().join("dups").join("a.dat").exists() && root.path().join("dups").join("b.dat").exists());
}

#[test]
fn disk_tree_navigation_selection_and_recycle_review() {
    let data = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let r = root.path();
    std::fs::create_dir_all(r.join("big").join("sub")).unwrap();
    std::fs::create_dir_all(r.join("small")).unwrap();
    std::fs::write(r.join("big").join("a.bin"), vec![1u8; 10_000]).unwrap();
    std::fs::write(r.join("big").join("sub").join("b.bin"), vec![1u8; 5_000]).unwrap();
    std::fs::write(r.join("small").join("c.bin"), vec![1u8; 100]).unwrap();
    let mut h = harness(app(data.path(), serde_json::json!({})));
    h.step();
    h.get_by_label("Phân tích dung lượng (chỉ đọc)").click();
    h.step();
    assert!(has(&h, "Phân tích dung lượng. Kích thước là dung lượng file"));
    // The tree's own roots box is the second multi-line input.
    let edit = h.query_all_by_role(Role::MultilineTextInput).nth(1).unwrap();
    edit.focus();
    h.step();
    h.event(egui::Event::Text(r.display().to_string()));
    h.step();
    click_button(&mut h, "Phân tích");
    wait(&mut h, "tree scan", |h| has(h, "Xong · tổng"));
    assert!(has(&h, "15 KB") || has(&h, "14 KB"), "root total shown");
    // Expand the root, then `big`.
    let toggle = h.query_all_by_role(Role::Button).find(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with("Bung "))).unwrap();
    toggle.click();
    h.step();
    h.step();
    h.get_by_label("big");
    h.get_by_label("small");
    h.get_by_label("Bung big").click();
    h.step();
    h.step();
    h.get_by_label("sub");
    h.get_by_label("Thu big");
    // Collapse again removes the descendants.
    h.get_by_label("Thu big").click();
    h.step();
    h.step();
    assert!(h.query_by_label("sub").is_none());
    // Select `big`: review lists it, nothing is recycled until confirmed (and we cancel).
    h.get_by_label("Chọn big").click();
    h.step();
    assert!(has(&h, "Đã chọn 1 thư mục · "));
    click_button(&mut h, "Đưa vào Thùng rác…");
    h.step();
    assert!(has(&h, "sẽ được đưa vào Thùng rác. Có thể khôi phục từ Thùng rác."));
    assert!(button(&h, "Xác nhận đưa vào Thùng rác"));
    click_button(&mut h, "Huỷ xác nhận");
    h.step();
    assert!(!button(&h, "Xác nhận đưa vào Thùng rác"));
    assert!(r.join("big").exists());
    click_button(&mut h, "Bỏ chọn");
    h.step();
    h.get_by_label("Đã chọn 0 thư mục · 0 B");
}
