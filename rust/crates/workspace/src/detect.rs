//! Marker-file detectors. They only read bounded marker files, never run anything.

use crate::model::{Command, Project, ProjectKind};
use crate::util::{parse_json_lenient, read_capped, toml_kv};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub(crate) struct DirInfo<'a> {
    pub path: &'a Path,
    pub files: &'a [String],
    pub dirs: &'a [String],
    pub repo_root: &'a Path,
}

impl DirInfo<'_> {
    fn has_file(&self, name: &str) -> bool {
        self.files.iter().any(|f| f.eq_ignore_ascii_case(name))
    }
    fn has_dir(&self, name: &str) -> bool {
        self.dirs.iter().any(|f| f.eq_ignore_ascii_case(name))
    }
    fn files_with_ext(&self, exts: &[&str]) -> Vec<&String> {
        let mut v: Vec<&String> = self
            .files
            .iter()
            .filter(|f| {
                let l = f.to_ascii_lowercase();
                exts.iter().any(|e| l.ends_with(e))
            })
            .collect();
        v.sort();
        v
    }
}

fn cmd(
    project_path: &Path,
    pname: &str,
    label: &str,
    program: &str,
    args: Vec<String>,
    cwd: &Path,
    primary: bool,
) -> Command {
    Command {
        id: format!("{}|{}|{}", project_path.display(), pname, label),
        label: label.to_string(),
        program: program.to_string(),
        args,
        cwd: cwd.to_path_buf(),
        env: Vec::new(),
        primary,
    }
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

fn dir_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

pub(crate) fn detect_all(d: &DirInfo) -> Vec<Project> {
    let mut out = Vec::new();
    detect_dotnet(d, &mut out);
    detect_angular(d, &mut out);
    detect_node(d, &mut out);
    detect_python(d, &mut out);
    detect_rust(d, &mut out);
    detect_compose(d, &mut out);
    detect_go(d, &mut out);
    out
}

// ---------------------------------------------------------------- .NET

fn is_test_name(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    [
        ".tests",
        ".test",
        ".unittests",
        ".integrationtests",
        ".e2etests",
        ".architecturetests",
    ]
    .iter()
    .any(|suf| l.ends_with(suf))
}

fn csproj_runnable(path: &Path) -> bool {
    let stem = path
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if is_test_name(&stem) {
        return false;
    }
    let Some(text) = read_capped(path) else {
        return false;
    };
    let l = text.to_ascii_lowercase();
    let compact: String = l.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.contains("<istestproject>true<") {
        return false;
    }
    let sdk = ["web", "razor", "blazorwebassembly", "worker"]
        .iter()
        .any(|k| l.contains(&format!("sdk=\"microsoft.net.sdk.{k}\"")));
    let exe = compact.contains("<outputtype>exe<") || compact.contains("<outputtype>winexe<");
    sdk || exe
}

fn launch_profiles(csproj_dir: &Path) -> Vec<String> {
    let p = csproj_dir.join("Properties").join("launchSettings.json");
    let Some(v) = read_capped(&p).and_then(|t| parse_json_lenient(&t)) else {
        return vec![];
    };
    let Some(profiles) = v.get("profiles").and_then(Value::as_object) else {
        return vec![];
    };
    profiles
        .iter()
        .filter(|(_, p)| p.get("commandName").and_then(Value::as_str) == Some("Project"))
        .map(|(n, _)| n.clone())
        .collect()
}

fn detect_dotnet(d: &DirInfo, out: &mut Vec<Project>) {
    for f in d.files_with_ext(&[".csproj"]) {
        let path = d.path.join(f);
        if !csproj_runnable(&path) {
            continue;
        }
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let csproj = path.display().to_string();
        let mut commands = Vec::new();
        let profiles = launch_profiles(d.path);
        if profiles.is_empty() {
            commands.push(cmd(
                d.path,
                &name,
                "Run",
                "dotnet",
                s(&["run", "--project", &csproj]),
                d.path,
                true,
            ));
        } else {
            for (i, p) in profiles.iter().enumerate() {
                commands.push(cmd(
                    d.path,
                    &name,
                    &format!("Run \u{b7} {p}"),
                    "dotnet",
                    s(&["run", "--project", &csproj, "--launch-profile", p]),
                    d.path,
                    i == 0,
                ));
            }
        }
        out.push(Project {
            kind: ProjectKind::Dotnet,
            name,
            path: d.path.to_path_buf(),
            commands,
            notes: None,
        });
    }
    for f in d.files_with_ext(&[".sln", ".slnx"]) {
        let path = d.path.join(f);
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let sln = path.display().to_string();
        let mut commands = vec![
            cmd(
                d.path,
                &name,
                "Build",
                "dotnet",
                s(&["build", &sln]),
                d.path,
                false,
            ),
            cmd(
                d.path,
                &name,
                "Test",
                "dotnet",
                s(&["test", &sln]),
                d.path,
                false,
            ),
        ];
        if let Some(text) = read_capped(&path) {
            let mut seen: Vec<PathBuf> = Vec::new();
            for tok in text.split('"') {
                if !tok.to_ascii_lowercase().ends_with(".csproj") {
                    continue;
                }
                let proj = d.path.join(tok.replace('\\', "/"));
                if seen.contains(&proj) || !proj.is_file() || !csproj_runnable(&proj) {
                    continue;
                }
                seen.push(proj.clone());
                let pname = proj.file_stem().unwrap().to_string_lossy().into_owned();
                commands.push(cmd(
                    d.path,
                    &name,
                    &format!("Watch \u{b7} {pname}"),
                    "dotnet",
                    s(&["watch", "--project", &proj.display().to_string()]),
                    d.path,
                    false,
                ));
            }
        }
        out.push(Project {
            kind: ProjectKind::Dotnet,
            name,
            path: d.path.to_path_buf(),
            commands,
            notes: None,
        });
    }
}

// ---------------------------------------------------------------- Node helpers

fn read_package_json(dir: &Path) -> Option<Value> {
    read_capped(&dir.join("package.json")).and_then(|t| serde_json::from_str(&t).ok())
}

/// Package manager: `packageManager` field, else lockfile in dir or an ancestor up to the repo root.
fn package_manager(dir: &Path, repo_root: &Path, pkg: Option<&Value>) -> &'static str {
    if let Some(pm) = pkg
        .and_then(|p| p.get("packageManager"))
        .and_then(Value::as_str)
    {
        let name = pm.split('@').next().unwrap_or("");
        for known in ["pnpm", "yarn", "bun", "npm"] {
            if name == known {
                return known;
            }
        }
    }
    for anc in dir.ancestors() {
        for (file, pm) in [
            ("pnpm-lock.yaml", "pnpm"),
            ("yarn.lock", "yarn"),
            ("bun.lock", "bun"),
            ("bun.lockb", "bun"),
            ("package-lock.json", "npm"),
        ] {
            if anc.join(file).is_file() {
                return pm;
            }
        }
        if anc == repo_root {
            break;
        }
    }
    "npm"
}

