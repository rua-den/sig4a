//! Data side of the Workspace page: config keys and their (de)serialization, the scan cache file, the
//! background scan runner and the helpers that turn projects into runnable commands. No egui here, so it is
//! unit-testable without a window.

use crate::native::term_state::{render_command, PaneSpec};
use cu_term::ShellKind;
use cu_workspace::{Command, Project, Repo, ScanEvent, ScanOptions};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Config keys.
pub const ROOTS_KEY: &str = "workspace_roots";
pub const OVERRIDES_KEY: &str = "workspace_overrides";
pub const GROUPS_KEY: &str = "workspace_groups";
pub const CLAUDE_PROFILE_KEY: &str = "workspace_claude_profile";

/// File (next to `config.json`) holding the last scan result of every root.
pub const CACHE_FILE: &str = "workspace_scan.json";

/// UI scan limits: bigger than the library default (200k entries) so trees with many repo copies finish.
pub fn ui_scan_options() -> ScanOptions {
    ScanOptions { max_entries: UI_MAX_ENTRIES, max_duration: std::time::Duration::from_secs(300), ..ScanOptions::default() }
}

pub const UI_MAX_ENTRIES: usize = 1_000_000;

type Cfg = serde_json::Map<String, serde_json::Value>;

/// Normalized key for map lookups (case-insensitive, `\` separators, no trailing slash).
pub fn pkey(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").trim_start_matches("\\\\?\\").trim_end_matches('\\').to_lowercase()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CustomCommand {
    pub label: String,
    /// Command line in PowerShell syntax, run as-is in the project folder.
    pub line: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Override {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<CustomCommand>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
}

impl Override {
    pub fn is_default(&self) -> bool {
        self.commands.is_empty() && !self.hidden && !self.pinned
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroupItem {
    /// Project folder.
    pub project: String,
    /// Command id (`Command::id`, or `custom|<label>` for custom commands).
    pub command: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    #[serde(default)]
    pub items: Vec<GroupItem>,
}

pub fn parse_roots(cfg: &Cfg) -> Vec<String> {
    cfg.get(ROOTS_KEY).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
}

pub fn parse_overrides(cfg: &Cfg) -> BTreeMap<String, Override> {
    cfg.get(OVERRIDES_KEY).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
}

pub fn parse_groups(cfg: &Cfg) -> Vec<Group> {
    cfg.get(GROUPS_KEY).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
}

/// Repo path -> remembered profile name.
pub fn parse_claude_profiles(cfg: &Cfg) -> BTreeMap<String, String> {
    cfg.get(CLAUDE_PROFILE_KEY).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
}

/// Config patch for an edited override map (default entries are dropped).
pub fn overrides_patch(mut map: BTreeMap<String, Override>) -> serde_json::Value {
    map.retain(|_, o| !o.is_default());
    serde_json::json!({ OVERRIDES_KEY: map })
}

// ---- scan cache ----

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RootScan {
    pub root: String,
    pub repos: Vec<Repo>,
    pub dirs_seen: usize,
    pub entries_seen: usize,
    pub truncated: bool,
    /// Unix seconds.
    pub scanned_at: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct CacheFile {
    #[serde(default)]
    roots: Vec<RootScan>,
}

pub fn load_cache(dir: &Path) -> Vec<RootScan> {
    std::fs::read_to_string(dir.join(CACHE_FILE)).ok().and_then(|s| serde_json::from_str::<CacheFile>(&s).ok()).map(|c| c.roots).unwrap_or_default()
}

pub fn save_cache(dir: &Path, roots: &[RootScan]) -> bool {
    let Ok(text) = serde_json::to_string(&CacheFile { roots: roots.to_vec() }) else { return false };
    let tmp = dir.join(format!("{CACHE_FILE}.tmp"));
    std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, dir.join(CACHE_FILE)).is_ok()
}

// ---- background scan ----

#[derive(Default)]
pub struct ScanProgress {
    pub dirs_seen: usize,
    pub repos_found: usize,
    pub current_root: String,
    /// Set when the thread finished: results of the roots that completed (cancelled roots are left out).
    pub done: Option<Vec<RootScan>>,
    pub cancelled: bool,
}

pub struct ScanJob {
    pub cancel: Arc<AtomicBool>,
    pub shared: Arc<Mutex<ScanProgress>>,
}

impl ScanJob {
    /// Scan every root in turn on a background thread; `wake` is called on progress.
    pub fn start(roots: Vec<PathBuf>, wake: impl Fn() + Send + 'static) -> ScanJob {
        let cancel = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(Mutex::new(ScanProgress::default()));
        let (c, s) = (cancel.clone(), shared.clone());
        std::thread::spawn(move || {
            let opts = ui_scan_options();
            let mut results = Vec::new();
            let mut base = 0usize;
            for root in roots {
                if c.load(Ordering::Relaxed) {
                    break;
                }
                s.lock().unwrap_or_else(|e| e.into_inner()).current_root = root.to_string_lossy().into_owned();
                let progress = |ev: ScanEvent| {
                    let mut g = s.lock().unwrap_or_else(|e| e.into_inner());
                    match ev {
                        ScanEvent::RepoFound(_) => g.repos_found += 1,
                        ScanEvent::Progress { dirs_seen } => g.dirs_seen = base + dirs_seen,
                        ScanEvent::Done => {}
                    }
                    drop(g);
                    wake();
                };
                let r = cu_workspace::scan(std::slice::from_ref(&root), &opts, &c, progress);
                base += r.dirs_seen;
                if r.cancelled {
                    break;
                }
                results.push(RootScan {
                    root: root.to_string_lossy().into_owned(),
                    repos: r.repos,
                    dirs_seen: r.dirs_seen,
                    entries_seen: r.entries_seen,
                    truncated: r.truncated,
                    scanned_at: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()),
                });
            }
            let mut g = s.lock().unwrap_or_else(|e| e.into_inner());
            g.cancelled = c.load(Ordering::Relaxed);
            g.done = Some(results);
            drop(g);
            wake();
        });
        ScanJob { cancel, shared }
    }
}

// ---- runnable commands ----

/// A command the UI can start: a detected one or a user-defined one.
#[derive(Clone, Debug)]
pub struct RunCmd {
    pub key: String,
    pub label: String,
    pub primary: bool,
    pub cwd: PathBuf,
    pub source: RunSource,
}

#[derive(Clone, Debug)]
pub enum RunSource {
    Detected(Command),
    Custom(String),
}

impl RunCmd {
    /// The line that will be typed into the shell of `kind`.
    pub fn line(&self, kind: ShellKind) -> String {
        match &self.source {
            RunSource::Detected(c) => render_command(kind, c),
            RunSource::Custom(l) => l.clone(),
        }
    }

    pub fn spec(&self, kind: ShellKind, project: &str) -> PaneSpec {
        PaneSpec {
            shell: None,
            title: Some(format!("{} · {project}", self.label)),
            cwd: Some(self.cwd.clone()),
            line: Some(self.line(kind)),
            env: Vec::new(),
            key: Some(self.key.clone()),
        }
    }
}

pub fn custom_key(project: &Path, label: &str) -> String {
    format!("custom|{}|{label}", pkey(project))
}

/// Detected commands followed by the user's custom ones. When the project has no primary command the first
/// custom one does not become primary (Start stays hidden: nothing is guessed).
pub fn project_commands(p: &Project, ov: Option<&Override>) -> Vec<RunCmd> {
    let mut out: Vec<RunCmd> = p
        .commands
        .iter()
        .map(|c| RunCmd { key: c.id.clone(), label: c.label.clone(), primary: c.primary, cwd: c.cwd.clone(), source: RunSource::Detected(c.clone()) })
        .collect();
    if let Some(o) = ov {
        out.extend(o.commands.iter().map(|c| RunCmd {
            key: custom_key(&p.path, &c.label),
            label: c.label.clone(),
            primary: false,
            cwd: p.path.clone(),
            source: RunSource::Custom(c.line.clone()),
        }));
    }
    out
}

/// Resolve a group item against the loaded repos: (project name, command).
pub fn resolve_item(repos: &[&Repo], overrides: &BTreeMap<String, Override>, item: &GroupItem) -> Option<(String, RunCmd)> {
    let want = item.project.to_lowercase().replace('/', "\\");
    for r in repos {
        for p in &r.projects {
            if pkey(&p.path) == want {
                let cmds = project_commands(p, overrides.get(&pkey(&p.path)));
                if let Some(c) = cmds.into_iter().find(|c| c.key == item.command) {
                    return Some((p.name.clone(), c));
                }
            }
        }
    }
    None
}

/// Claude profile as the button menu lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileChoice {
    pub name: String,
    pub path: PathBuf,
}

/// Profiles from config (`profiles`), else detected under the home folder. Only paths are used.
pub fn claude_profiles(cfg: &Cfg, home: &Path) -> Vec<ProfileChoice> {
    let mut list = cu_core::config::profiles(cfg);
    if list.is_empty() {
        list = cu_core::config::detect_profiles(home);
    }
    list.into_iter().map(|p| ProfileChoice { name: p.name, path: PathBuf::from(p.path) }).collect()
}

/// Which profile the one-click Claude button uses: the remembered one when it still exists, else the first.
pub fn default_profile<'a>(profiles: &'a [ProfileChoice], remembered: Option<&str>) -> Option<&'a ProfileChoice> {
    remembered.and_then(|n| profiles.iter().find(|p| p.name == n)).or_else(|| profiles.first())
}

