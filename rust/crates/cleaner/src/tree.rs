//! Read-only directory-size tree (TreeSize style). No function in this module writes, moves or
//! deletes anything: it only enumerates directories through an [`FsView`] and adds up byte counts.
//!
//! Sizes are logical file lengths (what Explorer shows as "Size"), not on-disk allocation. Reparse
//! points (junctions, symlinks, OneDrive placeholders) are never followed, so nothing is counted twice.

use crate::fs::{display, is_removable, is_unc, path_contains, strip_verbatim, REPARSE_POINT};
use crate::model::FsView;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};

/// Directory budget so a runaway tree cannot exhaust memory. Roughly 100 bytes per directory node.
pub const DEFAULT_TREE_MAX_DIRS: usize = 5_000_000;
/// Heaviest individual files kept for the "big files" list.
pub const TREE_TOP_FILES: usize = 20;
const MAX_ERRORS: usize = 50;

#[derive(Debug, Clone)]
pub struct TreeOptions {
    pub roots: Vec<PathBuf>,
    pub max_dirs: usize,
    /// Worker threads walking directories in parallel (clamped to 1..=16).
    pub threads: usize,
}

/// Live counters the caller can poll while [`scan_tree`] runs, plus a cancel flag it can set.
#[derive(Debug, Default)]
pub struct TreeProgress {
    pub dirs: AtomicU64,
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    pub cancel: AtomicBool,
}

/// One directory. `size` / `total_files` include every descendant; `own_*` count only the files
/// that sit directly inside this directory. A child always has a larger index than its parent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeNode {
    /// Folder name; for a root node the full root path.
    pub name: String,
    pub parent: Option<u32>,
    pub children: Vec<u32>,
    pub size: u64,
    pub own_bytes: u64,
    pub own_files: u64,
    pub total_files: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BigFile {
    pub path: String,
    pub size: u64,
}

#[derive(Debug, Clone, Default)]
pub struct Tree {
    pub nodes: Vec<TreeNode>,
    pub roots: Vec<u32>,
    /// Heaviest files, size descending then path ascending, at most [`TREE_TOP_FILES`].
    pub top_files: Vec<BigFile>,
    pub errors: Vec<String>,
    /// Entries skipped: reparse points and directories that could not be read.
    pub skipped: usize,
    /// The directory budget was reached; sizes are lower bounds.
    pub truncated: bool,
    pub cancelled: bool,
}

impl Tree {
    pub fn total(&self) -> u64 {
        self.roots
            .iter()
            .filter_map(|&r| self.nodes.get(r as usize))
            .fold(0u64, |sum, n| sum.saturating_add(n.size))
    }

    /// Full path of a node, rebuilt from its ancestors.
    pub fn path(&self, id: u32) -> Option<PathBuf> {
        let mut names = Vec::new();
        let mut cur = Some(id);
        while let Some(i) = cur {
            let node = self.nodes.get(i as usize)?;
            names.push(node.name.as_str());
            cur = node.parent;
        }
        let mut iter = names.into_iter().rev();
        let mut out = PathBuf::from(iter.next()?);
        for part in iter {
            out.push(part);
        }
        Some(out)
    }

    /// Remove a non-root node after its folder was recycled: unlink it from its parent, subtract
    /// its size and file count from every ancestor, and drop big files that lived under it.
    /// Its node stays in `nodes` (ids stay stable) but is no longer reachable. Returns false for
    /// roots, unknown ids and nodes already detached.
    pub fn detach(&mut self, id: u32) -> bool {
        let Some(node) = self.nodes.get(id as usize) else { return false };
        let Some(parent) = node.parent else { return false };
        let (size, files) = (node.size, node.total_files);
        let Some(path) = self.path(id) else { return false };
        let siblings = &mut self.nodes[parent as usize].children;
        let Some(pos) = siblings.iter().position(|&c| c == id) else { return false };
        siblings.remove(pos);
        let mut cur = Some(parent);
        while let Some(i) = cur {
            let n = &mut self.nodes[i as usize];
            n.size = n.size.saturating_sub(size);
            n.total_files = n.total_files.saturating_sub(files);
            cur = n.parent;
        }
        self.top_files.retain(|f| !path_contains(&path, Path::new(&f.path)));
        true
    }