fn script_args(pm: &str, script: &str) -> Vec<String> {
    match pm {
        "pnpm" | "yarn" => s(&[script]),
        _ => s(&["run", script]),
    }
}

// ---------------------------------------------------------------- Angular

fn detect_angular(d: &DirInfo, out: &mut Vec<Project>) {
    if !d.has_file("angular.json") {
        return;
    }
    let Some(v) = read_capped(&d.path.join("angular.json")).and_then(|t| parse_json_lenient(&t))
    else {
        return;
    };
    let Some(projects) = v.get("projects").and_then(Value::as_object) else {
        return;
    };
    let apps: Vec<&String> = projects
        .iter()
        .filter(|(_, p)| p.get("projectType").and_then(Value::as_str) == Some("application"))
        .map(|(n, _)| n)
        .collect();
    if apps.is_empty() {
        return;
    }
    let default_app = v
        .get("defaultProject")
        .and_then(Value::as_str)
        .and_then(|n| apps.iter().find(|a| a.as_str() == n))
        .copied()
        .unwrap_or(apps[0]);
    let pkg = read_package_json(d.path);
    let pm = package_manager(d.path, d.repo_root, pkg.as_ref());
    let has_start = pkg
        .as_ref()
        .and_then(|p| p.get("scripts"))
        .and_then(|s| s.get("start"))
        .is_some();
    let needs_install = !d.has_dir("node_modules");
    for app in apps {
        let mut commands = Vec::new();
        if app == default_app && has_start {
            commands.push(cmd(
                d.path,
                app,
                "Start",
                pm,
                script_args(pm, "start"),
                d.path,
                true,
            ));
        } else {
            commands.push(cmd(
                d.path,
                app,
                "Start",
                "npx",
                s(&["ng", "serve", app]),
                d.path,
                true,
            ));
        }
        if needs_install {
            commands.push(cmd(
                d.path,
                app,
                "Install",
                pm,
                s(&["install"]),
                d.path,
                false,
            ));
        }
        out.push(Project {
            kind: ProjectKind::Angular,
            name: app.clone(),
            path: d.path.to_path_buf(),
            commands,
            notes: None,
        });
    }
}

