//! Shell detection and launch-command construction.

use std::path::{Path, PathBuf};

/// Kinds of shell the terminal can host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShellKind {
    /// PowerShell 7+ (`pwsh.exe`).
    Pwsh,
    /// Windows PowerShell 5.1 (`powershell.exe`).
    WindowsPowerShell,
    /// `cmd.exe`.
    Cmd,
    /// Git Bash (`bash.exe` from Git for Windows).
    GitBash,
}

impl ShellKind {
    /// Short label for UI (pane title, picker).
    pub fn label(self) -> &'static str {
        match self {
            ShellKind::Pwsh => "PowerShell 7",
            ShellKind::WindowsPowerShell => "Windows PowerShell",
            ShellKind::Cmd => "cmd",
            ShellKind::GitBash => "Git Bash",
        }
    }
}

/// A shell found on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedShell {
    pub kind: ShellKind,
    /// Program to launch (absolute path, or a bare exe name resolved via PATH).
    pub program: String,
}

impl DetectedShell {
    /// Builds spawn arguments: an interactive shell, or one that runs `command` and stays open
    /// (`pwsh -NoLogo -NoExit -Command <cmd>`, `cmd /S /K "<cmd>"`, `bash -lc "<cmd>; exec bash"`).
    pub fn launch(&self, command: Option<&str>) -> (Vec<String>, bool) {
        let s = |v: &str| v.to_string();
        match (self.kind, command) {
            (ShellKind::Pwsh | ShellKind::WindowsPowerShell, None) => (vec![s("-NoLogo")], false),
            (ShellKind::Pwsh | ShellKind::WindowsPowerShell, Some(c)) => (
                vec![s("-NoLogo"), s("-NoExit"), s("-Command"), c.to_string()],
                false,
            ),
            // cmd has its own quoting rules: pass the command line through untouched.
            (ShellKind::Cmd, None) => (vec![], true),
            (ShellKind::Cmd, Some(c)) => (vec![s("/S"), s("/K"), format!("\"{c}\"")], true),
            (ShellKind::GitBash, None) => (vec![s("--login"), s("-i")], false),
            (ShellKind::GitBash, Some(c)) => (vec![s("-lc"), format!("{c}; exec bash")], false),
        }
    }
}

fn find_on_path(exe: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(exe))
        .find(|p| p.is_file())
}

fn to_string(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// Reads a `REG_SZ` value from `HKLM`.
fn hklm_string(subkey: &str, value: &str) -> Option<String> {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};

    let wide = |s: &str| -> Vec<u16> { std::ffi::OsStr::new(s).encode_wide().chain([0]).collect() };
    let (key, val) = (wide(subkey), wide(value));
    let mut bytes: u32 = 0;
    // SAFETY: `key`/`val` are NUL-terminated UTF-16 buffers that outlive the call; a null data
    // pointer with a valid size pointer only queries the required size.
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            val.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut bytes,
        )
    };
    if rc != 0 || bytes < 2 {
        return None;
    }
    let mut buf = vec![0u16; (bytes as usize).div_ceil(2)];
    // SAFETY: `buf` holds at least `bytes` bytes, as reported by the size query above.
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            val.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if rc != 0 {
        return None;
    }
    let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    Some(
        OsString::from_wide(&buf[..len])
            .to_string_lossy()
            .into_owned(),
    )
}

fn find_git_bash() -> Option<PathBuf> {
    let from_registry = hklm_string(r"SOFTWARE\GitForWindows", "InstallPath")
        .map(|p| PathBuf::from(p).join("bin").join("bash.exe"));
    from_registry
        .into_iter()
        .chain([PathBuf::from(r"C:\Program Files\Git\bin\bash.exe")])
        .find(|p| p.is_file())
}

/// Lists the shells available on this machine (cmd is always present).
pub fn detect_shells() -> Vec<DetectedShell> {
    let mut out = Vec::new();
    if let Some(p) = find_on_path("pwsh.exe") {
        out.push(DetectedShell {
            kind: ShellKind::Pwsh,
            program: to_string(&p),
        });
    }
    let sysroot = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let ps5 = PathBuf::from(sysroot).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    out.push(DetectedShell {
        kind: ShellKind::WindowsPowerShell,
        program: if ps5.is_file() {
            to_string(&ps5)
        } else {
            "powershell.exe".into()
        },
    });
    out.push(DetectedShell {
        kind: ShellKind::Cmd,
        program: std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".into()),
    });
    if let Some(p) = find_git_bash() {
        out.push(DetectedShell {
            kind: ShellKind::GitBash,
            program: to_string(&p),
        });
    }
    out
}

/// Finds one shell kind, if installed.
pub fn find_shell(kind: ShellKind) -> Option<DetectedShell> {
    detect_shells().into_iter().find(|s| s.kind == kind)
}

/// The default shell: `pwsh.exe` if on PATH, else `powershell.exe`, else `cmd`.
pub fn default_shell() -> DetectedShell {
    let all = detect_shells();
    [
        ShellKind::Pwsh,
        ShellKind::WindowsPowerShell,
        ShellKind::Cmd,
    ]
    .into_iter()
    .find_map(|k| all.iter().find(|s| s.kind == k).cloned())
    .unwrap_or(DetectedShell {
        kind: ShellKind::Cmd,
        program: "cmd.exe".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detection_never_panics_and_has_cmd() {
        let all = detect_shells();
        assert!(all.iter().any(|s| s.kind == ShellKind::Cmd));
        let d = default_shell();
        assert!(!d.program.is_empty());
        assert_ne!(d.kind, ShellKind::GitBash);
    }

    #[test]
    fn launch_args() {
        let sh = |kind| DetectedShell {
            kind,
            program: "x".into(),
        };
        let (a, raw) = sh(ShellKind::Pwsh).launch(Some("claude"));
        assert_eq!(a, ["-NoLogo", "-NoExit", "-Command", "claude"]);
        assert!(!raw);
        let (a, raw) = sh(ShellKind::Cmd).launch(Some("claude"));
        assert_eq!(a, ["/S", "/K", "\"claude\""]);
        assert!(raw);
        let (a, _) = sh(ShellKind::GitBash).launch(Some("claude"));
        assert_eq!(a, ["-lc", "claude; exec bash"]);
        assert_eq!(sh(ShellKind::Pwsh).launch(None).0, ["-NoLogo"]);
    }
}
