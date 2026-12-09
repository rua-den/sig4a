use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProjectKind {
    Dotnet,
    Angular,
    Node,
    Python,
    Rust,
    Compose,
    Go,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Command {
    pub id: String,
    pub label: String,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// A `None` value means: unset the variable.
    pub env: Vec<(String, Option<String>)>,
    pub primary: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub kind: ProjectKind,
    pub name: String,
    pub path: PathBuf,
    pub commands: Vec<Command>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Repo {
    pub path: PathBuf,
    pub name: String,
    pub branch: Option<String>,
    pub worktree_of: Option<PathBuf>,
    pub projects: Vec<Project>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepoGroup {
    pub main: Repo,
    pub worktrees: Vec<Repo>,
}

pub(crate) fn path_key(p: &Path) -> String {
    let s = p.to_string_lossy().replace('/', "\\");
    s.trim_start_matches("\\\\?\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

/// Group worktree copies under their main repo. A worktree whose main repo is not in
/// `repos` is promoted to its own group (siblings of the same missing main share it).
pub fn group(repos: &[Repo]) -> Vec<RepoGroup> {
    let mut groups: Vec<RepoGroup> = repos
        .iter()
        .filter(|r| r.worktree_of.is_none())
        .map(|r| RepoGroup {
            main: r.clone(),
            worktrees: Vec::new(),
        })
        .collect();
    let mut orphan_groups: Vec<(String, RepoGroup)> = Vec::new();
    for r in repos.iter().filter(|r| r.worktree_of.is_some()) {
        let parent = path_key(r.worktree_of.as_ref().unwrap());
        if let Some(g) = groups.iter_mut().find(|g| path_key(&g.main.path) == parent) {
            g.worktrees.push(r.clone());
        } else if let Some((_, g)) = orphan_groups.iter_mut().find(|(k, _)| *k == parent) {
            g.worktrees.push(r.clone());
        } else {
            orphan_groups.push((
                parent,
                RepoGroup {
                    main: r.clone(),
                    worktrees: Vec::new(),
                },
            ));
        }
    }
    groups.extend(orphan_groups.into_iter().map(|(_, g)| g));
    groups.sort_by_key(|g| path_key(&g.main.path));
    for g in &mut groups {
        g.worktrees.sort_by_key(|w| path_key(&w.path));
    }
    groups
}

fn ps_safe_bare(s: &str) -> bool {
    !s.is_empty()
        && s.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '\\' | ':' | '=' | '+')
        })
}

/// Quote one token for PowerShell (single quotes, `'` doubled, curly quotes doubled too).
pub(crate) fn ps_quote(s: &str) -> String {
    if ps_safe_bare(s) {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for c in s.chars() {
        match c {
            '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}' => {
                out.push(c);
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out.push('\'');
    out
}

fn ps_quote_always(s: &str) -> String {
    let q = ps_quote(s);
    if q.starts_with('\'') {
        q
    } else {
        format!("'{q}'")
    }
}

impl Command {
    /// Render as one PowerShell line (env assignments, then the call). The working
    /// directory is NOT included: the terminal starts in `cwd`.
    pub fn to_powershell(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for (k, v) in &self.env {
            match v {
                Some(v) => parts.push(format!("$env:{k} = {}", ps_quote_always(v))),
                None => parts.push(format!("Remove-Item Env:{k} -ErrorAction SilentlyContinue")),
            }
        }
        let prog = ps_quote(&self.program);
        let mut call = if prog.starts_with('\'') {
            format!("& {prog}")
        } else {
            prog
        };
        for a in &self.args {
            call.push(' ');
            call.push_str(&ps_quote(a));
        }
        parts.push(call);
        parts.join("; ")
    }
}

/// Command that opens `claude` in `repo_path` with the given profile directory.
/// Uses `USERPROFILE` to recognise the default profile (`<home>\.claude`).
pub fn claude_command(repo_path: &Path, profile_dir: Option<&Path>) -> Command {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from);
    claude_command_with_home(repo_path, profile_dir, home.as_deref())
}

/// Same as [`claude_command`] with an explicit home directory (testable).
pub fn claude_command_with_home(
    repo_path: &Path,
    profile_dir: Option<&Path>,
    home: Option<&Path>,
) -> Command {
    let default_dir = home.map(|h| h.join(".claude"));
    let custom = profile_dir.filter(|p| match &default_dir {
        Some(d) => path_key(p) != path_key(d),
        None => true,
    });
    let (env, name) = match custom {
        Some(p) => (
            vec![(
                "CLAUDE_CONFIG_DIR".to_string(),
                Some(p.to_string_lossy().into_owned()),
            )],
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "custom".into()),
        ),
        None => (
            vec![("CLAUDE_CONFIG_DIR".to_string(), None)],
            "default".to_string(),
        ),
    };
    Command {
        id: format!("claude|{}|{}", repo_path.display(), name),
        label: format!("claude \u{b7} {name}"),
        program: "claude".into(),
        args: Vec::new(),
        cwd: repo_path.to_path_buf(),
        env,
        primary: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(program: &str, args: &[&str]) -> Command {
        Command {
            id: "x".into(),
            label: "x".into(),
            program: program.into(),
            args: args.iter().map(|s| s.to_string()).collect(),
            cwd: PathBuf::from("C:\\w"),
            env: vec![],
            primary: false,
        }
    }

    #[test]
    fn quoting() {
        assert_eq!(
            cmd("dotnet", &["run", "--project", "C:\\a\\b.csproj"]).to_powershell(),
            "dotnet run --project C:\\a\\b.csproj"
        );
        assert_eq!(
            cmd("dotnet", &["run", "--project", "C:\\My Dir\\it's.csproj"]).to_powershell(),
            "dotnet run --project 'C:\\My Dir\\it''s.csproj'"
        );
        assert_eq!(
            cmd("C:\\Program Files\\x.exe", &[""]).to_powershell(),
            "& 'C:\\Program Files\\x.exe' ''"
        );
        assert_eq!(
            cmd("a", &["x;y", "$z", "a,b"]).to_powershell(),
            "a 'x;y' '$z' 'a,b'"
        );
    }

    #[test]
    fn env_rendering() {
        let mut c = cmd("claude", &[]);
        c.env = vec![
            ("A".into(), Some("C:\\p q".into())),
            ("B".into(), None),
            ("D".into(), Some("v".into())),
        ];
        assert_eq!(
            c.to_powershell(),
            "$env:A = 'C:\\p q'; Remove-Item Env:B -ErrorAction SilentlyContinue; $env:D = 'v'; claude"
        );
    }

    #[test]
    fn claude_profiles() {
        let home = Path::new("C:\\Users\\u");
        let repo = Path::new("C:\\r");
        let d = claude_command_with_home(repo, None, Some(home));
        assert_eq!(d.env, vec![("CLAUDE_CONFIG_DIR".to_string(), None)]);
        assert_eq!(d.label, "claude \u{b7} default");
        let d2 = claude_command_with_home(repo, Some(Path::new("c:/users/u/.claude")), Some(home));
        assert_eq!(d2.env, vec![("CLAUDE_CONFIG_DIR".to_string(), None)]);
        let p = claude_command_with_home(
            repo,
            Some(Path::new("C:\\Users\\u\\.claude-work")),
            Some(home),
        );
        assert_eq!(p.env[0].1.as_deref(), Some("C:\\Users\\u\\.claude-work"));
        assert_eq!(p.label, "claude \u{b7} .claude-work");
        assert_eq!(p.cwd, repo);
        assert_eq!(p.program, "claude");
    }
}