// ---------------------------------------------------------------- Node

fn detect_node(d: &DirInfo, out: &mut Vec<Project>) {
    if !d.has_file("package.json") || d.has_file("angular.json") {
        return;
    }
    // Angular library sub-projects: projects/<lib>/package.json under an angular.json root.
    let parent = d.path.parent();
    if parent
        .and_then(|p| p.file_name())
        .is_some_and(|n| n.eq_ignore_ascii_case("projects"))
        && parent
            .and_then(|p| p.parent())
            .is_some_and(|r| r.join("angular.json").is_file())
    {
        return;
    }
    let Some(pkg) = read_package_json(d.path) else {
        return;
    };
    let pm = package_manager(d.path, d.repo_root, Some(&pkg));
    let scripts = pkg.get("scripts").and_then(Value::as_object);
    let mut commands = Vec::new();
    let mut have_primary = false;
    let name = pkg
        .get("name")
        .and_then(Value::as_str)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| dir_name(d.path));
    if let Some(sc) = scripts {
        for script in ["dev", "start", "serve", "build", "test", "lint"] {
            if sc.contains_key(script) {
                let primary = !have_primary && matches!(script, "dev" | "start" | "serve");
                have_primary |= primary;
                commands.push(cmd(
                    d.path,
                    &name,
                    script,
                    pm,
                    script_args(pm, script),
                    d.path,
                    primary,
                ));
            }
        }
    }
    if commands.is_empty() {
        return;
    }
    let is_ws = d.has_file("pnpm-workspace.yaml")
        || d.has_file("turbo.json")
        || d.has_file("nx.json")
        || pkg.get("workspaces").is_some();
    let notes = is_ws.then(|| "workspace root".to_string());
    out.push(Project {
        kind: ProjectKind::Node,
        name,
        path: d.path.to_path_buf(),
        commands,
        notes,
    });
}

// ---------------------------------------------------------------- Python

