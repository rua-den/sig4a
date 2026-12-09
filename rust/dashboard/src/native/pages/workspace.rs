//! Workspace page: scan roots for repos, show Root -> repo -> projects, start commands in Terminal panes.

use super::{Page, PageCx};
use crate::native::term_state::running_keys;
use crate::native::theme;
use crate::native::workspace_data::{self as wd, Group, GroupItem, Override, ProfileChoice, RootScan, RunCmd, ScanJob};
use cu_term::ShellKind;
use cu_workspace::{group, Project, ProjectKind, Repo, RepoGroup};
use egui::{Align, Align2, Color32, FontId, Layout, Rect, RichText, Sense, Ui, UiBuilder, Vec2};
use egui_phosphor::regular as ph;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

const ROW_H: f32 = 30.0;
const INDENT: f32 = 18.0;
const PROJECT_RIGHT_W: f32 = 120.0;
const REPO_RIGHT_W: f32 = 232.0;

#[derive(Default)]
pub struct Workspace {
    loaded: bool,
    roots: Vec<String>,
    new_root: String,
    cache: Vec<RootScan>,
    /// Parallel to `cache`: repos of that root grouped by main repo.
    groups: Vec<Vec<RepoGroup>>,
    job: Option<ScanJob>,
    search: String,
    kinds: Vec<ProjectKind>,
    show_hidden: bool,
    open: HashMap<String, bool>,
    new_group: String,
    editor: Option<Editor>,
}

struct Editor {
    project_key: String,
    project_name: String,
    label: String,
    line: String,
}

enum W {
    Toggle(String, bool),
    Start { cmd: RunCmd, project: String, background: bool },
    Stop(String),
    Goto(String),
    Terminal(PathBuf),
    OpenFolder(PathBuf),
    Claude { repo: PathBuf, profile: Option<ProfileChoice> },
    SetOverride(String, Override),
    AddToGroup { group: String, item: GroupItem },
    RunGroup(usize),
    DeleteGroup(usize),
    EditCustom { key: String, name: String },
}

enum Row<'a> {
    Root { key: String, scan: &'a RootScan },
    PinnedHeader,
    Repo { repo: &'a Repo, depth: u8, key: String, open: bool, expandable: bool },
    Worktrees { key: String, n: usize, open: bool },
    Proj { repo: &'a Repo, project: &'a Project, depth: u8, show_repo: bool },
}

pub fn kind_icon(k: ProjectKind) -> &'static str {
    match k {
        ProjectKind::Dotnet => ph::FILE_C_SHARP,
        ProjectKind::Angular | ProjectKind::Node => ph::FILE_JS,
        ProjectKind::Python => ph::FILE_PY,
        ProjectKind::Rust => ph::GEAR_FINE,
        ProjectKind::Compose => ph::CUBE,
        ProjectKind::Go => ph::FILE_CODE,
    }
}

pub fn kind_label(k: ProjectKind) -> &'static str {
    match k {
        ProjectKind::Dotnet => ".NET",
        ProjectKind::Angular => "Angular",
        ProjectKind::Node => "Node",
        ProjectKind::Python => "Python",
        ProjectKind::Rust => "Rust",
        ProjectKind::Compose => "Docker",
        ProjectKind::Go => "Go",
    }
}

const ALL_KINDS: [ProjectKind; 7] = [
    ProjectKind::Dotnet,
    ProjectKind::Angular,
    ProjectKind::Node,
    ProjectKind::Python,
    ProjectKind::Rust,
    ProjectKind::Compose,
    ProjectKind::Go,
];

fn rel(base: &Path, p: &Path) -> String {
    match p.strip_prefix(base) {
        Ok(r) if r.as_os_str().is_empty() => ".".to_owned(),
        Ok(r) => r.display().to_string(),
        Err(_) => p.display().to_string(),
    }
}

fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}

impl Page for Workspace {
    fn id(&self) -> &'static str {
        "workspace"
    }

    fn title(&self) -> &str {
        "Workspace"
    }

    fn icon(&self) -> &'static str {
        ph::FOLDERS
    }

    fn scrolls(&self) -> bool {
        false
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PageCx) {
        self.ensure_loaded(cx);
        self.poll_scan(cx);
        ui.heading(RichText::new("Workspace").color(theme::FG));
        ui.add_space(6.0);
        self.roots_panel(ui, cx);
        self.truncation_warnings(ui, cx);
        ui.add_space(4.0);
        self.filter_bar(ui, cx);
        let mut actions = Vec::new();
        self.group_chips(ui, cx, &mut actions);
        ui.add_space(4.0);
        self.tree(ui, cx, &mut actions);
        for a in actions {
            self.apply(a, cx);
        }
        self.custom_editor(ui.ctx(), cx);
    }
}

