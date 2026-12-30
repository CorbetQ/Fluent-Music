//! Parent for a plugin's own child window. All Win32 calls stay on the
//! bridge's main thread. A close request detaches the view before destroying its parent.
use super::Effect;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
type Window = *mut c_void;
#[repr(C)]
#[derive(Default)]
struct Msg {
    hwnd: Window,
    msg: u32,
    wp: usize,
    lp: isize,
    time: u32,
    x: i32,
    y: i32,
    private: u32,
}
#[repr(C)]
#[derive(Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}
#[repr(C)]
struct Class {
    style: u32,
    proc: unsafe extern "system" fn(Window, u32, usize, isize) -> isize,
    cls: i32,
    wnd: i32,
    instance: Window,
    icon: Window,
    cursor: Window,
    bg: Window,
    menu: *const u16,
    name: *const u16,
}
#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(class: *const Class) -> u16;
    fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: Window,
        menu: Window,
        instance: Window,
        param: Window,
    ) -> Window;
    fn DefWindowProcW(hwnd: Window, msg: u32, wp: usize, lp: isize) -> isize;
    fn ShowWindow(hwnd: Window, cmd: i32) -> i32;
    fn SetForegroundWindow(hwnd: Window) -> i32;
    fn SetWindowPos(hwnd: Window, after: Window, x: i32, y: i32, w: i32, h: i32, flags: u32)
        -> i32;
    fn AdjustWindowRect(rect: *mut Rect, style: u32, menu: i32) -> i32;
    fn PeekMessageW(msg: *mut Msg, w: Window, min: u32, max: u32, remove: u32) -> i32;
    fn TranslateMessage(msg: *const Msg) -> i32;
    fn DispatchMessageW(msg: *const Msg) -> isize;
    fn DestroyWindow(w: Window) -> i32;
    fn SetProcessDpiAwarenessContext(ctx: Window) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> Window;
}
#[link(name = "ole32")]
extern "system" {
    fn OleInitialize(reserved: Window) -> i32;
    fn OleUninitialize();
}
pub struct Apartment(bool);
impl Apartment {
    pub fn init() -> Self {
        unsafe {
            SetProcessDpiAwarenessContext((-4isize) as Window);
            Self(OleInitialize(null_mut()) >= 0)
        }
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                OleUninitialize();
            }
        }
    }
}
thread_local! {static CLOSE:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}
unsafe extern "system" fn wnd_proc(w: Window, m: u32, wp: usize, lp: isize) -> isize {
    if m == 0x10 {
        CLOSE.set(true);
        return 0;
    }
    DefWindowProcW(w, m, wp, lp)
}
#[derive(Default)]
pub(super) struct Editor {
    window: Window,
}
impl Editor {
    pub fn active(&self) -> bool {
        !self.window.is_null()
    }
    pub fn show(&mut self, fx: &mut dyn Effect, hidden: bool) -> Result<(), String> {
        unsafe {
            if !self.active() {
                let class: Vec<u16> = "FluentPluginFrame\0".encode_utf16().collect();
                let instance = GetModuleHandleW(null());
                let name: Vec<u16> = format!("{} · Fluent Music\0", fx.name())
                    .encode_utf16()
                    .collect();
                let style = 0x02ca0000; // caption, system menu, minimise, clip children
                RegisterClassW(&Class {
                    style: 0,
                    proc: wnd_proc,
                    cls: 0,
                    wnd: 0,
                    instance,
                    icon: null_mut(),
                    cursor: null_mut(),
                    bg: 6usize as Window,
                    menu: null(),
                    name: class.as_ptr(),
                });
                let hwnd = CreateWindowExW(
                    0,
                    class.as_ptr(),
                    name.as_ptr(),
                    style,
                    i32::MIN,
                    i32::MIN,
                    640,
                    480,
                    null_mut(),
                    null_mut(),
                    instance,
                    null_mut(),
                );
                if hwnd.is_null() {
                    return Err(std::io::Error::last_os_error().to_string());
                }
                self.window = hwnd;
                CLOSE.set(false);
                let (w, h) = match fx.editor(hwnd) {
                    Ok((w, h)) if (1..=8192).contains(&w) && (1..=8192).contains(&h) => (w, h),
                    res => {
                        self.close(fx);
                        return Err(res
                            .err()
                            .unwrap_or_else(|| "Taille d’éditeur non valide.".into()));
                    }
                };
                let mut r = Rect {
                    right: w as i32,
                    bottom: h as i32,
                    ..Rect::default()
                };
                AdjustWindowRect(&mut r, style, 0);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    0,
                    0,
                    r.right - r.left,
                    r.bottom - r.top,
                    6,
                );
            }
            if !hidden {
                ShowWindow(self.window, 9);
                SetForegroundWindow(self.window);
            }
        }
        Ok(())
    }
    pub fn pump(&mut self, fx: &mut dyn Effect) {
        unsafe {
            let mut msg = Msg::default();
            for _ in 0..64 {
                if PeekMessageW(&mut msg, null_mut(), 0, 0, 1) == 0 {
                    break;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if CLOSE.replace(false) {
            self.close(fx);
        }
    }
    pub fn close(&mut self, fx: &mut dyn Effect) {
        if self.active() {
            fx.close_editor();
            unsafe {
                DestroyWindow(self.window);
            }
            self.window = null_mut();
        }
    }
}
