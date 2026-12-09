//! cu-workspace: bounded folder scan -> repos -> projects -> launch commands.
//! See docs/plans/plan-native-ui-workspaces.json, work item W-SCAN. No UI, no process spawning.

mod detect;
mod model;
mod scan;
mod util;

pub use model::{
    claude_command, claude_command_with_home, group, Command, Project, ProjectKind, Repo, RepoGroup,
};
pub use scan::{scan, ScanEvent, ScanOptions, ScanResult};
