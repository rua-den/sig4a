use cu_workspace::{group, scan, Project, ProjectKind, Repo, ScanEvent, ScanOptions, ScanResult};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use tempfile::TempDir;

fn w(root: &Path, rel: &str, content: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, content).unwrap();
}

fn run(root: &Path) -> ScanResult {
    run_opts(root, &ScanOptions::default())
}

fn run_opts(root: &Path, o: &ScanOptions) -> ScanResult {
    scan(&[root.to_path_buf()], o, &AtomicBool::new(false), |_| {})
}

fn all_projects(r: &ScanResult) -> Vec<&Project> {
    r.repos.iter().flat_map(|r| r.projects.iter()).collect()
}

fn find<'a>(r: &'a ScanResult, kind: ProjectKind, name: &str) -> &'a Project {
    all_projects(r)
        .into_iter()
        .find(|p| p.kind == kind && p.name == name)
        .unwrap_or_else(|| panic!("project {name} not found"))
}

fn repo_named<'a>(r: &'a ScanResult, name: &str) -> &'a Repo {
    r.repos
        .iter()
        .find(|x| x.name == name)
        .unwrap_or_else(|| panic!("repo {name}"))
}

const WEB_CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk.Web"><PropertyGroup><TargetFramework>net9.0</TargetFramework></PropertyGroup></Project>"#;
const LIB_CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><TargetFramework>net9.0</TargetFramework></PropertyGroup></Project>"#;
const EXE_CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><OutputType>Exe</OutputType></PropertyGroup></Project>"#;
const TEST_EXE: &str = r#"<Project Sdk="Microsoft.NET.Sdk.Web"><PropertyGroup><IsTestProject>true</IsTestProject></PropertyGroup></Project>"#;

fn dotnet_repo(root: &Path) {
    w(root, "acme/.git/HEAD", "ref: refs/heads/feature/x\n");
    w(
        root,
        "acme/Acme.sln",
        "Project(\"{FAE04EC0}\") = \"Acme.Web\", \"src\\Acme.Web\\Acme.Web.csproj\", \"{1}\"\nProject(\"{FAE04EC0}\") = \"Acme.Core\", \"src\\Acme.Core\\Acme.Core.csproj\", \"{2}\"\nProject(\"{FAE04EC0}\") = \"Acme.Web.Tests\", \"tests\\Acme.Web.Tests\\Acme.Web.Tests.csproj\", \"{3}\"\n",
    );
    w(root, "acme/src/Acme.Web/Acme.Web.csproj", WEB_CSPROJ);
    w(
        root,
        "acme/src/Acme.Web/Properties/launchSettings.json",
        "{\n // comment\n \"profiles\": {\n  \"Acme.Web\": { \"commandName\": \"Project\", },\n  \"IIS Express\": { \"commandName\": \"IISExpress\" },\n  \"Https\": { \"commandName\": \"Project\" }\n }\n}",
    );
    w(root, "acme/src/Acme.Core/Acme.Core.csproj", LIB_CSPROJ);
    w(root, "acme/src/Acme.Worker/Acme.Worker.csproj", EXE_CSPROJ);
    w(
        root,
        "acme/tests/Acme.Web.Tests/Acme.Web.Tests.csproj",
        WEB_CSPROJ,
    );
    w(root, "acme/tests/Acme.Other/Acme.Other.csproj", TEST_EXE);
}

