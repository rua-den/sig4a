//! The few window operations the backend (`App::call`) needs. Keeps the JSON bridge independent of tao so the
//! native egui shell can reuse it with its own window.

use tao::platform::windows::WindowExtWindows;

pub trait WindowOps {
    fn hwnd(&self) -> isize;
    fn set_topmost(&self, on: bool);
    fn minimize(&self);
    fn scale_factor(&self) -> f64;
}

impl WindowOps for tao::window::Window {
    fn hwnd(&self) -> isize {
        WindowExtWindows::hwnd(self) as isize
    }

    fn set_topmost(&self, on: bool) {
        crate::win::set_topmost(WindowOps::hwnd(self), on);
    }

    fn minimize(&self) {
        self.set_minimized(true);
    }

    fn scale_factor(&self) -> f64 {
        tao::window::Window::scale_factor(self)
    }
}
