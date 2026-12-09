//! Bounded, cancellable folder walk that never follows junctions/symlinks/reparse points.

use crate::detect::{detect_all, DirInfo};
use crate::model::{path_key, Project, Repo};
use crate::util::read_capped;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct ScanOptions {
    /// Max directory depth below a root (outside repos) and below a repo root (inside repos).
    pub max_depth: usize,
    /// Cap on directory entries listed in total.
    pub max_entries: usize,
    pub max_duration: Duration,
    /// Emit `Progress` every N directories.
    pub progress_every: usize,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            max_depth: 5,
            max_entries: 200_000,
            max_duration: Duration::from_secs(120),
            progress_every: 200,
        }
    }
}

#[derive(Debug, Clone)]
pub enum ScanEvent {
    RepoFound(Repo),
    Progress { dirs_seen: usize },
    Done,
}

#[derive(Debug, Clone, Default)]
pub struct ScanResult {
    pub repos: Vec<Repo>,
    pub dirs_seen: usize,
    pub entries_seen: usize,
    /// Stopped early because of the entry or time cap.
    pub truncated: bool,
    pub cancelled: bool,
    pub elapsed: Duration,
}

const SKIP_DIRS: &[&str] = &[
    "node_modules",
    "bin",
    "obj",
    ".git",
    ".vs",
    ".vscode",
    ".idea",
    ".next",
    ".nuxt",
    ".angular",
    "dist",
    "out",
    "target",
    "artifacts",
    ".venv",
    "venv",
    "__pycache__",
    "coverage",
];

#[cfg(windows)]
fn is_reparse(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x400 != 0
}
#[cfg(not(windows))]
fn is_reparse(meta: &std::fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

#[derive(Default)]
struct Listing {
    files: Vec<String>,
    dirs: Vec<String>,
    count: usize,
}

fn list_dir(dir: &Path) -> Option<Listing> {
    let rd = std::fs::read_dir(dir).ok()?;
    let mut l = Listing::default();
    for e in rd.flatten() {
        l.count += 1;
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if ft.is_dir() {
            // Directory junctions, symlinks and cloud placeholders carry the reparse attribute.
            if e.metadata().map(|m| is_reparse(&m)).unwrap_or(true) {
                continue;
            }
            l.dirs.push(name);
        } else if ft.is_file() {
            l.files.push(name);
        }
    }
    l.dirs.sort_by_key(|n| n.to_ascii_lowercase());
    l.files.sort();
    Some(l)
}

fn name_of(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

fn head_to_branch(head: &str) -> Option<String> {
    let h = head.trim();
    if let Some(r) = h.strip_prefix("ref:") {
        let r = r.trim();
        return Some(r.strip_prefix("refs/heads/").unwrap_or(r).to_string());
    }
    if h.len() >= 7 && h.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(format!("HEAD@{}", &h[..7]));
    }
    None
}

/// (branch, worktree_of) from the `.git` dir or `.git` file of `dir`.
fn git_info(dir: &Path) -> (Option<String>, Option<PathBuf>) {
    let g = dir.join(".git");
    if g.is_dir() {
        return (
            read_capped(&g.join("HEAD")).and_then(|h| head_to_branch(&h)),
            None,
        );
    }
    let Some(text) = read_capped(&g) else {
        return (None, None);
    };
    let Some(line) = text.lines().find_map(|l| l.trim().strip_prefix("gitdir:")) else {
        return (None, None);
    };
    let mut gitdir = PathBuf::from(line.trim());
    if gitdir.is_relative() {
        gitdir = dir.join(gitdir);
    }
    let branch = read_capped(&gitdir.join("HEAD")).and_then(|h| head_to_branch(&h));
    let comps: Vec<Component> = gitdir.components().collect();
    let main = comps.windows(2).position(|w| {
        w[0].as_os_str().eq_ignore_ascii_case(".git")
            && w[1].as_os_str().eq_ignore_ascii_case("worktrees")
    });
    let worktree_of = main.map(|i| {
        comps[..i]
            .iter()
            .map(|c| c.as_os_str())
            .collect::<PathBuf>()
    });
    (branch, worktree_of)
}

fn new_repo(dir: &Path, branch: Option<String>, worktree_of: Option<PathBuf>) -> Repo {
    Repo {
        path: dir.to_path_buf(),
        name: name_of(dir),
        branch,
        worktree_of,
        projects: Vec::new(),
    }
}

struct Walker<'a, F: FnMut(ScanEvent)> {
    opts: &'a ScanOptions,
    cancel: &'a AtomicBool,
    on_event: F,
    start: Instant,
    dirs_seen: usize,
    entries_seen: usize,
    truncated: bool,
    cancelled: bool,
    repos: Vec<Repo>,
    seen: HashSet<String>,
}

