//! Shared terminal state of the native dashboard: the session manager, the pane layout tree and the
//! "which command runs in which pane" bookkeeping. It is owned by `NativeApp` and handed to every page through
//! `PageCx::term`, so the Workspace page can open panes that the Terminal page draws.
//!
//! Layout model: a tree of splits whose leaves are panes. Presets (`rows x cols`) build a regular grid of
//! panes; "split right/down" splits the focused leaf. A pane without a session is an empty slot (or a restored
//! pane that waits for a click before it runs its command). When a new terminal is opened and no slot is
//! empty, the focused pane is split (side by side when it is wide, stacked when it is tall), i.e. the grid
//! grows instead of hiding panes in tabs. Applying a smaller preset than the number of panes adds rows.

use cu_term::{default_shell, detect_shells, DetectedShell, SessionManager, SessionState, ShellKind, SpawnOptions};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

pub type PaneId = u64;

/// Config key: saved layouts (`[SavedLayout]`).
pub const LAYOUTS_KEY: &str = "terminal_layouts";

/// `rows x cols` grid presets offered in the toolbar.
pub const PRESETS: [(usize, usize); 6] = [(1, 1), (1, 2), (2, 1), (2, 2), (2, 3), (3, 3)];

pub fn preset_label((rows, cols): (usize, usize)) -> String {
    format!("{rows}x{cols}")
}

/// Smallest preset that fits `n` panes (more than 9 grow extra rows of the 3x3 grid).
pub fn fit_preset(n: usize) -> (usize, usize) {
    PRESETS.iter().copied().find(|(r, c)| r * c >= n).unwrap_or((n.div_ceil(3), 3))
}

pub fn shell_key(kind: ShellKind) -> &'static str {
    match kind {
        ShellKind::Pwsh => "pwsh",
        ShellKind::WindowsPowerShell => "powershell",
        ShellKind::Cmd => "cmd",
        ShellKind::GitBash => "gitbash",
    }
}