fn detect_python(d: &DirInfo, out: &mut Vec<Project>) {
    let has_pyproject = d.has_file("pyproject.toml");
    let has_manage = d.has_file("manage.py");
    if !(has_pyproject || d.has_file("requirements.txt") || has_manage) {
        return;
    }
    let kv = if has_pyproject {
        read_capped(&d.path.join("pyproject.toml"))
            .map(|t| toml_kv(&t))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let name = kv
        .iter()
        .find(|(sec, k, _)| (sec == "project" || sec == "tool.poetry") && k == "name")
        .map(|(_, _, v)| v.clone())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| dir_name(d.path));

    #[derive(PartialEq)]
    enum Runner {
        Uv,
        Poetry,
        Venv(String),
        System,
    }
    let venv_py = d.path.join(".venv").join("Scripts").join("python.exe");
    let runner = if d.has_file("uv.lock") {
        Runner::Uv
    } else if d.has_file("poetry.lock") {
        Runner::Poetry
    } else if venv_py.is_file() {
        Runner::Venv(venv_py.display().to_string())
    } else {
        Runner::System
    };
    // Build (program, args) for "run python-ish thing": tool args like ["-m","uvicorn",..] or script args.
    let python_cmd = |py_args: Vec<String>| -> (String, Vec<String>) {
        match &runner {
            Runner::Uv => ("uv".into(), [s(&["run", "python"]), py_args].concat()),
            Runner::Poetry => ("poetry".into(), [s(&["run", "python"]), py_args].concat()),
            Runner::Venv(p) => (p.clone(), py_args),
            Runner::System => ("python".into(), py_args),
        }
    };
    let mut commands: Vec<Command> = Vec::new();
    let mut push = |label: &str, (program, args): (String, Vec<String>)| {
        let primary = commands.is_empty();
        commands.push(cmd(d.path, &name, label, &program, args, d.path, primary));
    };

    for (sec, k, _) in &kv {
        if (sec == "project.scripts" || sec == "tool.poetry.scripts") && !k.is_empty() {
            let c = match &runner {
                Runner::Uv => ("uv".to_string(), s(&["run", k])),
                Runner::Poetry => ("poetry".to_string(), s(&["run", k])),
                Runner::Venv(p) => {
                    let exe = Path::new(p).with_file_name(format!("{k}.exe"));
                    (exe.display().to_string(), vec![])
                }
                Runner::System => (k.clone(), vec![]),
            };
            push(k, c);
        }
    }
    if has_manage {
        push("runserver", python_cmd(s(&["manage.py", "runserver"])));
    }
    for module in ["main", "app"] {
        let file = d.path.join(format!("{module}.py"));
        if read_capped(&file).is_some_and(|t| t.contains("FastAPI(")) {
            let target = format!("{module}:app");
            let c = match &runner {
                Runner::Uv => (
                    "uv".to_string(),
                    s(&["run", "uvicorn", &target, "--reload"]),
                ),
                Runner::Poetry => (
                    "poetry".to_string(),
                    s(&["run", "uvicorn", &target, "--reload"]),
                ),
                _ => python_cmd(s(&["-m", "uvicorn", &target, "--reload"])),
            };
            push("uvicorn", c);
            break;
        }
    }
    let notes = commands
        .is_empty()
        .then(|| "Không đoán được lệnh chạy".to_string());
    out.push(Project {
        kind: ProjectKind::Python,
        name,
        path: d.path.to_path_buf(),
        commands,
        notes,
    });
}

// ---------------------------------------------------------------- Rust

fn detect_rust(d: &DirInfo, out: &mut Vec<Project>) {
    if !d.has_file("Cargo.toml") {
        return;
    }
    let Some(text) = read_capped(&d.path.join("Cargo.toml")) else {
        return;
    };
    let kv = toml_kv(&text);
    let pkg_name = kv
        .iter()
        .find(|(sec, k, _)| sec == "package" && k == "name")
        .map(|(_, _, v)| v.clone());
    let is_ws = kv.iter().any(|(sec, _, _)| sec == "workspace");
    let bins: Vec<String> = kv
        .iter()
        .filter(|(sec, k, _)| sec == "[bin]" && k == "name")
        .map(|(_, _, v)| v.clone())
        .collect();
    let has_main = d.path.join("src").join("main.rs").is_file();
    let name = pkg_name.clone().unwrap_or_else(|| dir_name(d.path));
    let mut commands = Vec::new();
    if let Some(pkg) = &pkg_name {
        if !bins.is_empty() {
            for (i, b) in bins.iter().enumerate() {
                commands.push(cmd(
                    d.path,
                    &name,
                    &format!("Run \u{b7} {b}"),
                    "cargo",
                    s(&["run", "-p", pkg, "--bin", b]),
                    d.path,
                    i == 0,
                ));
            }
        } else if has_main {
            commands.push(cmd(
                d.path,
                &name,
                "Run",
                "cargo",
                s(&["run", "-p", pkg]),
                d.path,
                true,
            ));
        }
    }
    if is_ws {
        commands.push(cmd(
            d.path,
            &name,
            "Build",
            "cargo",
            s(&["build"]),
            d.path,
            false,
        ));
        commands.push(cmd(
            d.path,
            &name,
            "Test",
            "cargo",
            s(&["test"]),
            d.path,
            false,
        ));
    }
    if !commands.is_empty() {
        out.push(Project {
            kind: ProjectKind::Rust,
            name,
            path: d.path.to_path_buf(),
            commands,
            notes: None,
        });
    }
}

