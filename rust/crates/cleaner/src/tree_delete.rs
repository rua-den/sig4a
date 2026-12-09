//! Recycle folders chosen from the read-only size tree. Recycle Bin only: there is no permanent
//! mode here. Every target is re-validated **immediately before** the [`PathRecycler`] runs, and
//! two hard-coded protection lists can never be overridden by the UI:
//!
//! * `forbidden` — nothing inside these subtrees (and nothing containing them) may be recycled:
//!   Windows, Program Files, ProgramData, the app's own data and executable folders, …
//! * `keep` — the folder itself (and anything containing it) may not be recycled, but its
//!   subfolders may: the user profile, `AppData\Local`, `Desktop`, `C:\Users`, …
//!
//! This module never deletes by itself; tests use [`RecordingDeleter`](crate::RecordingDeleter).

use crate::delete::{DelErr, DeleteOutcome, Journal, CleanRecord, PHASE_CLEANING, PHASE_DONE};
use crate::fs::{canonical_for, display, is_removable, is_root_dir, is_unc, path_contains, REPARSE_POINT};
use crate::model::{FsView, Mode};
use crate::{has_reparse_component, new_run_id, now_unix_secs};
use std::path::{Path, PathBuf};

/// `FILE_ATTRIBUTE_DIRECTORY`.
const DIRECTORY: u32 = 0x10;

/// Most folders one review may cover.
pub const TREE_DELETE_MAX_ITEMS: usize = 20;