#[test]
fn dotnet_detection_and_exclusions() {
    let t = TempDir::new().unwrap();
    dotnet_repo(t.path());
    let r = run(t.path());
    let repo = repo_named(&r, "acme");
    assert_eq!(repo.branch.as_deref(), Some("feature/x"));
    let names: Vec<&str> = repo.projects.iter().map(|p| p.name.as_str()).collect();
    assert!(
        names.contains(&"Acme.Web") && names.contains(&"Acme.Worker") && names.contains(&"Acme")
    );
    assert!(!names.contains(&"Acme.Core"), "library is not runnable");
    assert!(!names
        .iter()
        .any(|n| n.contains("Tests") || *n == "Acme.Other"));

    let web = repo.projects.iter().find(|p| p.name == "Acme.Web").unwrap();
    assert_eq!(web.commands.len(), 2, "one command per Project profile");
    assert!(web.commands[0].primary && !web.commands[1].primary);
    assert_eq!(web.commands[0].label, "Run \u{b7} Acme.Web");
    assert_eq!(&web.commands[1].args[3..], ["--launch-profile", "Https"]);
    assert_eq!(web.commands[0].program, "dotnet");

    let worker = repo
        .projects
        .iter()
        .find(|p| p.name == "Acme.Worker")
        .unwrap();
    assert_eq!(worker.commands.len(), 1);
    assert_eq!(worker.commands[0].args[0], "run");

    let sln = find(&r, ProjectKind::Dotnet, "Acme");
    let labels: Vec<&str> = sln.commands.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["Build", "Test", "Watch \u{b7} Acme.Web"]);
    assert_eq!(sln.commands[0].args[0], "build");
}

#[test]
fn angular_apps_not_libraries() {
    let t = TempDir::new().unwrap();
    w(t.path(), "acme/.git/HEAD", "ref: refs/heads/main");
    w(
        t.path(),
        "acme/UI/angular.json",
        r#"{"projects":{"acme-ui":{"projectType":"application"},"acme-admin":{"projectType":"application"},"acme-lib":{"projectType":"library"}}}"#,
    );
    w(
        t.path(),
        "acme/UI/package.json",
        r#"{"name":"acme-ui","scripts":{"start":"ng serve","build":"ng build"}}"#,
    );
    w(t.path(), "acme/UI/package-lock.json", "{}");
    w(
        t.path(),
        "acme/UI/projects/acme-lib/package.json",
        r#"{"name":"acme-lib","scripts":{"build":"ng-packagr"}}"#,
    );
    let r = run(t.path());
    let repo = repo_named(&r, "acme");
    let ng: Vec<&Project> = repo
        .projects
        .iter()
        .filter(|p| p.kind == ProjectKind::Angular)
        .collect();
    assert_eq!(ng.len(), 2);
    assert!(
        repo.projects.iter().all(|p| p.kind == ProjectKind::Angular),
        "no Node dup / lib package"
    );
    let ui = find(&r, ProjectKind::Angular, "acme-ui");
    assert_eq!(
        (ui.commands[0].program.as_str(), ui.commands[0].args.clone()),
        ("npm", vec!["run".to_string(), "start".to_string()])
    );
    assert!(ui.commands[0].primary);
    assert_eq!(ui.commands[1].label, "Install");
    assert!(!ui.commands[1].primary);
    let admin = find(&r, ProjectKind::Angular, "acme-admin");
    assert_eq!(admin.commands[0].program, "npx");
    assert_eq!(admin.commands[0].args, ["ng", "serve", "acme-admin"]);
}

#[test]
fn angular_no_install_when_node_modules() {
    let t = TempDir::new().unwrap();
    w(
        t.path(),
        "UI/angular.json",
        r#"{"projects":{"acme-ui":{"projectType":"application"}}}"#,
    );
    w(t.path(), "UI/node_modules/x/index.js", "");
    let r = run(t.path());
    let ui = find(&r, ProjectKind::Angular, "acme-ui");
    assert_eq!(ui.commands.len(), 1);
    assert_eq!(ui.commands[0].args, ["ng", "serve", "acme-ui"]);
}

