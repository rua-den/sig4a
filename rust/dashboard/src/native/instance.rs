//! Single instance and activation for the native dashboard.
//!
//! winit cannot choose a window class, but the tray/launcher world finds the dashboard by the class
//! `ClaudeUsageDashboard` (`win::find_existing`). So the native process owns:
//! - a named mutex (`Local\Sig4aNativeDashboard`) that makes the first process the owner even before its window exists;
//! - a hidden, never-shown top-level stub window of class `ClaudeUsageDashboard` that answers one registered
//!   message (`Sig4aNativeDashboardShow`) with [`ACK`], restores/focuses the real egui window and asks the app to
//!   show itself (it may be hidden by `hide_on_close`), and the existing `LIVE_OPEN_MESSAGE`.
//!
//! A second launch (tray "Mở Tool Box" spawns `claude-usage-dashboard.exe`, `--live-translate` for Live) finds the
//! stub, sends the message and exits. Because the answer is the ACK, a WebView dashboard owning the same class is
//! told apart (no ACK) and is focused the old way.

use crate::win;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::OnceLock;
use std::time::Duration;
use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Reply of the native stub to the show message ("KNA").
pub const ACK: isize = 0x004B_4E41;
const MUTEX_NAME: &str = "Local\\Sig4aNativeDashboard";
const SHOW_MESSAGE_NAME: &str = "Sig4aNativeDashboardShow";

static SHOW: AtomicBool = AtomicBool::new(false);
static LIVE: AtomicBool = AtomicBool::new(false);
static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
static REPAINT: OnceLock<egui::Context> = OnceLock::new();

pub fn show_message() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    // SAFETY: NUL-terminated name.
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(win::wide(SHOW_MESSAGE_NAME).as_ptr()) })
}

/// Held for the process lifetime; the OS releases the mutex when we exit.
pub struct Guard(#[allow(dead_code)] HANDLE);

/// Become the owner. `None` when another native dashboard process already owns the mutex.
pub fn claim() -> Option<Guard> {
    // SAFETY: NUL-terminated name; the handle is intentionally kept open.
    unsafe {
        let handle = CreateMutexW(std::ptr::null(), 0, win::wide(MUTEX_NAME).as_ptr());
        if handle.is_null() {
            return Some(Guard(handle)); // cannot decide: do not block startup
        }
        (GetLastError() != ERROR_ALREADY_EXISTS).then_some(Guard(handle))
    }
}

/// Ask the process owning `existing` (class `ClaudeUsageDashboard`) to show itself. `true` when it is a native
/// dashboard that did (the caller must then exit); `false` for any other window (e.g. the WebView dashboard).
pub fn activate_existing(existing: isize, open_live: bool) -> bool {
    let hwnd = existing as HWND;
    let mut reply = 0usize;
    // SAFETY: plain messages to a foreign window; the grant lets that process take the foreground for us.
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != 0 {
            AllowSetForegroundWindow(pid);
        }
        let sent = SendMessageTimeoutW(hwnd, show_message(), 0, 0, SMTO_ABORTIFHUNG, 1000, &mut reply);
        if sent == 0 || reply as isize != ACK {
            return false;
        }
        if open_live {
            win::request_live_page(existing);
        }
    }
    true
}

/// A second native launch while the first is still starting up: wait for its stub window.
pub fn wait_and_activate(open_live: bool) -> bool {
    for _ in 0..30 {
        if win::find_existing(win::CLASS).is_some_and(|w| activate_existing(w, open_live)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

pub fn take_show_request() -> bool {
    SHOW.swap(false, Ordering::AcqRel)
}

pub fn take_live_request() -> bool {
    LIVE.swap(false, Ordering::AcqRel)
}

/// Called once the egui window exists: lets the stub focus it and wake the event loop.
pub fn attach(hwnd: isize, ctx: egui::Context) {
    MAIN_HWND.store(hwnd, Ordering::Release);
    let _ = REPAINT.set(ctx);
}

fn wake() {
    if let Some(ctx) = REPAINT.get() {
        ctx.request_repaint();
    }
}

unsafe extern "system" fn stub_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == show_message() {
        SHOW.store(true, Ordering::Release);
        let main = MAIN_HWND.load(Ordering::Acquire);
        if main != 0 {
            win::focus(main);
        }
        wake();
        return ACK;
    }
    if msg == cu_core::hotkeys::LIVE_OPEN_MESSAGE {
        LIVE.store(true, Ordering::Release);
        wake();
        return 1;
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

/// The hidden stub window. It lives on the UI thread, whose message pump is winit's event loop.
pub fn create_stub_window() -> bool {
    // SAFETY: registers a window class and creates an invisible window owned by this thread.
    unsafe {
        let class = win::wide(win::CLASS);
        let hinstance = GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(stub_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
        };
        if RegisterClassW(&wc) == 0 {
            return false;
        }
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            win::wide("Kane's Tool Box (instance)").as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        );
        !hwnd.is_null()
    }
}