pub fn shell_from_key(key: &str) -> Option<ShellKind> {
    [ShellKind::Pwsh, ShellKind::WindowsPowerShell, ShellKind::Cmd, ShellKind::GitBash].into_iter().find(|k| shell_key(*k) == key)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dir {
    /// Children side by side.
    Horizontal,
    /// Children stacked.
    Vertical,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Leaf(PaneId),
    Split { dir: Dir, ratios: Vec<f32>, children: Vec<Node> },
}

pub const MIN_RATIO: f32 = 0.08;

impl Node {
    pub fn leaves(&self) -> Vec<PaneId> {
        match self {
            Node::Leaf(id) => vec![*id],
            Node::Split { children, .. } => children.iter().flat_map(Node::leaves).collect(),
        }
    }

    /// Regular grid; `ids.len()` must equal `rows * cols`.
    pub fn grid(rows: usize, cols: usize, ids: &[PaneId]) -> Node {
        debug_assert_eq!(ids.len(), rows * cols);
        let row_nodes: Vec<Node> = (0..rows)
            .map(|r| {
                let cells: Vec<Node> = (0..cols).map(|c| Node::Leaf(ids[r * cols + c])).collect();
                if cols == 1 { cells.into_iter().next().unwrap() } else { Node::even(Dir::Horizontal, cells) }
            })
            .collect();
        if rows == 1 { row_nodes.into_iter().next().unwrap() } else { Node::even(Dir::Vertical, row_nodes) }
    }

    fn even(dir: Dir, children: Vec<Node>) -> Node {
        let n = children.len() as f32;
        Node::Split { dir, ratios: vec![1.0 / n; children.len()], children }
    }

    /// Replace `Leaf(target)` by a split holding it and `new`. `false` when `target` is not in the tree.
    pub fn split(&mut self, target: PaneId, dir: Dir, new: PaneId) -> bool {
        match self {
            Node::Leaf(id) if *id == target => {
                *self = Node::even(dir, vec![Node::Leaf(target), Node::Leaf(new)]);
                true
            }
            Node::Leaf(_) => false,
            Node::Split { children, .. } => children.iter_mut().any(|c| c.split(target, dir, new)),
        }
    }

    /// Remove a leaf, collapsing splits that end up with one child. `None` when the tree becomes empty.
    pub fn remove(self, target: PaneId) -> Option<Node> {
        match self {
            Node::Leaf(id) => (id != target).then_some(Node::Leaf(id)),
            Node::Split { dir, ratios, children } => {
                let mut kept = Vec::new();
                let mut kept_ratios = Vec::new();
                for (child, r) in children.into_iter().zip(ratios) {
                    if let Some(c) = child.remove(target) {
                        kept.push(c);
                        kept_ratios.push(r);
                    }
                }
                match kept.len() {
                    0 => None,
                    1 => kept.into_iter().next(),
                    _ => {
                        let sum: f32 = kept_ratios.iter().sum();
                        for r in &mut kept_ratios {
                            *r /= sum;
                        }
                        Some(Node::Split { dir, ratios: kept_ratios, children: kept })
                    }
                }
            }
        }
    }
}

/// Pixel rects of every leaf inside `rect`, with `gap` between siblings.
#[allow(dead_code)] // layout math helper exercised by tests
pub fn leaf_rects(node: &Node, rect: egui::Rect, gap: f32, out: &mut Vec<(PaneId, egui::Rect)>) {
    match node {
        Node::Leaf(id) => out.push((*id, rect)),
        Node::Split { dir, ratios, children } => {
            for (child, r) in children.iter().zip(child_rects(*dir, ratios, rect, gap)) {
                leaf_rects(child, r, gap, out);
            }
        }
    }
}

/// Rects of the children of one split.
pub fn child_rects(dir: Dir, ratios: &[f32], rect: egui::Rect, gap: f32) -> Vec<egui::Rect> {
    let n = ratios.len();
    let total = match dir {
        Dir::Horizontal => rect.width(),
        Dir::Vertical => rect.height(),
    } - gap * (n.saturating_sub(1)) as f32;
    let mut pos = match dir {
        Dir::Horizontal => rect.left(),
        Dir::Vertical => rect.top(),
    };
    ratios
        .iter()
        .map(|r| {
            let len = (total * r).max(0.0);
            let child = match dir {
                Dir::Horizontal => egui::Rect::from_min_size(egui::pos2(pos, rect.top()), egui::vec2(len, rect.height())),
                Dir::Vertical => egui::Rect::from_min_size(egui::pos2(rect.left(), pos), egui::vec2(rect.width(), len)),
            };
            pos += len + gap;
            child
        })
        .collect()
}

/// What a pane runs (also what Restart re-runs and what a saved layout stores).
#[derive(Clone, Debug, PartialEq)]
pub struct PaneSpec {
    pub shell: Option<ShellKind>,
    pub title: Option<String>,
    pub cwd: Option<PathBuf>,
    /// Command line in the target shell's syntax; `None` = interactive shell.
    pub line: Option<String>,
    pub env: Vec<(String, String)>,
    /// Stable key (a project command id) used to show "running" in the Workspace page.
    pub key: Option<String>,
}

impl PaneSpec {
    pub fn shell_only() -> Self {
        PaneSpec { shell: None, title: None, cwd: None, line: None, env: Vec::new(), key: None }
    }
}

#[derive(Clone, Debug)]
pub struct Pane {
    pub id: PaneId,
    pub session: Option<u64>,
    pub spec: Option<PaneSpec>,
}

// ---- saved layouts ----

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedPane {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t")]
pub enum SavedNode {
    #[serde(rename = "leaf")]
    Leaf { pane: Option<SavedPane> },
    #[serde(rename = "split")]
    Split { dir: Dir, ratios: Vec<f32>, children: Vec<SavedNode> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedLayout {
    pub name: String,
    pub root: SavedNode,
}

pub fn parse_layouts(cfg: &serde_json::Map<String, serde_json::Value>) -> Vec<SavedLayout> {
    cfg.get(LAYOUTS_KEY).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
}

// ---- the state ----

pub struct TermState {
    pub mgr: SessionManager,
    pub shells: Vec<DetectedShell>,
    pub default_shell: DetectedShell,
    pub panes: Vec<Pane>,
    next_pane: PaneId,
    pub root: Node,
    pub focused: Option<PaneId>,
    pub maximized: Option<PaneId>,
    /// Ask the pane's terminal widget to take keyboard focus on the next draw.
    pub want_focus: Option<PaneId>,
    /// Pane rects of the last drawn frame (for Alt+arrow focus moves and split direction).
    pub last_rects: Vec<(PaneId, egui::Rect)>,
    /// A page asked to quit for good (the shell kills sessions and closes).
    pub quit: bool,
    /// Spawner injection for tests: run this line instead of the pane's own command (the spec keeps the real one).
    pub line_override: Option<String>,
    ctx: Arc<OnceLock<egui::Context>>,
}

impl TermState {
    pub fn new() -> Self {
        Self::with_shells(detect_shells(), default_shell())
    }

    /// Explicit shell list (tests use cmd so nothing depends on PowerShell being installed).
    pub fn with_shells(shells: Vec<DetectedShell>, default: DetectedShell) -> Self {
        let ctx: Arc<OnceLock<egui::Context>> = Arc::new(OnceLock::new());
        let notify = ctx.clone();
        let mgr = SessionManager::new(Box::new(move || {
            if let Some(c) = notify.get() {
                c.request_repaint();
            }
        }));
        let mut s = TermState {
            mgr,
            shells,
            default_shell: default,
            panes: Vec::new(),
            next_pane: 1,
            root: Node::Leaf(0),
            focused: None,
            maximized: None,
            want_focus: None,
            last_rects: Vec::new(),
            quit: false,
            line_override: None,
            ctx,
        };
        let first = s.new_pane();
        s.root = Node::Leaf(first);
        s.focused = Some(first);
        s
    }

    /// Called every frame by the shell so session reader threads can wake the UI.
    pub fn bind_ctx(&self, ctx: &egui::Context) {
        let _ = self.ctx.set(ctx.clone());
    }

    fn new_pane(&mut self) -> PaneId {
        let id = self.next_pane;
        self.next_pane += 1;
        self.panes.push(Pane { id, session: None, spec: None });
        id
    }

    pub fn pane(&self, id: PaneId) -> Option<&Pane> {
        self.panes.iter().find(|p| p.id == id)
    }

    pub fn pane_mut(&mut self, id: PaneId) -> Option<&mut Pane> {
        self.panes.iter_mut().find(|p| p.id == id)
    }

    pub fn alive_count(&self) -> usize {
        self.mgr.alive_count()
    }

    pub fn kill_all(&self) {
        self.mgr.kill_all();
    }

    pub fn shell_of(&self, kind: Option<ShellKind>) -> DetectedShell {
        kind.and_then(|k| self.shells.iter().find(|s| s.kind == k).cloned()).unwrap_or_else(|| self.default_shell.clone())
    }

    fn spawn(&mut self, spec: &PaneSpec) -> std::io::Result<u64> {
        let shell = self.shell_of(spec.shell);
        let line = self.line_override.as_deref().or(spec.line.as_deref());
        let mut o = SpawnOptions::for_shell(&shell, line);
        o.cwd = spec.cwd.clone().or_else(|| Some(cu_core::paths::home_dir()));
        o.env = spec.env.clone();
        let id = self.mgr.create(o)?;
        if let (Some(t), Some(s)) = (&spec.title, self.mgr.get_mut(id)) {
            s.set_title(t.clone());
        }
        Ok(id)
    }

    /// Open a terminal: fills the first empty slot, else splits the focused pane (the grid grows).
    pub fn open(&mut self, spec: PaneSpec) -> Result<PaneId, String> {
        let sid = self.spawn(&spec).map_err(|e| e.to_string())?;
        let slot = self.root.leaves().into_iter().find(|id| self.pane(*id).is_some_and(|p| p.session.is_none() && p.spec.is_none()));
        let pane = match slot {
            Some(id) => id,
            None => self.split_focused(self.auto_dir()),
        };
        self.maximized = None;
        if let Some(p) = self.pane_mut(pane) {
            p.session = Some(sid);
            p.spec = Some(spec);
        }
        self.focused = Some(pane);
        self.want_focus = Some(pane);
        Ok(pane)
    }

    /// Fill an existing pane (an empty slot or a restored pane) with a session.
    pub fn open_in(&mut self, pane: PaneId, spec: PaneSpec) -> Result<(), String> {
        let sid = self.spawn(&spec).map_err(|e| e.to_string())?;
        if let Some(old) = self.pane(pane).and_then(|p| p.session) {
            self.mgr.remove(old);
        }
        if let Some(p) = self.pane_mut(pane) {
            p.session = Some(sid);
            p.spec = Some(spec);
        }
        self.focused = Some(pane);
        self.want_focus = Some(pane);
        Ok(())
    }

    fn auto_dir(&self) -> Dir {
        let focused = self.focused.and_then(|f| self.last_rects.iter().find(|(id, _)| *id == f));
        match focused {
            Some((_, r)) if r.height() > r.width() * 0.6 => Dir::Vertical,
            _ => Dir::Horizontal,
        }
    }

    /// Split the focused pane (or the last one); returns the new empty pane.
    pub fn split_focused(&mut self, dir: Dir) -> PaneId {
        let target = self.focused.filter(|f| self.pane(*f).is_some()).or_else(|| self.root.leaves().last().copied()).unwrap_or(0);
        let new = self.new_pane();
        if !self.root.split(target, dir, new) {
            // Tree lost its focus target: fall back to the first leaf.
            let first = self.root.leaves().first().copied().unwrap_or(0);
            self.root.split(first, dir, new);
        }
        self.maximized = None;
        self.focused = Some(new);
        new
    }

    /// Close a pane: kills its session and removes it from the layout (at least one empty slot remains).
    pub fn close_pane(&mut self, id: PaneId) {
        if let Some(sid) = self.pane(id).and_then(|p| p.session) {
            self.mgr.remove(sid);
        }
        self.panes.retain(|p| p.id != id);
        let root = std::mem::replace(&mut self.root, Node::Leaf(0));
        self.root = match root.remove(id) {
            Some(n) => n,
            None => Node::Leaf(self.new_pane()),
        };
        if self.maximized == Some(id) {
            self.maximized = None;
        }
        if self.focused == Some(id) {
            self.focused = self.root.leaves().first().copied();
            self.want_focus = self.focused;
        }
    }

    /// Re-run a pane's spec in a fresh session.
    pub fn restart(&mut self, id: PaneId) -> Result<(), String> {
        let Some(spec) = self.pane(id).and_then(|p| p.spec.clone()) else { return Ok(()) };
        self.open_in(id, spec)
    }

    pub fn stop(&self, id: PaneId) {
        if let Some(s) = self.pane(id).and_then(|p| p.session).and_then(|sid| self.mgr.get(sid)) {
            s.stop();
        }
    }

    pub fn pane_state(&self, id: PaneId) -> Option<SessionState> {
        self.pane(id).and_then(|p| p.session).and_then(|sid| self.mgr.get(sid)).map(|s| s.state())
    }

    /// Pane that currently runs the command with this key (alive sessions only).
    pub fn pane_for_key(&self, key: &str) -> Option<PaneId> {
        self.panes
            .iter()
            .find(|p| p.spec.as_ref().and_then(|s| s.key.as_deref()) == Some(key) && self.pane_state(p.id).is_some_and(|st| !matches!(st, SessionState::Exited(_))))
            .map(|p| p.id)
    }

    /// Focus a pane without leaving maximize mode.
    pub fn focus_keep_max(&mut self, id: PaneId) {
        self.focused = Some(id);
        self.want_focus = Some(id);
    }

    pub fn focus(&mut self, id: PaneId) {
        self.focused = Some(id);
        self.want_focus = Some(id);
        self.maximized = None;
    }

    /// Rebuild the layout as a `rows x cols` grid, keeping every existing pane (extra rows are added when there
    /// are more panes than cells).
    pub fn apply_preset(&mut self, rows: usize, cols: usize) {
        let mut ids = self.root.leaves();
        let rows = rows.max(ids.len().div_ceil(cols.max(1))).max(1);
        let cols = cols.max(1);
        while ids.len() < rows * cols {
            ids.push(self.new_pane());
        }
        self.root = Node::grid(rows, cols, &ids);
        self.maximized = None;
    }

    // ---- saved layouts ----

    fn saved_node(&self, node: &Node) -> SavedNode {
        match node {
            Node::Leaf(id) => {
                let pane = self.pane(*id).and_then(|p| {
                    let spec = p.spec.as_ref()?;
                    let live_cwd = p.session.and_then(|s| self.mgr.get(s)).and_then(|s| s.cwd().map(|c| c.to_string_lossy().into_owned()));
                    Some(SavedPane {
                        title: spec.title.clone(),
                        cwd: spec.cwd.as_ref().map(|c| c.to_string_lossy().into_owned()).or(live_cwd),
                        command: spec.line.clone(),
                        shell: spec.shell.map(|k| shell_key(k).to_owned()),
                    })
                });
                SavedNode::Leaf { pane }
            }
            Node::Split { dir, ratios, children } => {
                SavedNode::Split { dir: *dir, ratios: ratios.clone(), children: children.iter().map(|c| self.saved_node(c)).collect() }
            }
        }
    }

    pub fn snapshot_layout(&self, name: &str) -> SavedLayout {
        SavedLayout { name: name.trim().to_owned(), root: self.saved_node(&self.root) }
    }

    fn build_node(&mut self, saved: &SavedNode, spawn_errors: &mut Vec<String>) -> Node {
        match saved {
            SavedNode::Leaf { pane } => {
                let id = self.new_pane();
                if let Some(sp) = pane {
                    let spec = PaneSpec {
                        shell: sp.shell.as_deref().and_then(shell_from_key),
                        title: sp.title.clone(),
                        cwd: sp.cwd.as_ref().map(PathBuf::from),
                        line: sp.command.clone(),
                        env: Vec::new(),
                        key: None,
                    };
                    if spec.line.is_some() {
                        // Commands never run on restore: the pane waits for a click.
                        if let Some(p) = self.pane_mut(id) {
                            p.spec = Some(spec);
                        }
                    } else {
                        match self.spawn(&spec) {
                            Ok(sid) => {
                                if let Some(p) = self.pane_mut(id) {
                                    p.session = Some(sid);
                                    p.spec = Some(spec);
                                }
                            }
                            Err(e) => spawn_errors.push(e.to_string()),
                        }
                    }
                }
                Node::Leaf(id)
            }
            SavedNode::Split { dir, ratios, children } => {
                let kids: Vec<Node> = children.iter().map(|c| self.build_node(c, spawn_errors)).collect();
                let ratios = if ratios.len() == kids.len() { ratios.clone() } else { vec![1.0 / kids.len().max(1) as f32; kids.len()] };
                Node::Split { dir: *dir, ratios, children: kids }
            }
        }
    }

    /// Replace the current layout (closing all panes) by a saved one. Returns spawn errors.
    pub fn restore_layout(&mut self, layout: &SavedLayout) -> Vec<String> {
        for id in self.panes.iter().map(|p| p.id).collect::<Vec<_>>() {
            if let Some(sid) = self.pane(id).and_then(|p| p.session) {
                self.mgr.remove(sid);
            }
        }
        self.panes.clear();
        let mut errors = Vec::new();
        let root = self.build_node(&layout.root, &mut errors);
        self.root = root;
        self.maximized = None;
        self.focused = self.root.leaves().first().copied();
        self.want_focus = self.focused;
        errors
    }

    /// Pane in the given direction from the focused one, by the last drawn rects.
    pub fn neighbor(&self, from: PaneId, dx: i32, dy: i32) -> Option<PaneId> {
        let (_, fr) = self.last_rects.iter().find(|(id, _)| *id == from)?;
        let fc = fr.center();
        self.last_rects
            .iter()
            .filter(|(id, _)| *id != from)
            .filter_map(|(id, r)| {
                let d = r.center() - fc;
                let along = d.x * dx as f32 + d.y * dy as f32;
                let across = (d.x * dy as f32).abs() + (d.y * dx as f32).abs();
                (along > 1.0).then_some((*id, along + across * 2.0))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    }
}

impl Default for TermState {
    fn default() -> Self {
        Self::new()
    }
}

/// Render a workspace command in the syntax of `kind` (PowerShell is the expected case).
pub fn render_command(kind: ShellKind, cmd: &cu_workspace::Command) -> String {
    match kind {
        ShellKind::Pwsh | ShellKind::WindowsPowerShell => cmd.to_powershell(),
        ShellKind::Cmd => {
            let q = |s: &str| if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "_-./\\:=+".contains(c)) { s.to_owned() } else { format!("\"{}\"", s.replace('"', "\"\"")) };
            let mut parts: Vec<String> = cmd
                .env
                .iter()
                .map(|(k, v)| match v {
                    Some(v) => format!("set \"{k}={v}\""),
                    None => format!("set \"{k}=\""),
                })
                .collect();
            let call: Vec<String> = std::iter::once(q(&cmd.program)).chain(cmd.args.iter().map(|a| q(a))).collect();
            parts.push(call.join(" "));
            parts.join(" && ")
        }
        ShellKind::GitBash => {
            let q = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
            let mut parts: Vec<String> = cmd
                .env
                .iter()
                .map(|(k, v)| match v {
                    Some(v) => format!("export {k}={}", q(v)),
                    None => format!("unset {k}"),
                })
                .collect();
            let call: Vec<String> = std::iter::once(q(&cmd.program)).chain(cmd.args.iter().map(|a| q(a))).collect();
            parts.push(call.join(" "));
            parts.join("; ")
        }
    }
}

/// Map of command key to the pane that runs it, for UIs that need "running" markers.
pub fn running_keys(t: &TermState) -> HashMap<String, PaneId> {
    t.panes
        .iter()
        .filter_map(|p| {
            let k = p.spec.as_ref()?.key.clone()?;
            t.pane_for_key(&k).map(|_| (k, p.id))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_math() {
        assert_eq!(fit_preset(0), (1, 1));
        assert_eq!(fit_preset(2), (1, 2));
        assert_eq!(fit_preset(3), (2, 2));
        assert_eq!(fit_preset(5), (2, 3));
        assert_eq!(fit_preset(7), (3, 3));
        assert_eq!(fit_preset(12), (4, 3));
        let n = Node::grid(2, 3, &[1, 2, 3, 4, 5, 6]);
        assert_eq!(n.leaves(), vec![1, 2, 3, 4, 5, 6]);
        let mut out = Vec::new();
        leaf_rects(&n, egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(603.0, 202.0)), 3.0, &mut out);
        assert_eq!(out.len(), 6);
        assert!((out[0].1.width() - 199.0).abs() < 0.01, "{:?}", out[0]);
        assert!((out[0].1.height() - 99.5).abs() < 0.01);
        assert!((out[5].1.right() - 603.0).abs() < 0.01);
        assert!((out[5].1.bottom() - 202.0).abs() < 0.01);
    }

    #[test]
    fn split_remove_collapse() {
        let mut n = Node::Leaf(1);
        assert!(n.split(1, Dir::Horizontal, 2));
        assert!(n.split(2, Dir::Vertical, 3));
        assert_eq!(n.leaves(), vec![1, 2, 3]);
        assert!(!n.split(99, Dir::Horizontal, 4));
        let n = n.remove(3).unwrap();
        assert_eq!(n.leaves(), vec![1, 2]);
        let n = n.remove(2).unwrap();
        assert_eq!(n, Node::Leaf(1));
        assert!(n.remove(1).is_none());
    }

    #[test]
    fn grid_grows_for_extra_panes_and_focus_moves() {
        let cmd = default_shell();
        let cmd = DetectedShell { kind: ShellKind::Cmd, program: if cmd.kind == ShellKind::Cmd { cmd.program } else { std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".into()) } };
        let mut t = TermState::with_shells(vec![cmd.clone()], cmd);
        assert_eq!(t.root.leaves().len(), 1);
        t.apply_preset(1, 2);
        assert_eq!(t.root.leaves().len(), 2);
        let p = t.split_focused(Dir::Vertical);
        assert_eq!(t.root.leaves().len(), 3);
        t.apply_preset(1, 1); // fewer cells than panes: rows are added, nothing is dropped
        assert_eq!(t.root.leaves().len(), 3);
        t.close_pane(p);
        assert_eq!(t.root.leaves().len(), 2);
        let ids = t.root.leaves();
        t.last_rects = vec![
            (ids[0], egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(100.0, 100.0))),
            (ids[1], egui::Rect::from_min_size(egui::pos2(110.0, 0.0), egui::vec2(100.0, 100.0))),
        ];
        assert_eq!(t.neighbor(ids[0], 1, 0), Some(ids[1]));
        assert_eq!(t.neighbor(ids[1], -1, 0), Some(ids[0]));
        assert_eq!(t.neighbor(ids[0], 0, 1), None);
    }

    #[test]
    fn saved_layout_round_trip() {
        let layout = SavedLayout {
            name: "dev".into(),
            root: SavedNode::Split {
                dir: Dir::Horizontal,
                ratios: vec![0.3, 0.7],
                children: vec![
                    SavedNode::Leaf { pane: Some(SavedPane { title: Some("api".into()), cwd: Some("C:\\x".into()), command: Some("dotnet run".into()), shell: Some("pwsh".into()) }) },
                    SavedNode::Leaf { pane: None },
                ],
            },
        };
        let cfg = serde_json::json!({ LAYOUTS_KEY: [layout.clone()] });
        let back = parse_layouts(cfg.as_object().unwrap());
        assert_eq!(back, vec![layout]);
    }

    #[test]
    fn command_rendering() {
        let c = cu_workspace::Command {
            id: "x".into(),
            label: "x".into(),
            program: "dotnet".into(),
            args: vec!["run".into(), "a b".into()],
            cwd: PathBuf::from("C:\\p"),
            env: vec![("K".into(), Some("v".into())), ("U".into(), None)],
            primary: true,
        };
        assert_eq!(render_command(ShellKind::Pwsh, &c), c.to_powershell());
        assert_eq!(render_command(ShellKind::Cmd, &c), "set \"K=v\" && set \"U=\" && dotnet run \"a b\"");
        assert_eq!(render_command(ShellKind::GitBash, &c), "export K='v'; unset U; 'dotnet' 'run' 'a b'");
    }
}