// ---------------------------------------------------------------- Compose

fn detect_compose(d: &DirInfo, out: &mut Vec<Project>) {
    let mut files: Vec<&String> = d
        .files
        .iter()
        .filter(|f| {
            let l = f.to_ascii_lowercase();
            (l.starts_with("docker-compose") || l.starts_with("compose"))
                && (l.ends_with(".yml") || l.ends_with(".yaml"))
        })
        .collect();
    if files.is_empty() {
        return;
    }
    files.sort();
    let name = dir_name(d.path);
    let multi = files.len() > 1;
    let mut commands = Vec::new();
    for (i, f) in files.iter().enumerate() {
        let (up, down) = if multi {
            (format!("Up \u{b7} {f}"), format!("Down \u{b7} {f}"))
        } else {
            ("Up".to_string(), "Down".to_string())
        };
        commands.push(cmd(
            d.path,
            &name,
            &up,
            "docker",
            s(&["compose", "-f", f, "up"]),
            d.path,
            i == 0,
        ));
        commands.push(cmd(
            d.path,
            &name,
            &down,
            "docker",
            s(&["compose", "-f", f, "down"]),
            d.path,
            false,
        ));
    }
    out.push(Project {
        kind: ProjectKind::Compose,
        name,
        path: d.path.to_path_buf(),
        commands,
        notes: None,
    });
}

// ---------------------------------------------------------------- Go

fn dir_has_main_package(dir: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().to_ascii_lowercase();
        if n.ends_with(".go") && !n.ends_with("_test.go") {
            if let Some(t) = read_capped(&e.path()) {
                if t.lines().any(|l| l.trim() == "package main") {
                    return true;
                }
            }
        }
    }
    false
}

fn detect_go(d: &DirInfo, out: &mut Vec<Project>) {
    if !d.has_file("go.mod") {
        return;
    }
    let name = dir_name(d.path);
    let mut commands = Vec::new();
    if d.has_dir("cmd") {
        if let Ok(rd) = std::fs::read_dir(d.path.join("cmd")) {
            let mut subs: Vec<String> = rd
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            subs.sort();
            for sub in subs {
                if dir_has_main_package(&d.path.join("cmd").join(&sub)) {
                    let primary = commands.is_empty();
                    commands.push(cmd(
                        d.path,
                        &name,
                        &format!("Run \u{b7} {sub}"),
                        "go",
                        s(&["run", &format!("./cmd/{sub}")]),
                        d.path,
                        primary,
                    ));
                }
            }
        }
    }
    if commands.is_empty() && d.has_file("main.go") && dir_has_main_package(d.path) {
        commands.push(cmd(
            d.path,
            &name,
            "Run",
            "go",
            s(&["run", "."]),
            d.path,
            true,
        ));
    }
    commands.push(cmd(
        d.path,
        &name,
        "Test",
        "go",
        s(&["test", "./..."]),
        d.path,
        false,
    ));
    out.push(Project {
        kind: ProjectKind::Go,
        name,
        path: d.path.to_path_buf(),
        commands,
        notes: None,
    });
}