/// Pane for `claude` in `repo` under `profile` (`None` = the default profile).
pub fn claude_spec(repo: &Path, profile: Option<&ProfileChoice>, home: &Path, kind: ShellKind) -> PaneSpec {
    let cmd = cu_workspace::claude_command_with_home(repo, profile.map(|p| p.path.as_path()), Some(home));
    PaneSpec {
        shell: None,
        title: Some(format!("claude · {}", profile.map_or("default", |p| p.name.as_str()))),
        cwd: Some(repo.to_path_buf()),
        line: Some(render_command(kind, &cmd)),
        env: Vec::new(),
        key: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cu_workspace::ProjectKind;

    fn project(name: &str, path: &str) -> Project {
        Project {
            kind: ProjectKind::Dotnet,
            name: name.into(),
            path: PathBuf::from(path),
            commands: vec![Command {
                id: format!("{path}|run"),
                label: "dotnet run".into(),
                program: "dotnet".into(),
                args: vec!["run".into()],
                cwd: PathBuf::from(path),
                env: vec![],
                primary: true,
            }],
            notes: None,
        }
    }

    #[test]
    fn config_round_trip_of_roots_overrides_groups_profiles() {
        let mut ov = BTreeMap::new();
        ov.insert(
            pkey(Path::new("C:\\Src\\App")),
            Override { commands: vec![CustomCommand { label: "seed".into(), line: "npm run seed".into() }], hidden: false, pinned: true },
        );
        ov.insert("c:\\gone".into(), Override::default()); // dropped by the patch
        let groups = vec![Group { name: "dev".into(), items: vec![GroupItem { project: "c:\\src\\app".into(), command: "x".into() }] }];
        let mut profiles = BTreeMap::new();
        profiles.insert("c:\\src\\app".to_owned(), "work".to_owned());
        let mut cfg = serde_json::Map::new();
        cfg.insert(ROOTS_KEY.into(), serde_json::json!(["C:\\Src", "D:\\Other"]));
        let patch = overrides_patch(ov);
        cfg.insert(OVERRIDES_KEY.into(), patch[OVERRIDES_KEY].clone());
        cfg.insert(GROUPS_KEY.into(), serde_json::to_value(&groups).unwrap());
        cfg.insert(CLAUDE_PROFILE_KEY.into(), serde_json::to_value(&profiles).unwrap());
        // through a string, like the config file
        let cfg: Cfg = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
        assert_eq!(parse_roots(&cfg), vec!["C:\\Src", "D:\\Other"]);
        let back = parse_overrides(&cfg);
        assert_eq!(back.len(), 1);
        assert!(back["c:\\src\\app"].pinned && back["c:\\src\\app"].commands[0].line == "npm run seed");
        assert_eq!(parse_groups(&cfg), groups);
        assert_eq!(parse_claude_profiles(&cfg), profiles);
        assert!(parse_roots(&serde_json::Map::new()).is_empty());
    }

    #[test]
    fn cache_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let rs = RootScan {
            root: "C:\\Src".into(),
            repos: vec![Repo { path: "C:\\Src\\a".into(), name: "a".into(), branch: Some("main".into()), worktree_of: None, projects: vec![project("App", "C:\\Src\\a\\App")] }],
            dirs_seen: 10,
            entries_seen: 99,
            truncated: true,
            scanned_at: 5,
        };
        assert!(save_cache(dir.path(), std::slice::from_ref(&rs)));
        assert_eq!(load_cache(dir.path()), vec![rs]);
        assert!(load_cache(&dir.path().join("none")).is_empty());
    }

    #[test]
    fn custom_commands_and_group_resolution() {
        let repo = Repo { path: "C:\\Src\\a".into(), name: "a".into(), branch: None, worktree_of: None, projects: vec![project("App", "C:\\Src\\a\\App")] };
        let mut ov = BTreeMap::new();
        ov.insert(pkey(Path::new("C:\\Src\\a\\App")), Override { commands: vec![CustomCommand { label: "seed".into(), line: "npm run seed".into() }], ..Override::default() });
        let cmds = project_commands(&repo.projects[0], ov.get(&pkey(&repo.projects[0].path)));
        assert_eq!(cmds.len(), 2);
        assert!(cmds[0].primary && !cmds[1].primary);
        assert_eq!(cmds[0].line(ShellKind::Pwsh), "dotnet run");
        let item = GroupItem { project: "C:/Src/a/App".into(), command: custom_key(&repo.projects[0].path, "seed") };
        let (name, c) = resolve_item(&[&repo], &ov, &item).unwrap();
        assert_eq!(name, "App");
        assert_eq!(c.line(ShellKind::Pwsh), "npm run seed");
        assert!(resolve_item(&[&repo], &ov, &GroupItem { project: "C:\\none".into(), command: "x".into() }).is_none());
    }

    #[test]
    fn claude_command_env_for_default_and_custom_profile() {
        let home = PathBuf::from("C:\\Users\\tester");
        let repo = PathBuf::from("C:\\Src\\a");
        let default = ProfileChoice { name: "default (desktop)".into(), path: home.join(".claude") };
        let custom = ProfileChoice { name: "work".into(), path: home.join("claude-profiles").join("work") };
        let d = claude_spec(&repo, Some(&default), &home, ShellKind::Pwsh);
        assert_eq!(d.title.as_deref(), Some("claude · default (desktop)"));
        assert_eq!(d.line.as_deref(), Some("Remove-Item Env:CLAUDE_CONFIG_DIR -ErrorAction SilentlyContinue; claude"));
        assert_eq!(d.cwd.as_deref(), Some(repo.as_path()));
        let c = claude_spec(&repo, Some(&custom), &home, ShellKind::Pwsh);
        assert_eq!(c.title.as_deref(), Some("claude · work"));
        assert_eq!(c.line.as_deref(), Some("$env:CLAUDE_CONFIG_DIR = 'C:\\Users\\tester\\claude-profiles\\work'; claude"));
        let none = claude_spec(&repo, None, &home, ShellKind::Pwsh);
        assert_eq!(none.title.as_deref(), Some("claude · default"));
        let list = vec![default.clone(), custom.clone()];
        assert_eq!(default_profile(&list, Some("work")), Some(&custom));
        assert_eq!(default_profile(&list, Some("gone")), Some(&default));
        assert_eq!(default_profile(&[], None), None);
    }
}