#[test]
fn node_package_manager_and_scripts() {
    let t = TempDir::new().unwrap();
    let scripts =
        r#""scripts":{"lint":"x","test":"x","build":"x","start":"x","dev":"x","other":"x"}"#;
    for (dir, lock) in [
        ("a-pnpm", Some("pnpm-lock.yaml")),
        ("b-yarn", Some("yarn.lock")),
        ("c-bun", Some("bun.lockb")),
        ("d-npm", None),
    ] {
        w(
            t.path(),
            &format!("{dir}/package.json"),
            &format!(r#"{{"name":"{dir}",{scripts}}}"#),
        );
        if let Some(l) = lock {
            w(t.path(), &format!("{dir}/{l}"), "");
        }
    }
    w(
        t.path(),
        "e-field/package.json",
        r#"{"name":"e-field","packageManager":"yarn@4.0.0","scripts":{"serve":"x"}}"#,
    );
    w(t.path(), "e-field/package-lock.json", "{}");
    w(t.path(), "f-noscripts/package.json", r#"{"name":"f"}"#);
    let r = run(t.path());
    let pm = |n: &str| find(&r, ProjectKind::Node, n).commands[0].program.clone();
    assert_eq!(pm("a-pnpm"), "pnpm");
    assert_eq!(pm("b-yarn"), "yarn");
    assert_eq!(pm("c-bun"), "bun");
    assert_eq!(pm("d-npm"), "npm");
    assert_eq!(pm("e-field"), "yarn");
    let a = find(&r, ProjectKind::Node, "a-pnpm");
    let labels: Vec<&str> = a.commands.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["dev", "start", "build", "test", "lint"]);
    assert_eq!(a.commands[0].args, ["dev"]);
    assert!(a.commands[0].primary && !a.commands[1].primary);
    assert_eq!(
        find(&r, ProjectKind::Node, "d-npm").commands[0].args,
        ["run", "dev"]
    );
    assert!(!all_projects(&r).iter().any(|p| p.name == "f"));
}

#[test]
fn node_workspace_children_inherit_lockfile() {
    let t = TempDir::new().unwrap();
    w(t.path(), "mono/.git/HEAD", "ref: refs/heads/main");
    w(
        t.path(),
        "mono/package.json",
        r#"{"name":"mono","workspaces":["apps/*"],"scripts":{"build":"turbo build"}}"#,
    );
    w(t.path(), "mono/pnpm-lock.yaml", "");
    w(
        t.path(),
        "mono/pnpm-workspace.yaml",
        "packages:\n - apps/*\n",
    );
    w(
        t.path(),
        "mono/apps/acme-ui/package.json",
        r#"{"name":"acme-ui","scripts":{"dev":"next dev"}}"#,
    );
    w(
        t.path(),
        "mono/packages/shared/package.json",
        r#"{"name":"shared","scripts":{"build":"tsc"}}"#,
    );
    let r = run(t.path());
    let root = find(&r, ProjectKind::Node, "mono");
    assert_eq!(root.notes.as_deref(), Some("workspace root"));
    let child = find(&r, ProjectKind::Node, "acme-ui");
    assert_eq!(child.commands[0].program, "pnpm");
    find(&r, ProjectKind::Node, "shared");
}

#[test]
fn python_detection_and_fallback_note() {
    let t = TempDir::new().unwrap();
    w(
        t.path(),
        "uvapp/pyproject.toml",
        "[project]\nname = \"uvapp\"\n[project.scripts]\nserve-it = \"uvapp:main\"\n",
    );
    w(t.path(), "uvapp/uv.lock", "");
    w(
        t.path(),
        "poet/pyproject.toml",
        "[tool.poetry]\nname = \"poet\"\n",
    );
    w(t.path(), "poet/poetry.lock", "");
    w(
        t.path(),
        "poet/main.py",
        "from fastapi import FastAPI\napp = FastAPI()\n",
    );
    w(t.path(), "dj/manage.py", "");
    w(t.path(), "dj/.venv/Scripts/python.exe", "");
    w(t.path(), "plain/requirements.txt", "requests\n");
    let r = run(t.path());
    let uv = find(&r, ProjectKind::Python, "uvapp");
    assert_eq!(
        (uv.commands[0].program.as_str(), uv.commands[0].args.clone()),
        ("uv", vec!["run".to_string(), "serve-it".to_string()])
    );
    let po = find(&r, ProjectKind::Python, "poet");
    assert_eq!(po.commands[0].program, "poetry");
    assert!(po.commands[0].args.contains(&"uvicorn".to_string()));
    let dj = find(&r, ProjectKind::Python, "dj");
    assert!(dj.commands[0].program.ends_with("python.exe"));
    assert_eq!(dj.commands[0].args, ["manage.py", "runserver"]);
    let plain = find(&r, ProjectKind::Python, "plain");
    assert!(plain.commands.is_empty());
    assert_eq!(plain.notes.as_deref(), Some("Không đoán được lệnh chạy"));
}

#[test]
fn rust_compose_go() {
    let t = TempDir::new().unwrap();
    w(
        t.path(),
        "rs/Cargo.toml",
        "[workspace]\nmembers=[\"app\"]\n",
    );
    w(
        t.path(),
        "rs/app/Cargo.toml",
        "[package]\nname = \"acme-app\"\nversion = \"0.1.0\"\n",
    );
    w(t.path(), "rs/app/src/main.rs", "fn main(){}");
    w(
        t.path(),
        "rs/lib/Cargo.toml",
        "[package]\nname = \"acme-lib\"\n",
    );
    w(t.path(), "dc/docker-compose.yml", "services: {}\n");
    w(t.path(), "dc/compose.override.yaml", "services: {}\n");
    w(t.path(), "g/go.mod", "module example.com/acme\n");
    w(
        t.path(),
        "g/cmd/server/main.go",
        "package main\nfunc main(){}\n",
    );
    w(t.path(), "g/cmd/tool/util.go", "package tool\n");
    w(t.path(), "g2/go.mod", "module example.com/g2\n");
    w(t.path(), "g2/main.go", "package main\n");
    let r = run(t.path());
    let app = find(&r, ProjectKind::Rust, "acme-app");
    assert_eq!(app.commands[0].args, ["run", "-p", "acme-app"]);
    let ws = find(&r, ProjectKind::Rust, "rs");
    assert_eq!(
        ws.commands
            .iter()
            .map(|c| c.label.as_str())
            .collect::<Vec<_>>(),
        ["Build", "Test"]
    );
    assert!(!all_projects(&r).iter().any(|p| p.name == "acme-lib"));
    let dc = find(&r, ProjectKind::Compose, "dc");
    assert_eq!(dc.commands.len(), 4);
    assert_eq!(
        dc.commands[0].args,
        ["compose", "-f", "compose.override.yaml", "up"]
    );
    let g = find(&r, ProjectKind::Go, "g");
    assert_eq!(g.commands[0].args, ["run", "./cmd/server"]);
    assert_eq!(g.commands.len(), 2);
    assert_eq!(g.commands[1].args, ["test", "./..."]);
    assert_eq!(
        find(&r, ProjectKind::Go, "g2").commands[0].args,
        ["run", "."]
    );
}

#[test]
fn worktree_git_file_grouping() {
    let t = TempDir::new().unwrap();
    let main = t.path().join("acme");
    w(t.path(), "acme/.git/HEAD", "ref: refs/heads/main");
    w(
        t.path(),
        "acme/.git/worktrees/wt1/HEAD",
        "ref: refs/heads/feat-1",
    );
    w(
        t.path(),
        "acme/package.json",
        r#"{"name":"acme","scripts":{"dev":"x"}}"#,
    );
    let gitdir = main.join(".git").join("worktrees").join("wt1");
    w(
        t.path(),
        "copies/wt1/.git",
        &format!("gitdir: {}\n", gitdir.display()),
    );
    w(
        t.path(),
        "copies/wt1/package.json",
        r#"{"name":"acme","scripts":{"dev":"x"}}"#,
    );
    let r = scan(
        &[t.path().to_path_buf()],
        &ScanOptions::default(),
        &AtomicBool::new(false),
        |_| {},
    );
    let wt = repo_named(&r, "wt1");
    assert_eq!(wt.branch.as_deref(), Some("feat-1"));
    assert_eq!(wt.worktree_of.as_deref(), Some(main.as_path()));
    let groups = group(&r.repos);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].main.name, "acme");
    assert_eq!(groups[0].worktrees.len(), 1);
}