    /// True when `id` is still reachable from a root (not removed by [`Tree::detach`]).
    pub fn is_attached(&self, id: u32) -> bool {
        let mut cur = id;
        loop {
            let Some(node) = self.nodes.get(cur as usize) else { return false };
            match node.parent {
                None => return self.roots.contains(&cur),
                Some(p) => {
                    if !self.nodes.get(p as usize).is_some_and(|n| n.children.contains(&cur)) {
                        return false;
                    }
                    cur = p;
                }
            }
        }
    }

    /// Child ids of `id`, or the roots when `None`, heaviest first (ties by name).
    pub fn children_by_size(&self, id: Option<u32>) -> Vec<u32> {
        let mut ids = match id {
            Some(i) => self.nodes.get(i as usize).map(|n| n.children.clone()).unwrap_or_default(),
            None => self.roots.clone(),
        };
        ids.sort_by(|&a, &b| {
            let (na, nb) = (&self.nodes[a as usize], &self.nodes[b as usize]);
            nb.size.cmp(&na.size).then_with(|| na.name.to_lowercase().cmp(&nb.name.to_lowercase()))
        });
        ids
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Queue {
    tasks: Vec<(u32, PathBuf)>,
    active: usize,
    stop: bool,
}

#[derive(Default)]
struct Meta {
    errors: Vec<String>,
    skipped: usize,
    truncated: bool,
    top: Vec<BigFile>,
}

struct Shared<'a> {
    fs: &'a dyn FsView,
    max_dirs: u64,
    progress: &'a TreeProgress,
    queue: Mutex<Queue>,
    cv: Condvar,
    nodes: Mutex<Vec<TreeNode>>,
    meta: Mutex<Meta>,
    /// Smallest size currently in the full top list; files not larger are never considered.
    top_floor: AtomicU64,
}

/// Validate a root for a view-only size scan. Only reading is involved, so there is no forbidden
/// list: the caller may inspect any local fixed drive. UNC, reparse, removable and missing paths
/// are still refused.
fn validated_root(raw: &Path, fs: &dyn FsView) -> Result<PathBuf, String> {
    if !raw.is_absolute() {
        return Err(format!("invalid root '{}': root is not absolute", display(raw)));
    }
    if is_unc(raw) {
        return Err(format!("invalid root '{}': UNC paths are not scanned", display(raw)));
    }
    if crate::has_reparse_component(raw, fs) {
        return Err(format!("invalid root '{}': reparse points are not scanned", display(raw)));
    }
    let canonical = std::fs::canonicalize(raw).ok().map(|p| strip_verbatim(&p));
    let path = canonical.clone().unwrap_or_else(|| raw.to_path_buf());
    let Some(attrs) = fs.attrs(&path) else {
        return Err(format!("invalid root '{}': path is missing or unreadable", display(&path)));
    };
    if attrs & REPARSE_POINT != 0 {
        return Err(format!("invalid root '{}': reparse points are not scanned", display(&path)));
    }
    if fs.is_real_fs() && canonical.is_some() && is_removable(&path) {
        return Err(format!("invalid root '{}': removable media is not scanned", display(&path)));
    }
    Ok(path)
}

pub fn scan_tree(opts: &TreeOptions, fs: &dyn FsView, progress: &TreeProgress) -> Tree {
    let mut errors = Vec::new();
    let mut validated = Vec::new();
    for raw in &opts.roots {
        match validated_root(raw, fs) {
            Ok(p) => validated.push(p),
            Err(e) => errors.push(e),
        }
    }
    let mut nodes: Vec<TreeNode> = Vec::new();
    let mut roots = Vec::new();
    let mut tasks = Vec::new();
    for (i, root) in validated.iter().enumerate() {
        // A root nested in another (or listed twice) would be counted twice.
        let covered = validated.iter().enumerate().any(|(j, other)| {
            i != j && path_contains(other, root) && (j < i || !path_contains(root, other))
        });
        if covered {
            continue;
        }
        let id = nodes.len() as u32;
        nodes.push(new_node(display(root), None));
        roots.push(id);
        tasks.push((id, root.clone()));
    }

    let shared = Shared {
        fs,
        max_dirs: opts.max_dirs.max(1) as u64,
        progress,
        queue: Mutex::new(Queue { tasks, active: 0, stop: false }),
        cv: Condvar::new(),
        nodes: Mutex::new(nodes),
        meta: Mutex::new(Meta { errors, ..Meta::default() }),
        top_floor: AtomicU64::new(0),
    };
    let threads = opts.threads.clamp(1, 16);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| worker(&shared));
        }
    });

    let cancelled = progress.cancel.load(Ordering::Relaxed);
    let mut nodes = shared.nodes.into_inner().unwrap_or_else(|e| e.into_inner());
    let meta = shared.meta.into_inner().unwrap_or_else(|e| e.into_inner());
    for n in nodes.iter_mut() {
        n.size = n.own_bytes;
        n.total_files = n.own_files;
    }
    for i in (0..nodes.len()).rev() {
        if let Some(p) = nodes[i].parent {
            let (size, files) = (nodes[i].size, nodes[i].total_files);
            let parent = &mut nodes[p as usize];
            parent.size = parent.size.saturating_add(size);
            parent.total_files = parent.total_files.saturating_add(files);
        }
    }
    let mut top_files = meta.top;
    top_files.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    top_files.truncate(TREE_TOP_FILES);
    Tree {
        nodes,
        roots,
        top_files,
        errors: meta.errors,
        skipped: meta.skipped,
        truncated: meta.truncated,
        cancelled,
    }
}