impl<F: FnMut(ScanEvent)> Walker<'_, F> {
    fn stopped(&mut self) -> bool {
        if self.cancelled || self.truncated {
            return true;
        }
        if self.cancel.load(Ordering::Relaxed) {
            self.cancelled = true;
        } else if self.entries_seen > self.opts.max_entries
            || self.start.elapsed() > self.opts.max_duration
        {
            self.truncated = true;
        }
        self.cancelled || self.truncated
    }

    fn finish(&mut self, repo: Repo) {
        if self.seen.insert(path_key(&repo.path)) {
            (self.on_event)(ScanEvent::RepoFound(repo.clone()));
            self.repos.push(repo);
        }
    }

    /// `rel`: depth below the current repo root (or below the root when `ctx` is None).
    fn visit(&mut self, dir: &Path, depth: usize, rel: usize, mut ctx: Option<&mut Repo>) {
        if self.stopped() {
            return;
        }
        self.dirs_seen += 1;
        if self.opts.progress_every > 0 && self.dirs_seen.is_multiple_of(self.opts.progress_every) {
            (self.on_event)(ScanEvent::Progress {
                dirs_seen: self.dirs_seen,
            });
        }
        let Some(listing) = list_dir(dir) else { return };
        self.entries_seen += listing.count;

        let name = name_of(dir).to_ascii_lowercase();
        let parent_name = dir
            .parent()
            .map(name_of)
            .unwrap_or_default()
            .to_ascii_lowercase();
        let gp_name = dir
            .parent()
            .and_then(Path::parent)
            .map(name_of)
            .unwrap_or_default()
            .to_ascii_lowercase();

        // Pure containers: `.claude` (only its `worktrees`), `.claude/worktrees`, `.worktrees`.
        let is_container = name == ".worktrees"
            || name == ".claude"
            || (name == "worktrees" && parent_name == ".claude");
        if is_container {
            for sub in &listing.dirs {
                if name == ".claude" && !sub.eq_ignore_ascii_case("worktrees") {
                    continue;
                }
                self.visit(&dir.join(sub), depth + 1, rel + 1, ctx.as_deref_mut());
            }
            return;
        }

        let wt_container_parent: Option<PathBuf> =
            if parent_name == "worktrees" && gp_name == ".claude" {
                dir.ancestors().nth(3).map(Path::to_path_buf)
            } else if parent_name == ".worktrees" {
                dir.ancestors().nth(2).map(Path::to_path_buf)
            } else {
                None
            };
        let has_git =
            listing.dirs.iter().any(|n| n == ".git") || listing.files.iter().any(|n| n == ".git");

        let mut own: Option<Repo> = None;
        if has_git || wt_container_parent.is_some() {
            let (branch, mut wt_of) = if has_git { git_info(dir) } else { (None, None) };
            if wt_of.is_none() {
                wt_of = wt_container_parent.clone();
            }
            own = Some(new_repo(dir, branch, wt_of));
        }

        let repo_root: PathBuf = match (&own, &ctx) {
            (Some(r), _) => r.path.clone(),
            (None, Some(r)) => r.path.clone(),
            (None, None) => dir.to_path_buf(),
        };
        let projects: Vec<Project> = detect_all(&DirInfo {
            path: dir,
            files: &listing.files,
            dirs: &listing.dirs,
            repo_root: &repo_root,
        });
        if own.is_none() && ctx.is_none() {
            if !projects.is_empty() {
                let mut r = new_repo(dir, None, None);
                r.projects = projects;
                own = Some(r);
            }
        } else if let Some(r) = own.as_mut() {
            r.projects.extend(projects);
        } else if let Some(r) = ctx.as_deref_mut() {
            r.projects.extend(projects);
        }

        let in_repo = own.is_some() || ctx.is_some();
        let next_rel = if own.is_some() { 1 } else { rel + 1 };
        let can_descend = if in_repo {
            next_rel <= self.opts.max_depth
        } else {
            depth < self.opts.max_depth
        };
        if can_descend {
            let has_pkg_json = listing.files.iter().any(|f| f == "package.json");
            for sub in &listing.dirs {
                let l = sub.to_ascii_lowercase();
                if SKIP_DIRS.contains(&l.as_str()) || (l == "packages" && !has_pkg_json) {
                    continue;
                }
                let child_ctx = match own.as_mut() {
                    Some(r) => Some(r),
                    None => ctx.as_deref_mut(),
                };
                self.visit(&dir.join(sub), depth + 1, next_rel, child_ctx);
                if self.stopped() {
                    break;
                }
            }
        }
        if let Some(r) = own {
            self.finish(r);
        }
    }
}

/// Walk `roots`, streaming each completed repo through `on_event`.
pub fn scan(
    roots: &[PathBuf],
    opts: &ScanOptions,
    cancel: &AtomicBool,
    on_event: impl FnMut(ScanEvent),
) -> ScanResult {
    let mut w = Walker {
        opts,
        cancel,
        on_event,
        start: Instant::now(),
        dirs_seen: 0,
        entries_seen: 0,
        truncated: false,
        cancelled: false,
        repos: Vec::new(),
        seen: HashSet::new(),
    };
    for root in roots {
        w.visit(root, 0, 0, None);
        if w.stopped() {
            break;
        }
    }
    (w.on_event)(ScanEvent::Done);
    let mut repos = std::mem::take(&mut w.repos);
    repos.sort_by_key(|r| path_key(&r.path));
    ScanResult {
        repos,
        dirs_seen: w.dirs_seen,
        entries_seen: w.entries_seen,
        truncated: w.truncated,
        cancelled: w.cancelled,
        elapsed: w.start.elapsed(),
    }
}