#[test]
fn claude_and_dot_worktrees_grouping() {
    let t = TempDir::new().unwrap();
    w(t.path(), "acme/.git/HEAD", "ref: refs/heads/main");
    w(
        t.path(),
        "acme/package.json",
        r#"{"name":"acme","scripts":{"dev":"x"}}"#,
    );
    w(
        t.path(),
        "acme/.claude/worktrees/agent-1/package.json",
        r#"{"name":"acme","scripts":{"dev":"x"}}"#,
    );
    w(t.path(), "acme/.claude/settings.json", "{}");
    w(
        t.path(),
        "acme/.claude/other/package.json",
        r#"{"name":"nope","scripts":{"dev":"x"}}"#,
    );
    w(t.path(), "acme/.worktrees/feat/.git", "gitdir: nowhere\n");
    let r = run(t.path());
    let groups = group(&r.repos);
    assert_eq!(
        groups.len(),
        1,
        "{:?}",
        r.repos.iter().map(|x| &x.path).collect::<Vec<_>>()
    );
    let names: Vec<&str> = groups[0]
        .worktrees
        .iter()
        .map(|x| x.name.as_str())
        .collect();
    assert_eq!(names, ["agent-1", "feat"]);
    assert!(groups[0]
        .worktrees
        .iter()
        .all(|x| x.worktree_of.as_deref() == Some(t.path().join("acme").as_path())));
    // The main repo does not absorb worktree projects, and `.claude/other` is not scanned.
    assert_eq!(groups[0].main.projects.len(), 1);
    assert_eq!(groups[0].worktrees[0].projects.len(), 1);
}