fn new_node(name: String, parent: Option<u32>) -> TreeNode {
    TreeNode {
        name,
        parent,
        children: Vec::new(),
        size: 0,
        own_bytes: 0,
        own_files: 0,
        total_files: 0,
    }
}

fn worker(sh: &Shared<'_>) {
    loop {
        let task = {
            let mut q = lock(&sh.queue);
            loop {
                if q.stop || sh.progress.cancel.load(Ordering::Relaxed) {
                    q.stop = true;
                    sh.cv.notify_all();
                    return;
                }
                if let Some(t) = q.tasks.pop() {
                    q.active += 1;
                    break t;
                }
                if q.active == 0 {
                    sh.cv.notify_all();
                    return;
                }
                q = sh.cv.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        process(sh, task);
        let mut q = lock(&sh.queue);
        q.active -= 1;
        if q.active == 0 || q.stop {
            sh.cv.notify_all();
        }
    }
}

fn stop_all(sh: &Shared<'_>) {
    lock(&sh.queue).stop = true;
    sh.cv.notify_all();
}

fn process(sh: &Shared<'_>, (id, path): (u32, PathBuf)) {
    if sh.progress.dirs.fetch_add(1, Ordering::Relaxed) >= sh.max_dirs {
        lock(&sh.meta).truncated = true;
        stop_all(sh);
        return;
    }
    let entries = match sh.fs.entries(&path) {
        Ok(e) => e,
        Err(error) => {
            let mut meta = lock(&sh.meta);
            meta.skipped += 1;
            if meta.errors.len() < MAX_ERRORS {
                meta.errors.push(format!("cannot read '{}': {error}", display(&path)));
            }
            return;
        }
    };
    let (mut own_bytes, mut own_files, mut skipped) = (0u64, 0u64, 0usize);
    let mut subdirs: Vec<(String, PathBuf)> = Vec::new();
    let mut big: Vec<BigFile> = Vec::new();
    let floor = sh.top_floor.load(Ordering::Relaxed);
    for e in entries {
        if e.attrs & REPARSE_POINT != 0 {
            skipped += 1;
        } else if e.is_dir {
            subdirs.push((e.name, e.path));
        } else {
            own_bytes = own_bytes.saturating_add(e.len);
            own_files += 1;
            if e.len > floor {
                big.push(BigFile { path: display(&e.path), size: e.len });
            }
        }
    }
    sh.progress.files.fetch_add(own_files, Ordering::Relaxed);
    sh.progress.bytes.fetch_add(own_bytes, Ordering::Relaxed);

    if skipped > 0 || !big.is_empty() {
        let mut meta = lock(&sh.meta);
        meta.skipped += skipped;
        if !big.is_empty() {
            meta.top.append(&mut big);
            meta.top.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
            meta.top.truncate(TREE_TOP_FILES);
            if meta.top.len() >= TREE_TOP_FILES {
                if let Some(last) = meta.top.last() {
                    sh.top_floor.store(last.size, Ordering::Relaxed);
                }
            }
        }
    }

    let mut new_tasks = Vec::with_capacity(subdirs.len());
    {
        let mut nodes = lock(&sh.nodes);
        nodes[id as usize].own_bytes = own_bytes;
        nodes[id as usize].own_files = own_files;
        for (name, child_path) in subdirs {
            let child = nodes.len() as u32;
            nodes.push(new_node(name, Some(id)));
            nodes[id as usize].children.push(child);
            new_tasks.push((child, child_path));
        }
    }
    if !new_tasks.is_empty() {
        lock(&sh.queue).tasks.extend(new_tasks);
        sh.cv.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::EntryInfo;
    use std::collections::HashMap;
    use std::io;

    #[derive(Default)]
    struct Mem {
        dirs: HashMap<PathBuf, Vec<EntryInfo>>,
        reparse: Vec<PathBuf>,
    }

    impl Mem {
        fn dir(&mut self, p: &str) -> &mut Self {
            self.dirs.entry(PathBuf::from(p)).or_default();
            if let Some(parent) = Path::new(p).parent().filter(|x| !x.as_os_str().is_empty()) {
                if self.dirs.contains_key(parent) {
                    let name = Path::new(p).file_name().unwrap().to_string_lossy().into_owned();
                    self.dirs.get_mut(parent).unwrap().push(EntryInfo {
                        name,
                        path: PathBuf::from(p),
                        is_dir: true,
                        attrs: 0,
                        len: 0,
                        modified: None,
                    });
                }
            }
            self
        }
        fn file(&mut self, dir: &str, name: &str, len: u64) -> &mut Self {
            self.dirs.get_mut(Path::new(dir)).unwrap().push(EntryInfo {
                name: name.into(),
                path: Path::new(dir).join(name),
                is_dir: false,
                attrs: 0,
                len,
                modified: None,
            });
            self
        }
        fn link(&mut self, dir: &str, name: &str) -> &mut Self {
            let path = Path::new(dir).join(name);
            self.dirs.get_mut(Path::new(dir)).unwrap().push(EntryInfo {
                name: name.into(),
                path: path.clone(),
                is_dir: true,
                attrs: REPARSE_POINT,
                len: 0,
                modified: None,
            });
            self.reparse.push(path);
            self
        }
    }

    impl FsView for Mem {
        fn entries(&self, dir: &Path) -> io::Result<Vec<EntryInfo>> {
            self.dirs
                .get(dir)
                .cloned()
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "missing"))
        }
        fn attrs(&self, path: &Path) -> Option<u32> {
            if self.reparse.iter().any(|p| p == path) {
                Some(REPARSE_POINT)
            } else if self.dirs.contains_key(path) {
                Some(0)
            } else {
                None
            }
        }
    }

    fn opts(roots: &[&str]) -> TreeOptions {
        TreeOptions {
            roots: roots.iter().map(PathBuf::from).collect(),
            max_dirs: 1000,
            threads: 4,
        }
    }

    fn sample() -> Mem {
        let mut m = Mem::default();
        m.dir(r"D:\t");
        m.dir(r"D:\t\a");
        m.dir(r"D:\t\a\deep");
        m.dir(r"D:\t\b");
        m.file(r"D:\t", "root.bin", 10);
        m.file(r"D:\t\a", "a1", 100);
        m.file(r"D:\t\a\deep", "d1", 1000);
        m.file(r"D:\t\a\deep", "d2", 2000);
        m.file(r"D:\t\b", "b1", 50);
        m
    }

    #[test]
    fn sizes_aggregate_up_the_tree() {
        let m = sample();
        let t = scan_tree(&opts(&[r"D:\t"]), &m, &TreeProgress::default());
        assert_eq!(t.roots.len(), 1);
        assert_eq!(t.total(), 3160);
        let root = &t.nodes[t.roots[0] as usize];
        assert_eq!(root.own_bytes, 10);
        assert_eq!(root.total_files, 5);
        let kids = t.children_by_size(Some(t.roots[0]));
        let names: Vec<&str> = kids.iter().map(|&i| t.nodes[i as usize].name.as_str()).collect();
        assert_eq!(names, ["a", "b"], "heaviest first");
        assert_eq!(t.nodes[kids[0] as usize].size, 3100);
        assert_eq!(t.path(kids[0]).unwrap(), PathBuf::from(r"D:\t\a"));
        assert!(!t.truncated && !t.cancelled);
    }

    #[test]
    fn top_files_are_sorted_heaviest_first() {
        let m = sample();
        let t = scan_tree(&opts(&[r"D:\t"]), &m, &TreeProgress::default());
        let sizes: Vec<u64> = t.top_files.iter().map(|f| f.size).collect();
        assert_eq!(sizes, [2000, 1000, 100, 50, 10]);
    }

    #[test]
    fn reparse_points_are_skipped_not_followed() {
        let mut m = sample();
        m.link(r"D:\t", "jump");
        let t = scan_tree(&opts(&[r"D:\t"]), &m, &TreeProgress::default());
        assert_eq!(t.total(), 3160);
        assert_eq!(t.skipped, 1);
    }

    #[test]
    fn nested_and_duplicate_roots_are_counted_once() {
        let m = sample();
        let t = scan_tree(&opts(&[r"D:\t", r"D:\t\a", r"D:\t"]), &m, &TreeProgress::default());
        assert_eq!(t.roots.len(), 1);
        assert_eq!(t.total(), 3160);
    }

    #[test]
    fn invalid_roots_are_reported_not_scanned() {
        let m = sample();
        let t = scan_tree(&opts(&["relative", r"D:\missing"]), &m, &TreeProgress::default());
        assert!(t.roots.is_empty());
        assert_eq!(t.errors.len(), 2);
    }

    #[test]
    fn directory_budget_marks_result_truncated() {
        let m = sample();
        let mut o = opts(&[r"D:\t"]);
        o.max_dirs = 2;
        let t = scan_tree(&o, &m, &TreeProgress::default());
        assert!(t.truncated);
        assert!(t.total() <= 3160);
    }

    #[test]
    fn cancel_before_start_returns_empty_totals() {
        let m = sample();
        let p = TreeProgress::default();
        p.cancel.store(true, Ordering::Relaxed);
        let t = scan_tree(&opts(&[r"D:\t"]), &m, &p);
        assert!(t.cancelled);
        assert_eq!(t.total(), 0);
    }

    #[test]
    fn detach_subtracts_sizes_and_unlinks_the_branch() {
        let m = sample();
        let mut t = scan_tree(&opts(&[r"D:\t"]), &m, &TreeProgress::default());
        let root = t.roots[0];
        let a = t.children_by_size(Some(root))[0];
        let deep = t.children_by_size(Some(a))[0];
        assert!(!t.detach(root), "roots cannot be detached");
        assert!(t.detach(deep));
        assert!(!t.detach(deep), "second detach is a no-op");
        assert!(!t.is_attached(deep) && t.is_attached(a));
        assert_eq!(t.nodes[a as usize].size, 100);
        assert_eq!(t.total(), 160);
        assert_eq!(t.nodes[root as usize].total_files, 3);
        let sizes: Vec<u64> = t.top_files.iter().map(|f| f.size).collect();
        assert_eq!(sizes, [100, 50, 10], "big files under the branch are gone");
    }

    #[test]
    fn progress_counts_dirs_files_and_bytes() {
        let m = sample();
        let p = TreeProgress::default();
        scan_tree(&opts(&[r"D:\t"]), &m, &p);
        assert_eq!(p.dirs.load(Ordering::Relaxed), 4);
        assert_eq!(p.files.load(Ordering::Relaxed), 5);
        assert_eq!(p.bytes.load(Ordering::Relaxed), 3160);
    }
}
