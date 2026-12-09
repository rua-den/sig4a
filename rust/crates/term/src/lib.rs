//! cu-term: terminal sessions over Windows ConPTY (via `alacritty_terminal`) and an egui widget
//! that renders them. Windows only.
//!
//! Each [`Session`] runs a shell (or a command inside a shell) over ConPTY. Its whole process
//! tree lives in a Job Object, so dropping the session or calling [`Session::kill`] leaves no
//! orphans. [`SessionManager`] owns sessions and hands out stable `u64` ids; [`TerminalView`]
//! draws one session and forwards keyboard / mouse input.
//!
//! ```no_run
//! use cu_term::{default_shell, SessionManager, SpawnOptions, TerminalView};
//!
//! # fn demo(ctx: egui::Context, ui: &mut egui::Ui) -> std::io::Result<()> {
//! // Once: repaint the UI whenever any terminal has new output.
//! let mut mgr = SessionManager::new(Box::new(move || ctx.request_repaint()));
//!
//! // Open `claude` in a folder under a specific profile; the shell stays open afterwards.
//! let mut opts = SpawnOptions::for_shell(&default_shell(), Some("claude"));
//! opts.cwd = Some(r"D:\src\my-repo".into());
//! opts.env.push(("CLAUDE_CONFIG_DIR".into(), r"C:\Users\me\.claude-work".into()));
//! let id = mgr.create(opts)?;
//!
//! // Every frame: draw it.
//! if let Some(session) = mgr.get_mut(id) {
//!     let out = TerminalView::new().show(ui, session);
//!     if let Some(url) = out.clicked_url {
//!         // Ctrl+click on a link: open it yourself.
//!         let _ = url;
//!     }
//! }
//!
//! // Stop politely (Ctrl+C, then kill after 3 s), and drop it when closed.
//! mgr.get(id).unwrap().stop();
//! mgr.remove(id);
//! # Ok(()) }
//! ```

#[cfg(not(windows))]
compile_error!("cu-term only supports Windows (ConPTY + Job Objects).");

mod job;
mod keys;
mod links;
mod manager;
mod palette;
mod session;
mod shell;
mod view;

pub use keys::encode_key;
pub use manager::{SessionInfo, SessionManager};
pub use session::{Session, SessionState, SpawnOptions, HISTORY_LINES, STOP_GRACE};
pub use shell::{default_shell, detect_shells, find_shell, DetectedShell, ShellKind};
pub use view::{TerminalResponse, TerminalView};
