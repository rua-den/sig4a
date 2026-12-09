//! A single terminal session: ConPTY child + alacritty `Term` + job object.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::tty::{self, Shell};

use crate::job::Job;
use crate::shell::DetectedShell;

/// How long `stop()` waits after Ctrl+C before force-killing the process tree.
pub const STOP_GRACE: Duration = Duration::from_secs(3);
/// Scrollback length in lines.
pub const HISTORY_LINES: usize = 10_000;

/// Lifecycle state of a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    /// Process launched, no output seen yet (shown as "starting" in the UI).
    Starting,
    /// Output has been received and the process is alive.
    Running,
    /// Process ended with this exit code (`None` if it could not be read).
    Exited(Option<i32>),
}

/// How to launch a session.
#[derive(Debug, Clone)]
pub struct SpawnOptions {
    /// Program to run (shell executable).
    pub program: String,
    /// Program arguments.
    pub args: Vec<String>,
    /// Pass `args` to CreateProcess verbatim instead of applying Windows quoting (for `cmd`).
    pub raw_args: bool,
    /// Working directory.
    pub cwd: Option<PathBuf>,
    /// Extra environment variables (e.g. `CLAUDE_CONFIG_DIR`).
    pub env: Vec<(String, String)>,
    /// Initial size in character cells.
    pub cols: u16,
    pub rows: u16,
    /// Initial tab title.
    pub title: String,
}

impl SpawnOptions {
    /// Options for `shell`, optionally running `command` and keeping the shell open afterwards.
    pub fn for_shell(shell: &DetectedShell, command: Option<&str>) -> Self {
        let (args, raw_args) = shell.launch(command);
        Self {
            program: shell.program.clone(),
            args,
            raw_args,
            cwd: None,
            env: Vec::new(),
            cols: 100,
            rows: 30,
            title: shell.kind.label().to_string(),
        }
    }
}

/// State shared between the PTY reader thread and the UI thread.
struct Shared {
    notify: Box<dyn Fn() + Send + Sync>,
    output_seen: AtomicBool,
    /// `Some(code)` once the child exited.
    exit: Mutex<Option<Option<i32>>>,
    osc_title: Mutex<Option<String>>,
    sender: OnceLock<EventLoopSender>,
}

/// Receives terminal events on the PTY reader thread.
#[derive(Clone)]
pub(crate) struct Listener(Arc<Shared>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let s = &self.0;
        match event {
            Event::Wakeup => {
                s.output_seen.store(true, Ordering::Release);
            }
            Event::ChildExit(status) => {
                let mut exit = s.exit.lock().unwrap();
                if exit.is_none() {
                    *exit = Some(status.code());
                }
            }
            Event::Exit => {
                s.exit.lock().unwrap().get_or_insert(None);
            }
            Event::Title(t) => *s.osc_title.lock().unwrap() = Some(t),
            Event::ResetTitle => *s.osc_title.lock().unwrap() = None,
            // Replies the application asked for (cursor position reports etc.).
            Event::PtyWrite(text) => {
                if let Some(tx) = s.sender.get() {
                    let _ = tx.send(Msg::Input(Cow::Owned(text.into_bytes())));
                }
            }
            _ => {}
        }
        (s.notify)();
    }
}

/// Terminal dimensions in cells.
struct Dims {
    cols: usize,
    rows: usize,
}

impl Dimensions for Dims {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// Per-session UI state used by the egui view.
#[derive(Default)]
pub(crate) struct ViewState {
    pub scroll_accum: f32,
}

/// A running (or finished) terminal session.
pub struct Session {
    id: u64,
    title: String,
    custom_title: bool,
    cwd: Option<PathBuf>,
    term: Arc<FairMutex<Term<Listener>>>,
    shared: Arc<Shared>,
    job: Arc<Job>,
    started: Instant,
    size: (u16, u16),
    stopping: AtomicBool,
    pub(crate) view: ViewState,
}

fn window_size(cols: u16, rows: u16, cell_w: u16, cell_h: u16) -> WindowSize {
    WindowSize {
        num_lines: rows,
        num_cols: cols,
        cell_width: cell_w,
        cell_height: cell_h,
    }
}

impl Session {
    /// Spawns the shell over ConPTY. `notify` is called (from the reader thread) whenever new
    /// output or a state change arrives, so the UI can request a repaint.
    pub fn spawn(
        id: u64,
        opts: SpawnOptions,
        notify: Box<dyn Fn() + Send + Sync>,
    ) -> io::Result<Self> {
        let (cols, rows) = (opts.cols.max(2), opts.rows.max(1));
        let mut env: HashMap<String, String> = opts.env.iter().cloned().collect();
        env.entry("COLORTERM".into())
            .or_insert_with(|| "truecolor".into());
        let pty_opts = tty::Options {
            shell: Some(Shell::new(opts.program.clone(), opts.args.clone())),
            working_directory: opts.cwd.clone(),
            drain_on_exit: true,
            env,
            escape_args: !opts.raw_args,
        };
        let pty = tty::new(&pty_opts, window_size(cols, rows, 8, 16), id)?;

        let job = Job::new()?;
        if let Some(pid) = pty.child_watcher().pid() {
            job.assign_pid(pid.get())?;
        }

        let shared = Arc::new(Shared {
            notify,
            output_seen: AtomicBool::new(false),
            exit: Mutex::new(None),
            osc_title: Mutex::new(None),
            sender: OnceLock::new(),
        });
        let listener = Listener(shared.clone());
        let config = Config {
            scrolling_history: HISTORY_LINES,
            ..Config::default()
        };
        let dims = Dims {
            cols: cols as usize,
            rows: rows as usize,
        };
        let term = Arc::new(FairMutex::new(Term::new(config, &dims, listener.clone())));
        let event_loop = EventLoop::new(term.clone(), listener, pty, true, false)?;
        let _ = shared.sender.set(event_loop.channel());
        // The thread owns the loop and the PTY; it ends when the child exits or on Shutdown.
        drop(event_loop.spawn());

        Ok(Self {
            id,
            title: opts.title,
            custom_title: false,
            cwd: opts.cwd,
            term,
            shared,
            job: Arc::new(job),
            started: Instant::now(),
            size: (cols, rows),
            stopping: AtomicBool::new(false),
            view: ViewState::default(),
        })
    }

