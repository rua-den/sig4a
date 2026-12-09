//! Manual validation: `cargo run -p cu-workspace --example scan --release -- <root>...`
//! Prints aggregate counts only.
use cu_workspace::{group, scan, ProjectKind, ScanEvent, ScanOptions};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

fn main() {
    let roots: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    let cancel = AtomicBool::new(false);
    let mut streamed = 0usize;
    let res = scan(&roots, &ScanOptions::default(), &cancel, |e| {
        if matches!(e, ScanEvent::RepoFound(_)) {
            streamed += 1;
        }
    });
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut cmds = 0usize;
    for r in &res.repos {
        for p in &r.projects {
            *kinds.entry(format!("{:?}", p.kind)).or_default() += 1;
            cmds += p.commands.len();
            let _ = ProjectKind::Go;
        }
    }
    let groups = group(&res.repos);
    println!(
        "elapsed={:?} dirs={} entries={} truncated={} repos={} streamed={} groups={} worktrees={} with_branch={} commands={}",
        res.elapsed,
        res.dirs_seen,
        res.entries_seen,
        res.truncated,
        res.repos.len(),
        streamed,
        groups.len(),
        groups.iter().map(|g| g.worktrees.len()).sum::<usize>(),
        res.repos.iter().filter(|r| r.branch.is_some()).count(),
        cmds
    );
    println!("projects by kind: {kinds:?}");
}