#[test]
fn repo_less_copy_and_nested_repo() {
    let t = TempDir::new().unwrap();
    w(t.path(), "copy/Acme.sln", "");
    w(t.path(), "copy/src/Acme.Web/Acme.Web.csproj", WEB_CSPROJ);
    w(
        t.path(),
        "outer/.git/HEAD",
        "0123456789abcdef0123456789abcdef01234567\n",
    );
    w(
        t.path(),
        "outer/vendor/inner/.git/HEAD",
        "ref: refs/heads/dev",
    );
    w(
        t.path(),
        "outer/vendor/inner/package.json",
        r#"{"name":"inner","scripts":{"dev":"x"}}"#,
    );
    let r = run(t.path());
    let copy = repo_named(&r, "copy");
    assert_eq!(copy.branch, None);
    assert_eq!(copy.worktree_of, None);
    assert_eq!(copy.projects.len(), 2);
    assert_eq!(
        repo_named(&r, "outer").branch.as_deref(),
        Some("HEAD@0123456")
    );
    assert_eq!(repo_named(&r, "inner").projects.len(), 1);
    assert!(repo_named(&r, "outer").projects.is_empty());
}

#[test]
fn skip_dirs_and_depth() {
    let t = TempDir::new().unwrap();
    let pj = r#"{"name":"x","scripts":{"dev":"x"}}"#;
    for d in [
        "node_modules",
        "bin",
        "obj",
        "dist",
        "out",
        "target",
        "artifacts",
        ".venv",
        "venv",
        "__pycache__",
        "coverage",
        ".next",
        ".angular",
        ".vs",
    ] {
        w(t.path(), &format!("repo/{d}/hidden/package.json"), pj);
    }
    w(t.path(), "repo/.git/HEAD", "ref: refs/heads/main");
    w(
        t.path(),
        "repo/a/b/c/d/e/package.json",
        r#"{"name":"depth5","scripts":{"dev":"x"}}"#,
    );
    w(
        t.path(),
        "repo/a/b/c/d/e/f/package.json",
        r#"{"name":"depth6","scripts":{"dev":"x"}}"#,
    );
    w(
        t.path(),
        "repo/shallow/package.json",
        r#"{"name":"shallow","scripts":{"dev":"x"}}"#,
    );
    let r = run(t.path());
    let names: Vec<&str> = all_projects(&r).iter().map(|p| p.name.as_str()).collect();
    assert!(!names.contains(&"x"), "skipped dirs leaked: {names:?}");
    assert!(names.contains(&"depth5") && names.contains(&"shallow"));
    assert!(!names.contains(&"depth6"));
    let o = ScanOptions {
        max_depth: 2,
        ..Default::default()
    };
    let r = run_opts(t.path(), &o);
    let names: Vec<&str> = all_projects(&r).iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["shallow"]);
}