impl Workspace {
    fn ensure_loaded(&mut self, cx: &mut PageCx) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        self.roots = wd::parse_roots(cx.config());
        self.cache = wd::load_cache(&cx.controller.core().paths.data);
        self.rebuild();
    }

    fn rebuild(&mut self) {
        self.groups = self.cache.iter().map(|r| group(&r.repos)).collect();
    }

    fn scanning(&self) -> bool {
        self.job.is_some()
    }

    fn start_scan(&mut self, cx: &mut PageCx, roots: Vec<String>) {
        let roots: Vec<PathBuf> = roots.into_iter().filter(|r| !r.trim().is_empty()).map(PathBuf::from).collect();
        if roots.is_empty() || self.scanning() {
            return;
        }
        let ctx = cx.ctx.clone();
        self.job = Some(ScanJob::start(roots, move || ctx.request_repaint()));
    }

    fn poll_scan(&mut self, cx: &mut PageCx) {
        let Some(job) = &self.job else { return };
        let done = {
            let mut g = job.shared.lock().unwrap_or_else(|e| e.into_inner());
            g.done.take().map(|d| (d, g.cancelled))
        };
        match done {
            Some((results, cancelled)) => {
                self.job = None;
                for r in results {
                    match self.cache.iter_mut().find(|c| wd::pkey(Path::new(&c.root)) == wd::pkey(Path::new(&r.root))) {
                        Some(slot) => *slot = r,
                        None => self.cache.push(r),
                    }
                }
                self.rebuild();
                if !wd::save_cache(&cx.controller.core().paths.data, &self.cache) {
                    cx.toast("Không lưu được kết quả quét");
                }
                if cancelled {
                    cx.toast("Đã dừng quét");
                }
            }
            None => cx.request_repaint_after(std::time::Duration::from_millis(250)),
        }
    }

    fn save_roots(&mut self, cx: &mut PageCx) {
        if !cx.save_config(serde_json::json!({ wd::ROOTS_KEY: self.roots })) {
            cx.toast("Không lưu được danh sách thư mục");
        }
    }

    fn add_root(&mut self, cx: &mut PageCx, path: String) {
        let path = path.trim().trim_matches('"').to_owned();
        if path.is_empty() {
            return;
        }
        if self.roots.iter().any(|r| wd::pkey(Path::new(r)) == wd::pkey(Path::new(&path))) {
            cx.toast("Thư mục đã có trong danh sách");
            return;
        }
        self.roots.push(path);
        self.save_roots(cx);
    }

    fn roots_panel(&mut self, ui: &mut Ui, cx: &mut PageCx) {
        let mut remove = None;
        let mut rescan = None;
        for (i, root) in self.roots.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(ph::FOLDER).color(cx.theme.accent));
                let w = (ui.available_width() - 70.0).max(80.0);
                ui.allocate_ui_with_layout(Vec2::new(w, 20.0), Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(root).color(theme::FG)).truncate());
                });
                if ui.add_enabled(!self.scanning_flag(), egui::Button::new(ph::ARROWS_CLOCKWISE)).on_hover_text("Quét lại thư mục này").clicked() {
                    rescan = Some(root.clone());
                }
                if ui.button(ph::X).on_hover_text("Bỏ thư mục khỏi danh sách").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            let root = self.roots.remove(i);
            self.cache.retain(|c| wd::pkey(Path::new(&c.root)) != wd::pkey(Path::new(&root)));
            self.rebuild();
            wd::save_cache(&cx.controller.core().paths.data, &self.cache);
            self.save_roots(cx);
        }
        if let Some(r) = rescan {
            self.start_scan(cx, vec![r]);
        }
        let mut add = None;
        let mut scan_all = false;
        let mut cancel = false;
        ui.horizontal(|ui| {
            let te = ui.add(egui::TextEdit::singleline(&mut self.new_root).hint_text("Đường dẫn thư mục, ví dụ D:\\src").desired_width(260.0));
            let enter = te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui.button(format!("{}  Thêm", ph::PLUS)).clicked() || enter) && !self.new_root.trim().is_empty() {
                add = Some(std::mem::take(&mut self.new_root));
            }
            if ui.button(format!("{}  Chọn thư mục", ph::FOLDER_PLUS)).clicked() {
                if let Some(p) = rfd::FileDialog::new().set_title("Chọn thư mục chứa mã nguồn").pick_folder() {
                    add = Some(p.display().to_string());
                }
            }
            if self.scanning() {
                if ui.button(format!("{}  Dừng quét", ph::STOP)).clicked() {
                    cancel = true;
                }
                if let Some(job) = &self.job {
                    let g = job.shared.lock().unwrap_or_else(|e| e.into_inner());
                    ui.spinner();
                    ui.label(RichText::new(format!("Đang quét… {} thư mục · {} repo", thousands(g.dirs_seen), thousands(g.repos_found))).color(theme::DIM));
                }
            } else {
                let label = if self.cache.is_empty() { format!("{}  Quét", ph::ARROWS_CLOCKWISE) } else { format!("{}  Quét lại", ph::ARROWS_CLOCKWISE) };
                if ui.add_enabled(!self.roots.is_empty(), egui::Button::new(label)).clicked() {
                    scan_all = true;
                }
            }
        });
        if cancel {
            if let Some(j) = &self.job {
                j.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        if let Some(p) = add {
            self.add_root(cx, p);
        }
        if scan_all {
            self.start_scan(cx, self.roots.clone());
        }
    }

    fn scanning_flag(&self) -> bool {
        self.job.is_some()
    }

    fn truncation_warnings(&mut self, ui: &mut Ui, cx: &mut PageCx) {
        let mut sub = None;
        for c in self.cache.iter().filter(|c| c.truncated) {
            ui.horizontal(|ui| {
                ui.label(RichText::new(ph::WARNING).color(theme::WARN));
                ui.label(RichText::new(format!("Chưa quét hết — giới hạn {} mục · {}", thousands(wd::UI_MAX_ENTRIES), c.root)).color(theme::WARN));
                if ui.add_enabled(!self.job.is_some(), egui::Button::new("Quét thư mục con…")).on_hover_text("Chọn một thư mục con để quét riêng").clicked() {
                    sub = Some(c.root.clone());
                }
            });
        }
        if let Some(root) = sub {
            if let Some(p) = rfd::FileDialog::new().set_directory(&root).set_title("Chọn thư mục con để quét").pick_folder() {
                let p = p.display().to_string();
                self.add_root(cx, p.clone());
                self.start_scan(cx, vec![p]);
            }
        }
    }

    fn filter_bar(&mut self, ui: &mut Ui, cx: &mut PageCx) {
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.search).hint_text(format!("{}  Tìm repo / project", ph::MAGNIFYING_GLASS)).desired_width(220.0));
            let present: Vec<ProjectKind> = ALL_KINDS
                .into_iter()
                .filter(|k| self.groups.iter().flatten().any(|g| std::iter::once(&g.main).chain(&g.worktrees).any(|r| r.projects.iter().any(|p| p.kind == *k))))
                .collect();
            for k in present {
                let on = self.kinds.contains(&k);
                let text = RichText::new(format!("{} {}", kind_icon(k), kind_label(k))).color(if on { cx.theme.accent } else { theme::DIM });
                if ui.selectable_label(on, text).clicked() {
                    if on {
                        self.kinds.retain(|x| *x != k);
                    } else {
                        self.kinds.push(k);
                    }
                }
            }
            ui.checkbox(&mut self.show_hidden, RichText::new("Hiện project đã ẩn").color(theme::DIM));
        });
    }

    fn group_chips(&mut self, ui: &mut Ui, cx: &mut PageCx, actions: &mut Vec<W>) {
        let groups = wd::parse_groups(cx.config());
        if groups.is_empty() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Start nhóm:").color(theme::DIM));
            for (i, g) in groups.iter().enumerate() {
                let tip = g.items.iter().map(|it| format!("{} · {}", it.project, it.command)).collect::<Vec<_>>().join("\n");
                if ui.button(format!("{}  {} ({})", ph::PLAY, g.name, g.items.len())).on_hover_text(tip).clicked() {
                    actions.push(W::RunGroup(i));
                }
                if ui.small_button(ph::TRASH).on_hover_text("Xoá nhóm").clicked() {
                    actions.push(W::DeleteGroup(i));
                }
            }
        });
    }

    // ---- rows ----

    fn query(&self) -> String {
        self.search.trim().to_lowercase()
    }

    fn project_visible(&self, p: &Project, repo: &Repo, q: &str, ov: &BTreeMap<String, Override>) -> bool {
        let o = ov.get(&wd::pkey(&p.path));
        if o.is_some_and(|o| o.hidden) && !self.show_hidden {
            return false;
        }
        if !self.kinds.is_empty() && !self.kinds.contains(&p.kind) {
            return false;
        }
        q.is_empty() || repo.name.to_lowercase().contains(q) || p.name.to_lowercase().contains(q)
    }

    fn repo_visible(&self, r: &Repo, q: &str, ov: &BTreeMap<String, Override>) -> bool {
        if r.projects.iter().any(|p| self.project_visible(p, r, q, ov)) {
            return true;
        }
        self.kinds.is_empty() && (q.is_empty() || r.name.to_lowercase().contains(q))
    }

    fn build_rows<'a>(&'a self, ov: &BTreeMap<String, Override>) -> Vec<Row<'a>> {
        let q = self.query();
        let forced = !q.is_empty();
        let is_open = |key: &str, default: bool| forced || self.open.get(key).copied().unwrap_or(default);
        let mut rows = Vec::new();

        // Pinned projects first.
        let mut pinned = Vec::new();
        for (scan, groups) in self.cache.iter().zip(&self.groups) {
            if !self.roots.iter().any(|r| wd::pkey(Path::new(r)) == wd::pkey(Path::new(&scan.root))) {
                continue;
            }
            for g in groups {
                for r in std::iter::once(&g.main).chain(&g.worktrees) {
                    for p in &r.projects {
                        if ov.get(&wd::pkey(&p.path)).is_some_and(|o| o.pinned) && self.project_visible(p, r, &q, ov) {
                            pinned.push((r, p));
                        }
                    }
                }
            }
        }
        if !pinned.is_empty() {
            rows.push(Row::PinnedHeader);
            for (repo, project) in pinned {
                rows.push(Row::Proj { repo, project, depth: 1, show_repo: true });
            }
        }

        for root in &self.roots {
            let Some((scan, groups)) = self.cache.iter().zip(&self.groups).find(|(c, _)| wd::pkey(Path::new(&c.root)) == wd::pkey(Path::new(root))) else {
                continue;
            };
            let included: Vec<&RepoGroup> = groups.iter().filter(|g| self.repo_visible(&g.main, &q, ov) || g.worktrees.iter().any(|w| self.repo_visible(w, &q, ov))).collect();
            let key = format!("root|{}", wd::pkey(Path::new(root)));
            if !(forced || !self.kinds.is_empty()) || !included.is_empty() {
                rows.push(Row::Root { key: key.clone(), scan });
            }
            if !is_open(&key, true) {
                continue;
            }
            for g in included {
                self.push_repo(&mut rows, &g.main, 1, &q, ov, &is_open, true);
                let rkey = format!("repo|{}", wd::pkey(&g.main.path));
                if !g.worktrees.is_empty() && is_open(&rkey, true) {
                    let visible: Vec<&Repo> = g.worktrees.iter().filter(|w| self.repo_visible(w, &q, ov)).collect();
                    if visible.is_empty() {
                        continue;
                    }
                    let wkey = format!("wt|{}", wd::pkey(&g.main.path));
                    let open = is_open(&wkey, false);
                    rows.push(Row::Worktrees { key: wkey, n: visible.len(), open });
                    if open {
                        for w in visible {
                            self.push_repo(&mut rows, w, 3, &q, ov, &is_open, false);
                        }
                    }
                }
            }
        }
        rows
    }

    #[allow(clippy::too_many_arguments)]
    fn push_repo<'a>(&'a self, rows: &mut Vec<Row<'a>>, repo: &'a Repo, depth: u8, q: &str, ov: &BTreeMap<String, Override>, is_open: &dyn Fn(&str, bool) -> bool, _main: bool) {
        let key = format!("repo|{}", wd::pkey(&repo.path));
        let projects: Vec<&Project> = repo.projects.iter().filter(|p| self.project_visible(p, repo, q, ov)).collect();
        let open = is_open(&key, true);
        let expandable = !projects.is_empty();
        rows.push(Row::Repo { repo, depth, key, open, expandable });
        if open {
            let mut projects = projects;
            projects.sort_by_key(|p| !ov.get(&wd::pkey(&p.path)).is_some_and(|o| o.pinned));
            for project in projects {
                rows.push(Row::Proj { repo, project, depth: depth + 1, show_repo: false });
            }
        }
    }

    fn tree(&mut self, ui: &mut Ui, cx: &mut PageCx, actions: &mut Vec<W>) {
        if self.cache.is_empty() && !self.scanning() {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(ph::FOLDERS).size(40.0).color(cx.theme.accent));
                ui.label(RichText::new(if self.roots.is_empty() { "Thêm thư mục chứa mã nguồn rồi bấm Quét." } else { "Chưa quét. Bấm Quét để tìm repo và project." }).color(theme::DIM));
            });
            return;
        }
        let ov = wd::parse_overrides(cx.config());
        let running = running_keys(cx.term);
        let shell_kind = cx.term.default_shell.kind;
        let group_names: Vec<String> = wd::parse_groups(cx.config()).into_iter().map(|g| g.name).collect();
        let claude_map = wd::parse_claude_profiles(cx.config());
        let home = cu_core::paths::home_dir();
        let cfg_snapshot = cx.config().clone();
        let accent = cx.theme.accent;
        let mut new_group = std::mem::take(&mut self.new_group);
        let rows = self.build_rows(&ov);
        if rows.is_empty() {
            ui.label(RichText::new("Không có kết quả khớp bộ lọc.").color(theme::DIM));
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, ROW_H, rows.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for row in &rows[range] {
                match row {
                    Row::Root { key, scan } => {
                        let open = self.open.get(key).copied().unwrap_or(true) || !self.search.trim().is_empty();
                        let (rect, resp) = row_rect(ui, &scan.root);
                        let painter = ui.painter().clone();
                        let mut x = rect.left() + 6.0;
                        x += put(&painter, x, rect, if open { ph::CARET_DOWN } else { ph::CARET_RIGHT }, 13.0, theme::DIM) + 6.0;
                        x += put(&painter, x, rect, ph::FOLDER_OPEN, 15.0, accent) + 6.0;
                        x += put(&painter, x, rect, &scan.root, 13.0, theme::FG) + 10.0;
                        let n: usize = scan.repos.len();
                        put(&painter, x, rect, &format!("{n} repo{}", if scan.truncated { " · chưa quét hết" } else { "" }), 11.5, if scan.truncated { theme::WARN } else { theme::DIM });
                        if resp.clicked() {
                            actions.push(W::Toggle(key.clone(), !open));
                        }
                    }
                    Row::PinnedHeader => {
                        let (rect, _) = row_rect(ui, "Ghim");
                        let painter = ui.painter().clone();
                        let x = rect.left() + 6.0 + put(&painter, rect.left() + 6.0, rect, ph::PUSH_PIN, 14.0, accent) + 6.0;
                        put(&painter, x, rect, "Đã ghim", 13.0, theme::FG);
                    }
                    Row::Worktrees { key, n, open } => {
                        let (rect, resp) = row_rect(ui, &format!("{n} worktree"));
                        let painter = ui.painter().clone();
                        let mut x = rect.left() + 6.0 + 2.0 * INDENT;
                        x += put(&painter, x, rect, if *open { ph::CARET_DOWN } else { ph::CARET_RIGHT }, 13.0, theme::DIM) + 6.0;
                        x += put(&painter, x, rect, ph::TREE_STRUCTURE, 15.0, theme::DIM) + 6.0;
                        put(&painter, x, rect, &format!("{n} worktree"), 12.5, theme::DIM);
                        if resp.clicked() {
                            actions.push(W::Toggle(key.clone(), !open));
                        }
                    }
                    Row::Repo { repo, depth, key, open, expandable } => {
                        let (rect, resp) = row_rect(ui, &repo.name);
                        let right_w = REPO_RIGHT_W.min(rect.width() * 0.6);
                        let left_clip = Rect::from_min_max(rect.min, egui::pos2(rect.right() - right_w, rect.bottom()));
                        let painter = ui.painter().with_clip_rect(left_clip);
                        let mut x = rect.left() + 6.0 + f32::from(*depth) * INDENT;
                        if *expandable {
                            x += put(&painter, x, rect, if *open { ph::CARET_DOWN } else { ph::CARET_RIGHT }, 13.0, theme::DIM);
                        } else {
                            x += 13.0;
                        }
                        x += 6.0;
                        x += put(&painter, x, rect, ph::GIT_BRANCH, 15.0, accent) + 6.0;
                        x += put(&painter, x, rect, &repo.name, 13.0, theme::FG) + 8.0;
                        if let Some(b) = &repo.branch {
                            x += badge(&painter, x, rect, b, accent) + 8.0;
                        }
                        if repo.projects.is_empty() {
                            put(&painter, x, rect, "(không có project)", 11.5, theme::DIM);
                        }
                        if resp.clicked() && *expandable {
                            actions.push(W::Toggle(key.clone(), !open));
                        }
                        // Right: Claude split button, terminal, folder.
                        let right = Rect::from_min_max(egui::pos2(rect.right() - right_w, rect.top()), rect.max);
                        ui.scope_builder(UiBuilder::new().max_rect(right).layout(Layout::left_to_right(Align::Center)), |ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            ui.spacing_mut().button_padding = Vec2::new(8.0, 2.0);
                            let remembered = claude_map.get(&wd::pkey(&repo.path)).map(String::as_str);
                            let profiles_for_default = wd::claude_profiles(&cfg_snapshot, &home);
                            let def = wd::default_profile(&profiles_for_default, remembered).cloned();
                            let tip = format!("Mở Claude · {}", def.as_ref().map_or("default", |p| p.name.as_str()));
                            if ui.add_sized([78.0, 22.0], egui::Button::new(RichText::new(format!("{} Claude", ph::SPARKLE)).color(accent))).on_hover_text(tip).clicked() {
                                actions.push(W::Claude { repo: repo.path.clone(), profile: def.clone() });
                            }
                            ui.menu_button(ph::CARET_DOWN, |ui| {
                                ui.set_min_width(190.0);
                                ui.label(RichText::new("Profile Claude").small().color(theme::DIM));
                                let current = def.as_ref().map(|p| p.name.clone());
                                for p in &profiles_for_default {
                                    if ui.selectable_label(current.as_deref() == Some(p.name.as_str()), &p.name).on_hover_text(p.path.display().to_string()).clicked() {
                                        actions.push(W::Claude { repo: repo.path.clone(), profile: Some(p.clone()) });
                                        ui.close();
                                    }
                                }
                                if profiles_for_default.is_empty() {
                                    ui.label(RichText::new("Không tìm thấy profile, dùng mặc định").small().color(theme::DIM));
                                    if ui.button("default").clicked() {
                                        actions.push(W::Claude { repo: repo.path.clone(), profile: None });
                                        ui.close();
                                    }
                                }
                                ui.separator();
                                if ui.button(format!("{}  Chỉ mở terminal", ph::TERMINAL)).clicked() {
                                    actions.push(W::Terminal(repo.path.clone()));
                                    ui.close();
                                }
                            });
                            if ui.button(ph::TERMINAL).on_hover_text("Mở terminal ở đây").clicked() {
                                actions.push(W::Terminal(repo.path.clone()));
                            }
                            if ui.button(ph::FOLDER_OPEN).on_hover_text("Mở thư mục").clicked() {
                                actions.push(W::OpenFolder(repo.path.clone()));
                            }
                        });
                    }
                    Row::Proj { repo, project, depth, show_repo } => {
                        let pk = wd::pkey(&project.path);
                        let o = ov.get(&pk);
                        let cmds = wd::project_commands(project, o);
                        let (rect, resp) = row_rect(ui, &project.name);
                        let right_w = PROJECT_RIGHT_W.min(rect.width() * 0.5);
                        let left_clip = Rect::from_min_max(rect.min, egui::pos2(rect.right() - right_w, rect.bottom()));
                        let painter = ui.painter().with_clip_rect(left_clip);
                        let dim = o.is_some_and(|o| o.hidden);
                        let mut x = rect.left() + 6.0 + f32::from(*depth) * INDENT + 19.0;
                        x += put(&painter, x, rect, kind_icon(project.kind), 15.0, if dim { theme::DIM } else { accent }) + 6.0;
                        x += put(&painter, x, rect, &project.name, 13.0, if dim { theme::DIM } else { theme::FG }) + 8.0;
                        let rel_path = rel(&repo.path, &project.path);
                        let path_text = match (*show_repo, rel_path.as_str()) {
                            (true, ".") => repo.name.clone(),
                            (true, r) => format!("{} · {r}", repo.name),
                            (false, ".") => String::new(),
                            (false, r) => r.to_owned(),
                        };
                        x += put(&painter, x, rect, &path_text, 11.5, theme::DIM) + 8.0;
                        if let Some(n) = &project.notes {
                            put(&painter, x, rect, n, 11.5, theme::DIM.gamma_multiply(0.8));
                        }
                        resp.on_hover_text(project.path.display().to_string());
                        let right = Rect::from_min_max(egui::pos2(rect.right() - right_w, rect.top()), rect.max);
                        ui.scope_builder(UiBuilder::new().max_rect(right).layout(Layout::left_to_right(Align::Center)), |ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            ui.spacing_mut().button_padding = Vec2::new(8.0, 2.0);
                            let primary = cmds.iter().find(|c| c.primary).cloned();
                            let primary_running = primary.as_ref().and_then(|c| running.get(&c.key)).is_some();
                            match &primary {
                                Some(c) if primary_running => {
                                    if ui.add_sized([60.0, 22.0], egui::Button::new(RichText::new(format!("{} Stop", ph::STOP)).color(theme::BAD))).on_hover_text("Dừng (Ctrl+C)").clicked() {
                                        actions.push(W::Stop(c.key.clone()));
                                    }
                                    if ui.add_sized([28.0, 22.0], egui::Button::new(ph::TERMINAL_WINDOW)).on_hover_text("Đi tới terminal").clicked() {
                                        actions.push(W::Goto(c.key.clone()));
                                    }
                                }
                                Some(c) => {
                                    let r = ui.add_sized([88.0, 22.0], egui::Button::new(RichText::new(format!("{} Start", ph::PLAY)).color(theme::OK))).on_hover_text(format!("{}\nShift+click: mở nền", c.line(shell_kind)));
                                    if r.clicked() {
                                        let background = ui.input(|i| i.modifiers.shift);
                                        actions.push(W::Start { cmd: c.clone(), project: project.name.clone(), background });
                                    }
                                }
                                None => {
                                    ui.add_space(91.0);
                                }
                            }
                            ui.menu_button(ph::CARET_DOWN, |ui| {
                                ui.set_min_width(220.0);
                                let others: Vec<&RunCmd> = cmds.iter().filter(|c| !c.primary).collect();
                                for c in &others {
                                    let is_running = running.contains_key(&c.key);
                                    let label = if is_running { format!("{}  {} (đang chạy)", ph::PLAY, c.label) } else { format!("{}  {}", ph::PLAY, c.label) };
                                    let r = ui.button(label).on_hover_text(c.line(shell_kind));
                                    if r.clicked() {
                                        if is_running {
                                            actions.push(W::Goto(c.key.clone()));
                                        } else {
                                            actions.push(W::Start { cmd: (*c).clone(), project: project.name.clone(), background: false });
                                        }
                                        ui.close();
                                    }
                                }
                                if !others.is_empty() {
                                    ui.separator();
                                }
                                if ui.button(format!("{}  Mở terminal ở đây", ph::TERMINAL)).clicked() {
                                    actions.push(W::Terminal(project.path.clone()));
                                    ui.close();
                                }
                                if ui.button(format!("{}  Mở thư mục", ph::FOLDER_OPEN)).clicked() {
                                    actions.push(W::OpenFolder(project.path.clone()));
                                    ui.close();
                                }
                                ui.separator();
                                let cur = o.cloned().unwrap_or_default();
                                if ui.button(if cur.pinned { format!("{}  Bỏ ghim", ph::PUSH_PIN_SLASH) } else { format!("{}  Ghim lên đầu", ph::PUSH_PIN) }).clicked() {
                                    actions.push(W::SetOverride(pk.clone(), Override { pinned: !cur.pinned, ..cur.clone() }));
                                    ui.close();
                                }
                                if ui.button(if cur.hidden { format!("{}  Bỏ ẩn", ph::EYE) } else { format!("{}  Ẩn project", ph::EYE_SLASH) }).clicked() {
                                    actions.push(W::SetOverride(pk.clone(), Override { hidden: !cur.hidden, ..cur.clone() }));
                                    ui.close();
                                }
                                if ui.button(format!("{}  Lệnh tùy chỉnh…", ph::PLUS)).clicked() {
                                    actions.push(W::EditCustom { key: pk.clone(), name: project.name.clone() });
                                    ui.close();
                                }
                                if let Some(first) = cmds.iter().find(|c| c.primary).or(cmds.first()) {
                                    ui.menu_button(format!("{}  Thêm vào nhóm", ph::STACK), |ui| {
                                        let item = GroupItem { project: project.path.display().to_string(), command: first.key.clone() };
                                        ui.label(RichText::new(format!("Lệnh: {}", first.label)).small().color(theme::DIM));
                                        for g in &group_names {
                                            if ui.button(g).clicked() {
                                                actions.push(W::AddToGroup { group: g.clone(), item: item.clone() });
                                                ui.close();
                                            }
                                        }
                                        ui.separator();
                                        let te = ui.add(egui::TextEdit::singleline(&mut new_group).hint_text("Nhóm mới + Enter").desired_width(150.0));
                                        if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !new_group.trim().is_empty() {
                                            actions.push(W::AddToGroup { group: new_group.trim().to_owned(), item });
                                            new_group.clear();
                                            ui.close();
                                        }
                                    });
                                }
                            });
                        });
                    }
                }
            }
        });
        self.new_group = new_group;
    }

    fn apply(&mut self, a: W, cx: &mut PageCx) {
        match a {
            W::Toggle(key, open) => {
                self.open.insert(key, open);
            }
            W::Start { cmd, project, background } => {
                let kind = cx.term.default_shell.kind;
                match cx.term.open(cmd.spec(kind, &project)) {
                    Ok(_) if !background => cx.navigate("terminal"),
                    Ok(_) => cx.toast(format!("Đã mở {project} trong terminal")),
                    Err(e) => cx.toast(format!("Không mở được terminal: {e}")),
                }
            }
            W::Stop(key) => {
                if let Some(p) = cx.term.pane_for_key(&key) {
                    cx.term.stop(p);
                }
            }
            W::Goto(key) => {
                if let Some(p) = cx.term.pane_for_key(&key) {
                    cx.term.focus(p);
                    cx.navigate("terminal");
                }
            }
            W::Terminal(path) => {
                let spec = crate::native::term_state::PaneSpec { cwd: Some(path), ..crate::native::term_state::PaneSpec::shell_only() };
                match cx.term.open(spec) {
                    Ok(_) => cx.navigate("terminal"),
                    Err(e) => cx.toast(format!("Không mở được terminal: {e}")),
                }
            }
            W::OpenFolder(path) => {
                if std::process::Command::new("explorer").arg(&path).spawn().is_err() {
                    cx.toast("Không mở được thư mục");
                }
            }
            W::Claude { repo, profile } => {
                if let Some(p) = &profile {
                    let mut map = wd::parse_claude_profiles(cx.config());
                    map.insert(wd::pkey(&repo), p.name.clone());
                    cx.save_config(serde_json::json!({ wd::CLAUDE_PROFILE_KEY: map }));
                }
                let spec = wd::claude_spec(&repo, profile.as_ref(), &cu_core::paths::home_dir(), cx.term.default_shell.kind);
                match cx.term.open(spec) {
                    Ok(_) => cx.navigate("terminal"),
                    Err(e) => cx.toast(format!("Không mở được terminal: {e}")),
                }
            }
            W::SetOverride(key, o) => {
                let mut map = wd::parse_overrides(cx.config());
                map.insert(key, o);
                if !cx.save_config(wd::overrides_patch(map)) {
                    cx.toast("Không lưu được thiết lập project");
                }
            }
            W::AddToGroup { group, item } => {
                let mut groups = wd::parse_groups(cx.config());
                match groups.iter_mut().find(|g| g.name == group) {
                    Some(g) if g.items.contains(&item) => {}
                    Some(g) => g.items.push(item),
                    None => groups.push(Group { name: group.clone(), items: vec![item] }),
                }
                cx.save_config(serde_json::json!({ wd::GROUPS_KEY: groups }));
                cx.toast(format!("Đã thêm vào nhóm {group}"));
            }
            W::DeleteGroup(i) => {
                let mut groups = wd::parse_groups(cx.config());
                if i < groups.len() {
                    groups.remove(i);
                    cx.save_config(serde_json::json!({ wd::GROUPS_KEY: groups }));
                }
            }
            W::RunGroup(i) => self.run_group(i, cx),
            W::EditCustom { key, name } => self.editor = Some(Editor { project_key: key, project_name: name, label: String::new(), line: String::new() }),
        }
    }

    fn run_group(&mut self, index: usize, cx: &mut PageCx) {
        let groups = wd::parse_groups(cx.config());
        let Some(g) = groups.get(index) else { return };
        let ov = wd::parse_overrides(cx.config());
        let repos: Vec<&Repo> = self.groups.iter().flatten().flat_map(|g| std::iter::once(&g.main).chain(&g.worktrees)).collect();
        let kind: ShellKind = cx.term.default_shell.kind;
        let mut opened = 0;
        let mut missing = 0;
        for item in &g.items {
            let Some((project, cmd)) = wd::resolve_item(&repos, &ov, item) else {
                missing += 1;
                continue;
            };
            if cx.term.pane_for_key(&cmd.key).is_some() {
                continue;
            }
            match cx.term.open(cmd.spec(kind, &project)) {
                Ok(_) => opened += 1,
                Err(e) => cx.toast(format!("Không mở được {project}: {e}")),
            }
        }
        if opened > 0 {
            let total = cx.term.root.leaves().len();
            let (rows, cols) = crate::native::term_state::fit_preset(total);
            cx.term.apply_preset(rows, cols);
            cx.navigate("terminal");
        }
        if missing > 0 {
            cx.toast(format!("{missing} lệnh trong nhóm không còn trong kết quả quét"));
        }
    }

    fn custom_editor(&mut self, ctx: &egui::Context, cx: &mut PageCx) {
        let Some(ed) = &mut self.editor else { return };
        let mut open = true;
        let mut save = false;
        let mut remove: Option<usize> = None;
        let ov = wd::parse_overrides(cx.config());
        let current = ov.get(&ed.project_key).cloned().unwrap_or_default();
        egui::Window::new(format!("Lệnh tùy chỉnh · {}", ed.project_name))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_width(420.0);
                for (i, c) in current.commands.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&c.label).color(theme::FG));
                        ui.label(RichText::new(&c.line).monospace().color(theme::DIM));
                        if ui.small_button(ph::TRASH).clicked() {
                            remove = Some(i);
                        }
                    });
                }
                ui.add_space(6.0);
                ui.add(egui::TextEdit::singleline(&mut ed.label).hint_text("Tên lệnh").desired_width(f32::INFINITY));
                ui.add(egui::TextEdit::singleline(&mut ed.line).hint_text("Dòng lệnh (PowerShell), chạy trong thư mục project").desired_width(f32::INFINITY));
                if ui.add_enabled(!ed.label.trim().is_empty() && !ed.line.trim().is_empty(), egui::Button::new(format!("{}  Thêm lệnh", ph::PLUS))).clicked() {
                    save = true;
                }
            });
        let mut patch = None;
        if save {
            let mut o = current.clone();
            o.commands.retain(|c| c.label != ed.label.trim());
            o.commands.push(wd::CustomCommand { label: ed.label.trim().to_owned(), line: ed.line.trim().to_owned() });
            patch = Some(o);
            ed.label.clear();
            ed.line.clear();
        } else if let Some(i) = remove {
            let mut o = current.clone();
            o.commands.remove(i);
            patch = Some(o);
        }
        let key = ed.project_key.clone();
        if let Some(o) = patch {
            let mut map = ov;
            map.insert(key, o);
            cx.save_config(wd::overrides_patch(map));
        }
        if !open {
            self.editor = None;
        }
    }
}