    /// Stable id assigned at creation.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Display title: explicit title if set, else the title the program set via OSC, else the default.
    pub fn title(&self) -> String {
        if !self.custom_title {
            if let Some(t) = self.shared.osc_title.lock().unwrap().as_ref() {
                return t.clone();
            }
        }
        self.title.clone()
    }

    /// Sets an explicit title (overrides program-provided titles).
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = title.into();
        self.custom_title = true;
    }

    /// Working directory the session was started in.
    pub fn cwd(&self) -> Option<&std::path::Path> {
        self.cwd.as_deref()
    }

    /// Current lifecycle state.
    pub fn state(&self) -> SessionState {
        if let Some(code) = *self.shared.exit.lock().unwrap() {
            SessionState::Exited(code)
        } else if self.shared.output_seen.load(Ordering::Acquire)
            || self.started.elapsed() > Duration::from_secs(2)
        {
            SessionState::Running
        } else {
            SessionState::Starting
        }
    }

    /// `true` until the child has exited.
    pub fn is_alive(&self) -> bool {
        !matches!(self.state(), SessionState::Exited(_))
    }

    /// Sends raw bytes to the child's stdin.
    pub fn write(&self, bytes: impl Into<Vec<u8>>) {
        let bytes: Vec<u8> = bytes.into();
        if bytes.is_empty() {
            return;
        }
        if let Some(tx) = self.shared.sender.get() {
            let _ = tx.send(Msg::Input(Cow::Owned(bytes)));
        }
    }

    /// Resizes the grid and the PTY. No-op when the size is unchanged.
    pub fn resize(&mut self, cols: u16, rows: u16, cell_w: u16, cell_h: u16) {
        let (cols, rows) = (cols.max(2), rows.max(1));
        if self.size == (cols, rows) {
            return;
        }
        self.size = (cols, rows);
        self.term.lock().resize(Dims {
            cols: cols as usize,
            rows: rows as usize,
        });
        if let Some(tx) = self.shared.sender.get() {
            let _ = tx.send(Msg::Resize(window_size(cols, rows, cell_w, cell_h)));
        }
    }

    /// Current size in cells (`cols`, `rows`).
    pub fn size(&self) -> (u16, u16) {
        self.size
    }

    /// Asks the process to stop: sends Ctrl+C (ETX), then kills the whole process tree after
    /// [`STOP_GRACE`] if it is still alive. Returns immediately.
    pub fn stop(&self) {
        if !self.is_alive() || self.stopping.swap(true, Ordering::AcqRel) {
            return;
        }
        self.write(vec![0x03]);
        let shared = self.shared.clone();
        let job = self.job.clone();
        std::thread::spawn(move || {
            let deadline = Instant::now() + STOP_GRACE;
            while Instant::now() < deadline {
                if shared.exit.lock().unwrap().is_some() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            job.terminate(1);
        });
    }

    /// Kills the whole process tree immediately.
    pub fn kill(&self) {
        self.job.terminate(1);
    }

    /// Number of processes still alive in this session's job (shell and its descendants).
    pub fn process_count(&self) -> u32 {
        self.job.active_processes()
    }

    /// Plain text of the visible screen, one line per row, trailing spaces trimmed.
    pub fn visible_text(&self) -> String {
        let term = self.term.lock();
        let grid = term.grid();
        let mut out = String::new();
        for row in 0..grid.screen_lines() {
            let line: String = (0..grid.columns())
                .map(|c| grid[Line(row as i32)][Column(c)].c)
                .collect();
            out.push_str(line.trim_end());
            out.push('\n');
        }
        out
    }

    /// Locks the terminal state for rendering (used by the view).
    pub(crate) fn term(&self) -> &Arc<FairMutex<Term<Listener>>> {
        &self.term
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Kill the tree first so the reader thread sees the child exit, then stop the loop.
        self.job.terminate(1);
        if let Some(tx) = self.shared.sender.get() {
            let _ = tx.send(Msg::Shutdown);
        }
    }
}