#[test]
fn cancel_and_caps() {
    let t = TempDir::new().unwrap();
    for i in 0..20 {
        w(t.path(), &format!("r{i}/.git/HEAD"), "ref: refs/heads/main");
    }
    let cancel = AtomicBool::new(true);
    let res = scan(
        &[t.path().to_path_buf()],
        &ScanOptions::default(),
        &cancel,
        |_| {},
    );
    assert!(res.cancelled && res.repos.is_empty());

    // Cancel mid-scan from the callback.
    let cancel = AtomicBool::new(false);
    let mut done = false;
    let res = scan(
        &[t.path().to_path_buf()],
        &ScanOptions::default(),
        &cancel,
        |e| match e {
            ScanEvent::RepoFound(_) => cancel.store(true, Ordering::Relaxed),
            ScanEvent::Done => done = true,
            _ => {}
        },
    );
    assert!(res.cancelled && res.repos.len() < 20 && done);

    let o = ScanOptions {
        max_entries: 5,
        ..Default::default()
    };
    let res = run_opts(t.path(), &o);
    assert!(res.truncated && res.repos.len() < 20);
}

#[test]
fn streaming_events() {
    let t = TempDir::new().unwrap();
    for i in 0..5 {
        w(t.path(), &format!("r{i}/.git/HEAD"), "ref: refs/heads/main");
    }
    let o = ScanOptions {
        progress_every: 2,
        ..Default::default()
    };
    let mut found = 0;
    let mut progress = 0;
    let mut last_done = false;
    scan(
        &[t.path().to_path_buf()],
        &o,
        &AtomicBool::new(false),
        |e| {
            last_done = false;
            match e {
                ScanEvent::RepoFound(_) => found += 1,
                ScanEvent::Progress { .. } => progress += 1,
                ScanEvent::Done => last_done = true,
            }
        },
    );
    assert_eq!(found, 5);
    assert!(progress >= 1 && last_done);
}

#[test]
fn junction_not_followed() {
    let t = TempDir::new().unwrap();
    let target = t.path().join("target_repo");
    w(&target, ".git/HEAD", "ref: refs/heads/main");
    w(
        &target,
        "package.json",
        r#"{"name":"linked","scripts":{"dev":"x"}}"#,
    );
    let scan_root = t.path().join("root");
    fs::create_dir_all(&scan_root).unwrap();
    let link = scan_root.join("link");
    let ok = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&link)
        .arg(&target)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !ok {
        eprintln!("junction creation unavailable, skipping");
        return;
    }
    let r = run(&scan_root);
    assert!(r.repos.is_empty(), "junction was followed: {:?}", r.repos);
    // remove the junction without touching the target
    let _ = fs::remove_dir(&link);
}

#[test]
fn serde_roundtrip() {
    let t = TempDir::new().unwrap();
    dotnet_repo(t.path());
    let r = run(t.path());
    let json = serde_json::to_string(&r.repos).unwrap();
    let back: Vec<Repo> = serde_json::from_str(&json).unwrap();
    assert_eq!(back, r.repos);
}