/// Moves one folder to the Recycle Bin. Implemented by [`ShellDeleter`](crate::ShellDeleter) and,
/// for tests, [`RecordingDeleter`](crate::RecordingDeleter).
pub trait PathRecycler: Send + Sync {
    fn recycle(&self, path: &Path) -> Result<(), DelErr>;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TreeDeleteOptions {
    /// Canonical roots of the scan the selection came from. A target must lie strictly inside one.
    pub roots: Vec<PathBuf>,
    pub forbidden: Vec<PathBuf>,
    pub keep: Vec<PathBuf>,
}

/// System folder names blocked on every drive that is scanned.
pub const DRIVE_FORBIDDEN: &[&str] = &[
    "Windows",
    "Program Files",
    "Program Files (x86)",
    "ProgramData",
    "System Volume Information",
    "$Recycle.Bin",
    "Recovery",
    "$WinREAgent",
    "Boot",
    "EFI",
    "Config.Msi",
    "$SysReset",
    "$Windows.~BT",
    "$Windows.~WS",
];

/// Folders under the user profile that must survive, though their contents may be cleaned.
pub const PROFILE_KEEP: &[&str] = &[
    "AppData",
    r"AppData\Local",
    r"AppData\LocalLow",
    r"AppData\Roaming",
    "Desktop",
    "Documents",
    "Downloads",
    "Pictures",
    "Music",
    "Videos",
    "OneDrive",
    ".claude",
];

/// Subtrees under the user profile that are never touched (credentials, system-managed state).
pub const PROFILE_FORBIDDEN: &[&str] = &[
    r"AppData\Local\Microsoft",
    r"AppData\Roaming\Microsoft",
    r"AppData\Local\Packages",
    r"AppData\Local\Temp\Low",
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".kube",
];

/// Build the protection lists from the scanned roots, the user profile and app-owned folders.
pub fn tree_delete_protection(
    roots: &[PathBuf],
    home: &Path,
    app_dirs: &[PathBuf],
) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut forbidden: Vec<PathBuf> = app_dirs.to_vec();
    let mut keep: Vec<PathBuf> = vec![home.to_path_buf()];
    let mut drives: Vec<PathBuf> = vec![PathBuf::from(r"C:\")];
    for root in roots.iter().chain(std::iter::once(&home.to_path_buf())) {
        let drive: PathBuf = root.components().take(2).collect();
        if drive.as_os_str().is_empty() || drives.iter().any(|d| path_contains(d, &drive) && path_contains(&drive, d)) {
            continue;
        }
        drives.push(drive);
    }
    for drive in &drives {
        forbidden.extend(DRIVE_FORBIDDEN.iter().map(|n| drive.join(n)));
        keep.extend(["Users", r"Users\Public", r"Users\Default"].iter().map(|n| drive.join(n)));
    }
    forbidden.extend(PROFILE_FORBIDDEN.iter().map(|n| home.join(n)));
    keep.extend(PROFILE_KEEP.iter().map(|n| home.join(n)));
    (forbidden, keep)
}

/// Re-validate one folder against the current filesystem. Never writes anything.
pub fn validate_tree_target(path: &Path, opts: &TreeDeleteOptions, fs: &dyn FsView) -> Result<(), String> {
    let shown = display(path);
    if !path.is_absolute() {
        return Err(format!("'{shown}' is not absolute"));
    }
    if is_unc(path) {
        return Err(format!("'{shown}' is a network path"));
    }
    if has_reparse_component(path, fs) {
        return Err(format!("'{shown}' has a junction or symbolic link in its path"));
    }
    let canonical = std::fs::canonicalize(path).ok().map(|p| crate::strip_verbatim(&p));
    let target = canonical.clone().unwrap_or_else(|| path.to_path_buf());
    if is_root_dir(&target) || is_root_dir(path) {
        return Err(format!("'{shown}' is a drive root"));
    }
    let Some(attrs) = fs.attrs(&target) else {
        return Err(format!("'{shown}' no longer exists"));
    };
    if attrs & REPARSE_POINT != 0 {
        return Err(format!("'{shown}' became a junction or symbolic link"));
    }
    if attrs & DIRECTORY == 0 {
        return Err(format!("'{shown}' is no longer a folder"));
    }
    if fs.is_real_fs() && canonical.is_some() && is_removable(&target) {
        return Err(format!("'{shown}' is on a removable or network drive"));
    }
    for candidate in [path, target.as_path()] {
        for f in &opts.forbidden {
            for boundary in [f.clone(), canonical_for(f)] {
                if path_contains(&boundary, candidate) || path_contains(candidate, &boundary) {
                    return Err(format!("'{shown}' is a protected system or app folder"));
                }
            }
        }
        for k in &opts.keep {
            for boundary in [k.clone(), canonical_for(k)] {
                if path_contains(candidate, &boundary) {
                    return Err(format!("'{shown}' is or contains a protected folder"));
                }
            }
        }
    }
    let inside = opts.roots.iter().any(|root| {
        !has_reparse_component(root, fs)
            && path_contains(root, &target)
            && !path_contains(&target, root)
    });
    if !inside {
        return Err(format!("'{shown}' is not inside the analysed folder"));
    }
    Ok(())
}

fn snapshot(journal: &dyn Journal, run_id: &str, outcomes: &[DeleteOutcome], phase: &str) -> bool {
    journal
        .record(&CleanRecord {
            run_id: run_id.into(),
            phase: phase.into(),
            mode: Mode::Recycle,
            outcomes: outcomes.to_vec(),
            finished_at: now_unix_secs(),
        })
        .is_ok()
}

/// Recycle `paths` in order. Each path is re-validated right before its recycle call; a rejected
/// path yields an error outcome and the loop continues. Journal snapshots are written before the
/// first item, after every item, and at the end; a failed write stops the run.
pub fn recycle_tree_with(
    paths: &[PathBuf],
    opts: &TreeDeleteOptions,
    fs: &dyn FsView,
    recycler: &dyn PathRecycler,
    journal: &dyn Journal,
) -> Vec<DeleteOutcome> {
    let journal_failed = || DeleteOutcome { id: String::new(), ok: false, err: Some("không ghi được journal".into()) };
    let run_id = new_run_id();
    let mut outcomes = Vec::with_capacity(paths.len());
    if !snapshot(journal, &run_id, &outcomes, PHASE_CLEANING) {
        return vec![journal_failed()];
    }
    for path in paths {
        let id = display(path);
        let result = validate_tree_target(path, opts, fs).and_then(|()| recycler.recycle(path).map_err(|e| e.0));
        outcomes.push(match result {
            Ok(()) => DeleteOutcome { id, ok: true, err: None },
            Err(err) => DeleteOutcome { id, ok: false, err: Some(err) },
        });
        if !snapshot(journal, &run_id, &outcomes, PHASE_CLEANING) {
            outcomes.push(journal_failed());
            return outcomes;
        }
    }
    if !snapshot(journal, &run_id, &outcomes, PHASE_DONE) {
        outcomes.push(journal_failed());
    }
    outcomes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::EntryInfo;
    use crate::RecordingDeleter;
    use std::collections::HashMap;
    use std::io;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Mem {
        attrs: HashMap<PathBuf, u32>,
    }

    impl Mem {
        fn with(paths: &[(&str, u32)]) -> Self {
            Self { attrs: paths.iter().map(|(p, a)| (PathBuf::from(p), *a)).collect() }
        }
    }

    impl FsView for Mem {
        fn entries(&self, _dir: &Path) -> io::Result<Vec<EntryInfo>> {
            Ok(Vec::new())
        }
        fn attrs(&self, path: &Path) -> Option<u32> {
            self.attrs.get(path).copied().or_else(|| {
                // Ancestors of known entries exist as plain folders.
                self.attrs.keys().any(|k| k != path && path_contains(path, k)).then_some(DIRECTORY)
            })
        }
    }

    #[derive(Default)]
    struct MemJournal {
        records: Mutex<Vec<CleanRecord>>,
        fail: bool,
    }

    impl Journal for MemJournal {
        fn record(&self, r: &CleanRecord) -> io::Result<()> {
            if self.fail {
                return Err(io::Error::other("disk full"));
            }
            self.records.lock().unwrap().push(r.clone());
            Ok(())
        }
    }

    const HOME: &str = r"Q:\Users\me";

    fn opts(root: &str) -> TreeDeleteOptions {
        let roots = vec![PathBuf::from(root)];
        let (forbidden, keep) = tree_delete_protection(&roots, Path::new(HOME), &[PathBuf::from(r"Q:\Tools\sig4a")]);
        TreeDeleteOptions { roots, forbidden, keep }
    }

    #[test]
    fn plain_folder_inside_root_is_allowed() {
        let m = Mem::with(&[(r"Q:\work\proj\cache", DIRECTORY)]);
        assert_eq!(validate_tree_target(Path::new(r"Q:\work\proj\cache"), &opts(r"Q:\work"), &m), Ok(()));
    }

    #[test]
    fn the_scanned_root_and_drive_roots_are_refused() {
        let m = Mem::with(&[(r"Q:\work\x", DIRECTORY)]);
        assert!(validate_tree_target(Path::new(r"Q:\work"), &opts(r"Q:\work"), &m).is_err());
        assert!(validate_tree_target(Path::new(r"Q:\"), &opts(r"Q:\"), &m).is_err());
    }

    #[test]
    fn system_and_app_folders_are_blocked_inside_and_above() {
        let m = Mem::with(&[
            (r"Q:\Windows\Temp", DIRECTORY),
            (r"Q:\Program Files\App", DIRECTORY),
            (r"Q:\Tools\sig4a\data", DIRECTORY),
            (r"Q:\Users\me\AppData\Local\Microsoft\Edge", DIRECTORY),
        ]);
        let o = opts(r"Q:\");
        for p in [r"Q:\Windows\Temp", r"Q:\Program Files\App", r"Q:\Tools\sig4a\data", r"Q:\Tools",
                  r"Q:\Users\me\AppData\Local\Microsoft\Edge"] {
            assert!(validate_tree_target(Path::new(p), &o, &m).is_err(), "{p} must be blocked");
        }
    }

    #[test]
    fn profile_folders_are_kept_but_their_contents_can_go() {
        let m = Mem::with(&[
            (r"Q:\Users\me\AppData\Local\npm-cache", DIRECTORY),
            (r"Q:\Users\me\Downloads\old", DIRECTORY),
        ]);
        let o = opts(r"Q:\Users");
        for p in [r"Q:\Users\me", r"Q:\Users\me\AppData", r"Q:\Users\me\AppData\Local", r"Q:\Users\me\Downloads"] {
            assert!(validate_tree_target(Path::new(p), &o, &m).is_err(), "{p} must be kept");
        }
        for p in [r"Q:\Users\me\AppData\Local\npm-cache", r"Q:\Users\me\Downloads\old"] {
            assert_eq!(validate_tree_target(Path::new(p), &o, &m), Ok(()), "{p}");
        }
    }

    #[test]
    fn reparse_points_files_and_missing_paths_are_refused() {
        let m = Mem::with(&[
            (r"Q:\work\link", DIRECTORY | REPARSE_POINT),
            (r"Q:\work\link\inner", DIRECTORY),
            (r"Q:\work\file.bin", 0),
        ]);
        let o = opts(r"Q:\work");
        assert!(validate_tree_target(Path::new(r"Q:\work\link"), &o, &m).is_err());
        assert!(validate_tree_target(Path::new(r"Q:\work\link\inner"), &o, &m).is_err());
        assert!(validate_tree_target(Path::new(r"Q:\work\file.bin"), &o, &m).is_err());
        assert!(validate_tree_target(Path::new(r"Q:\work\gone"), &o, &m).is_err());
    }

    #[test]
    fn outside_root_is_refused() {
        let m = Mem::with(&[(r"Q:\other\x", DIRECTORY)]);
        assert!(validate_tree_target(Path::new(r"Q:\other\x"), &opts(r"Q:\work"), &m).is_err());
    }

    #[test]
    fn recycle_revalidates_each_item_and_journals() {
        let m = Mem::with(&[(r"Q:\work\a", DIRECTORY), (r"Q:\work\c", DIRECTORY)]);
        let rec = RecordingDeleter::new();
        let journal = MemJournal::default();
        let paths: Vec<PathBuf> = [r"Q:\work\a", r"Q:\Windows", r"Q:\work\c"].iter().map(PathBuf::from).collect();
        let out = recycle_tree_with(&paths, &opts(r"Q:\work"), &m, &rec, &journal);
        assert_eq!(out.iter().map(|o| o.ok).collect::<Vec<_>>(), [true, false, true]);
        let calls = rec.calls.lock().unwrap();
        assert_eq!(calls.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), [r"Q:\work\a", r"Q:\work\c"]);
        assert!(calls.iter().all(|c| c.1 == Mode::Recycle));
        let records = journal.records.lock().unwrap();
        assert_eq!(records.len(), 5);
        assert_eq!(records.last().unwrap().phase, PHASE_DONE);
    }

    #[test]
    fn journal_failure_deletes_nothing() {
        let m = Mem::with(&[(r"Q:\work\a", DIRECTORY)]);
        let rec = RecordingDeleter::new();
        let journal = MemJournal { fail: true, ..Default::default() };
        let out = recycle_tree_with(&[PathBuf::from(r"Q:\work\a")], &opts(r"Q:\work"), &m, &rec, &journal);
        assert_eq!(out.len(), 1);
        assert!(!out[0].ok);
        assert!(rec.calls.lock().unwrap().is_empty());
    }
}
