//! Integration tests that spawn real processes over ConPTY.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cu_term::{find_shell, Session, SessionManager, SessionState, ShellKind, SpawnOptions};

fn cmd_opts(args: &[&str]) -> SpawnOptions {
    let shell = find_shell(ShellKind::Cmd).expect("cmd exists");
    let mut o = SpawnOptions::for_shell(&shell, None);
    o.args = args.iter().map(|s| s.to_string()).collect();
    o.raw_args = true;
    o
}

fn wait_for(what: &str, timeout: Duration, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + timeout;
    while Instant::now() < end {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("timed out waiting for {what}");
}

#[test]
fn echo_appears_in_grid_and_exit_code_is_captured() {
    let mut mgr = SessionManager::new(Box::new(|| {}));
    let id = mgr
        .create(cmd_opts(&["/c", "echo", "hello-cu-term"]))
        .unwrap();
    {
        let s = mgr.get(id).unwrap();
        wait_for("echo output", Duration::from_secs(15), || {
            s.visible_text().contains("hello-cu-term")
        });
        wait_for("exit", Duration::from_secs(15), || !s.is_alive());
        assert_eq!(s.state(), SessionState::Exited(Some(0)));
    }
    assert_eq!(mgr.list().len(), 1);
    assert!(mgr.remove(id));
    assert!(mgr.get(id).is_none());
}

#[test]
fn notify_fires_on_output() {
    let hits = Arc::new(AtomicUsize::new(0));
    let h = hits.clone();
    let _s = Session::spawn(
        7,
        cmd_opts(&["/c", "echo", "x"]),
        Box::new(move || {
            h.fetch_add(1, Ordering::SeqCst);
        }),
    )
    .unwrap();
    wait_for("notify", Duration::from_secs(15), || {
        hits.load(Ordering::SeqCst) > 0
    });
}

#[test]
fn env_and_cwd_are_applied() {
    let dir = tempfile::tempdir().unwrap();
    let mut o = cmd_opts(&[
        "/c",
        "echo",
        "%CU_TERM_VAR%",
        "&",
        "cd",
        "&",
        "ping",
        "-n",
        "4",
        "127.0.0.1",
        ">nul",
    ]);
    o.cwd = Some(dir.path().to_path_buf());
    o.env.push(("CU_TERM_VAR".into(), "var-ok-123".into()));
    let s = Session::spawn(1, o, Box::new(|| {})).unwrap();
    wait_for("env output", Duration::from_secs(15), || {
        s.visible_text().contains("var-ok-123")
    });
    let leaf = dir
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    wait_for("cwd output", Duration::from_secs(15), || {
        s.visible_text().contains(&leaf)
    });
}

fn spawn_ping() -> Session {
    let s = Session::spawn(
        2,
        cmd_opts(&["/c", "ping", "-n", "30", "127.0.0.1"]),
        Box::new(|| {}),
    )
    .unwrap();
    wait_for("ping running", Duration::from_secs(15), || {
        s.process_count() >= 2 && s.visible_text().contains("Pinging")
    });
    s
}

#[test]
fn kill_leaves_no_surviving_processes() {
    let s = spawn_ping();
    assert!(s.is_alive());
    s.kill();
    wait_for("job empty", Duration::from_secs(10), || {
        s.process_count() == 0
    });
    wait_for("exited", Duration::from_secs(10), || !s.is_alive());
}

#[test]
fn stop_ends_the_process_tree() {
    let s = spawn_ping();
    s.stop();
    // Ctrl+C normally ends ping at once; the 3 s fallback kills it otherwise.
    wait_for("job empty", Duration::from_secs(10), || {
        s.process_count() == 0
    });
    wait_for("exited", Duration::from_secs(10), || !s.is_alive());
}

#[test]
fn dropping_session_kills_tree() {
    let s = spawn_ping();
    assert!(s.process_count() >= 2);
    drop(s); // KILL_ON_JOB_CLOSE; must not hang.
}

#[test]
fn resize_updates_size() {
    let mut s = Session::spawn(3, cmd_opts(&[]), Box::new(|| {})).unwrap();
    s.resize(120, 40, 8, 16);
    assert_eq!(s.size(), (120, 40));
    s.kill();
}

#[test]
fn view_renders_headless_and_resizes_pty() {
    let mut s = Session::spawn(
        4,
        cmd_opts(&[
            "/c",
            "echo",
            "hello-view",
            "&",
            "ping",
            "-n",
            "3",
            "127.0.0.1",
            ">nul",
        ]),
        Box::new(|| {}),
    )
    .unwrap();
    wait_for("echo output", Duration::from_secs(15), || {
        s.visible_text().contains("hello-view")
    });
    let ctx = egui::Context::default();
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 400.0),
        )),
        ..Default::default()
    };
    for _ in 0..2 {
        let mut full = ctx.run_ui(input.clone(), |ui| {
            let out = cu_term::TerminalView::new().show(ui, &mut s);
            assert!(out.clicked_url.is_none());
        });
        full.textures_delta.clear();
    }
    let (cols, rows) = s.size();
    assert!(cols > 40 && rows > 10, "size {cols}x{rows}");
    s.kill();
}