/// Allocate a full-width row with hover highlight; the response is labelled for accessibility.
fn row_rect(ui: &mut Ui, label: &str) -> (Rect, egui::Response) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if resp.hovered() {
        ui.painter().rect_filled(rect.shrink2(Vec2::new(0.0, 1.0)), 4.0, theme::PANEL);
    }
    (rect, resp)
}

/// Paint `text` vertically centered at `x`; returns its width.
fn put(painter: &egui::Painter, x: f32, rect: Rect, text: &str, size: f32, color: Color32) -> f32 {
    let galley = painter.layout_no_wrap(text.to_owned(), FontId::proportional(size), color);
    let w = galley.size().x;
    painter.galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, color);
    w
}

/// Small rounded label (branch name); returns its width.
fn badge(painter: &egui::Painter, x: f32, rect: Rect, text: &str, color: Color32) -> f32 {
    let galley = painter.layout_no_wrap(text.to_owned(), FontId::proportional(11.5), color);
    let w = galley.size().x + 12.0;
    let r = Rect::from_min_size(egui::pos2(x, rect.center().y - 9.0), Vec2::new(w, 18.0));
    painter.rect_stroke(r, 9.0, egui::Stroke::new(1.0, color.gamma_multiply(0.6)), egui::StrokeKind::Inside);
    painter.galley(egui::pos2(x + 6.0, rect.center().y - galley.size().y / 2.0), galley, color);
    w
}
