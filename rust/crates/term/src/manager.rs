//! Owns all terminal sessions and hands out stable ids.

use std::io;
use std::sync::Arc;

use crate::session::{Session, SessionState, SpawnOptions};

/// Lightweight description of a session for lists and tabs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    pub id: u64,
    pub title: String,
    pub cwd: Option<std::path::PathBuf>,
    pub state: SessionState,
}

/// A set of sessions in creation order. Ids are never reused.
pub struct SessionManager {
    sessions: Vec<Session>,
    next_id: u64,
    notify: Arc<dyn Fn() + Send + Sync>,
}

impl SessionManager {
    /// `notify` is invoked from reader threads whenever any session has new output
    /// (typically `move || ctx.request_repaint()`).
    pub fn new(notify: Box<dyn Fn() + Send + Sync>) -> Self {
        Self {
            sessions: Vec::new(),
            next_id: 1,
            notify: Arc::from(notify),
        }
    }

    /// Spawns a new session and returns its id.
    pub fn create(&mut self, opts: SpawnOptions) -> io::Result<u64> {
        let id = self.next_id;
        let n = self.notify.clone();
        let session = Session::spawn(id, opts, Box::new(move || n()))?;
        self.next_id += 1;
        self.sessions.push(session);
        Ok(id)
    }

    /// Snapshot of all sessions in creation order.
    pub fn list(&self) -> Vec<SessionInfo> {
        self.sessions
            .iter()
            .map(|s| SessionInfo {
                id: s.id(),
                title: s.title(),
                cwd: s.cwd().map(Into::into),
                state: s.state(),
            })
            .collect()
    }

    pub fn get(&self, id: u64) -> Option<&Session> {
        self.sessions.iter().find(|s| s.id() == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Session> {
        self.sessions.iter_mut().find(|s| s.id() == id)
    }

    /// Removes a session; dropping it kills its process tree.
    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.sessions.len();
        self.sessions.retain(|s| s.id() != id);
        self.sessions.len() != before
    }

    /// Number of sessions whose process is still alive.
    pub fn alive_count(&self) -> usize {
        self.sessions.iter().filter(|s| s.is_alive()).count()
    }

    /// Kills every session's process tree immediately (used on "quit for real").
    pub fn kill_all(&self) {
        for s in &self.sessions {
            s.kill();
        }
    }
}
