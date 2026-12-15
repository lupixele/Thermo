#![windows_subsystem = "windows"]

mod backdrop;
mod renderer;
mod sensors;
mod settings;

use crate::backdrop::{
    apply_backdrop, configure_borderless, configure_rounded_popup, enable_dark_mode_menus,
    is_system_light_theme,
};
use crate::renderer::{D2DRenderer, HitRect, HitTarget, RenderState};
use crate::sensors::{HardwareReading, SensorPoller, install_and_start_helper};
use crate::settings::{
    DockBackdrop, DockSection, DockSettings, DockSide, DockSize, MetricKind, is_startup_enabled,
    set_startup_enabled,
};

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE,
    ABM_SETAUTOHIDEBAR, ABM_SETPOS, ABN_FULLSCREENAPP, ABN_POSCHANGED, APPBARDATA,
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
    QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHAppBarMessage,
    SHQueryUserNotificationState, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, w};

const VK_ESCAPE_KEY: usize = 0x1B;

const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_APP_CALLBACK: u32 = WM_APP + 1;
const WM_TRAYICON: u32 = WM_APP + 2;
const WM_SENSOR_UPDATE: u32 = WM_APP + 3;

const TIMER_COLLAPSE: usize = 1;
const TIMER_REVEAL_POLL: usize = 2;
const TIMER_SLIDE: usize = 3;

const SLIDE_REVEAL_MS: f64 = 180.0;
const SLIDE_COLLAPSE_MS: f64 = 140.0;

const CMD_EDIT_TOGGLE: u32 = 1001;
const CMD_SIDE_TOP: u32 = 1010;
const CMD_SIDE_BOTTOM: u32 = 1011;
const CMD_SIDE_LEFT: u32 = 1012;
const CMD_SIDE_RIGHT: u32 = 1013;
const CMD_SIZE_DEFAULT: u32 = 1020;
const CMD_SIZE_COMPACT: u32 = 1021;
const CMD_BACKDROP_ACRYLIC: u32 = 1030;
const CMD_BACKDROP_MICA: u32 = 1031;
const CMD_BACKDROP_MICA_ALT: u32 = 1032;
const CMD_BACKDROP_TRANSPARENT: u32 = 1033;
const CMD_SHOW_SUBTITLES: u32 = 1040;
const CMD_ALWAYS_ON_TOP: u32 = 1041;
const CMD_AUTO_HIDE: u32 = 1042;
const CMD_STARTUP: u32 = 1043;
const CMD_INSTALL_HELPER: u32 = 1044;
const CMD_QUIT: u32 = 1099;

const CMD_METRIC_VIS_BASE: u32 = 2000;
const CMD_ADD_TO_SECTION_BASE: u32 = 2100;
const CMD_CTX_MOVE_START: u32 = 2201;
const CMD_CTX_MOVE_CENTER: u32 = 2202;
const CMD_CTX_MOVE_END: u32 = 2203;
const CMD_CTX_SHIFT_EARLIER: u32 = 2204;
const CMD_CTX_SHIFT_LATER: u32 = 2205;
const CMD_CTX_HIDE: u32 = 2206;
const CMD_MONITOR_AUTO: u32 = 2300;
const CMD_MONITOR_BASE: u32 = 2301;

thread_local! {
    static APP_STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
    static FLYOUT_STATE: RefCell<Option<FlyoutState>> = const { RefCell::new(None) };
}

struct FlyoutState {
    hwnd: HWND,
    renderer: Option<D2DRenderer>,
    visible: bool,
    btn_hovered: bool,
    enable_btn_rect: Option<D2D_RECT_F>,
    tracking_leave: bool,
}

impl FlyoutState {
    fn render(&mut self, reading: &HardwareReading, is_light: bool) {
        if let Some(ref mut renderer) = self.renderer {
            self.enable_btn_rect = renderer.render_flyout(reading, is_light, self.btn_hovered);
        }
    }

    fn hide(&mut self) {
        if self.visible {
            self.visible = false;
            self.btn_hovered = false;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }
}

struct SlideAnim {
    from: RECT,
    to: RECT,
    start: Instant,
    duration_ms: f64,
    revealing: bool,
}

struct AppState {
    hwnd: HWND,
    renderer: D2DRenderer,
    settings: DockSettings,
    reading: HardwareReading,
    shared_reading: Arc<Mutex<HardwareReading>>,
    hits: Vec<HitRect>,
    is_light: bool,
    is_edit_mode: bool,
    hovered: Option<HitTarget>,
    pressed: Option<HitTarget>,
    press_origin_dip: Option<(f32, f32)>,
    dragging_metric: Option<MetricKind>,
    drag_cursor_dip: Option<(f32, f32)>,
    tracking_mouse_leave: bool,
    appbar_registered: bool,
    autohide_registered: bool,
    current_edge: u32,
    is_topmost: bool,
    is_fullscreen: bool,
    abn_fullscreen: bool,
    is_revealed: bool,
    revealed_rect: RECT,
    collapsed_rect: RECT,
    monitor_bounds: RECT,
    slide: Option<SlideAnim>,
    wm_taskbar_created: u32,
    tray_created: bool,
    foreground_hook: HWINEVENTHOOK,
}

impl AppState {
    fn redraw(&mut self) {
        let render_state = RenderState {
            is_light: self.is_light,
            is_edit_mode: self.is_edit_mode,
            hovered: self.hovered,
            pressed: self.pressed,
            dragging_metric: self.dragging_metric,
            drag_cursor: self.drag_cursor_dip,
        };
        self.hits = self.renderer.render(&self.settings, &self.reading, &render_state);

        let reading = self.reading.clone();
        let is_light = self.is_light;
        FLYOUT_STATE.with(|f| {
            if let Ok(mut guard) = f.try_borrow_mut() {
                if let Some(flyout) = guard.as_mut() {
                    if flyout.visible {
                        flyout.render(&reading, is_light);
                    }
                }
            }
        });
    }

    fn hit_test(&self, dip_x: f32, dip_y: f32) -> Option<HitTarget> {
        self.hits.iter().rev().find_map(|h| {
            if dip_x >= h.rect.left
                && dip_x <= h.rect.right
                && dip_y >= h.rect.top
                && dip_y <= h.rect.bottom
            {
                Some(h.target)
            } else {
                None
            }
        })
    }

    fn client_px_to_dip(&self, px: i32, py: i32) -> (f32, f32) {
        let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(96) as f32;
        (px as f32 * 96.0 / dpi, py as f32 * 96.0 / dpi)
    }

    fn apply_settings_and_position(&mut self) {
        self.is_light = is_system_light_theme();
        apply_backdrop(self.hwnd, self.settings.backdrop, self.is_light);
        let backdrop = self.settings.backdrop;
        let light = self.is_light;
        FLYOUT_STATE.with(|f| {
            if let Ok(guard) = f.try_borrow() {
                if let Some(flyout) = guard.as_ref() {
                    apply_backdrop(flyout.hwnd, backdrop, light);
                }
            }
        });

        let desired_edge = match self.settings.side {
            DockSide::Left => ABE_LEFT,
            DockSide::Right => ABE_RIGHT,
            DockSide::Bottom => ABE_BOTTOM,
            DockSide::Top => ABE_TOP,
        };

        if self.appbar_registered {
            if self.current_edge == desired_edge
                && self.autohide_registered == self.settings.auto_hide
            {
                self.update_appbar_position();
                self.evaluate_fullscreen();
                self.redraw();
                return;
            }
            self.destroy_appbar();
        }

        self.create_appbar();
        self.evaluate_fullscreen();
        self.redraw();
    }

    fn create_appbar(&mut self) {
        unsafe {
            let mut abd = APPBARDATA {
                cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                hWnd: self.hwnd,
                uCallbackMessage: WM_APP_CALLBACK,
                ..Default::default()
            };

            if SHAppBarMessage(ABM_NEW, &mut abd) == 0 {
                return;
            }
            self.revealed_rect = RECT::default();

            self.appbar_registered = true;
            self.current_edge = match self.settings.side {
                DockSide::Left => ABE_LEFT,
                DockSide::Right => ABE_RIGHT,
                DockSide::Bottom => ABE_BOTTOM,
                DockSide::Top => ABE_TOP,
            };

            self.autohide_registered = false;
            if self.settings.auto_hide {
                let mut ah = abd;
                ah.uEdge = self.current_edge;
                ah.lParam = LPARAM(1);
                if SHAppBarMessage(ABM_SETAUTOHIDEBAR, &mut ah) != 0 {
                    self.autohide_registered = true;
                }
            }

            self.update_appbar_position();
        }
    }

    fn destroy_appbar(&mut self) {
        if !self.appbar_registered {
            return;
        }
        unsafe {
            if self.autohide_registered {
                let mut ah = APPBARDATA {
                    cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                    hWnd: self.hwnd,
                    uEdge: self.current_edge,
                    lParam: LPARAM(0),
                    ..Default::default()
                };
                let _ = SHAppBarMessage(ABM_SETAUTOHIDEBAR, &mut ah);
                self.autohide_registered = false;
            }
            let mut abd = APPBARDATA {
                cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                hWnd: self.hwnd,
                ..Default::default()
            };
            let _ = SHAppBarMessage(ABM_REMOVE, &mut abd);
        }
        self.appbar_registered = false;
    }

    fn target_monitor_rect(&self) -> RECT {
        let monitors = enumerate_monitors();
        if let Some(idx) = self.settings.monitor_index {
            if let Some(m) = monitors.get(idx) {
                return m.rect;
            }
        }
        unsafe {
            let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(monitor, &mut mi).as_bool() {
                return mi.rcMonitor;
            }
        }
        monitors.first().map_or(
            RECT { left: 0, top: 0, right: 1920, bottom: 1080 },
            |m| m.rect,
        )
    }

    fn update_appbar_position(&mut self) {
        unsafe {
            let mon = self.target_monitor_rect();
            self.monitor_bounds = mon;

            let dpi = GetDpiForWindow(self.hwnd).max(96) as f64;
            let scale = dpi / 96.0;
            let thickness_dip = match self.settings.side {
                DockSide::Left | DockSide::Right => 86.0,
                DockSide::Top | DockSide::Bottom => {
                    if self.settings.dock_size == DockSize::Compact { 24.0 } else { 38.0 }
                }
            };
            let thickness_px = (thickness_dip * scale).round() as i32;

            let mut rc = mon;
            match self.settings.side {
                DockSide::Top => rc.bottom = rc.top + thickness_px,
                DockSide::Bottom => rc.top = rc.bottom - thickness_px,
                DockSide::Left => rc.right = rc.left + thickness_px,
                DockSide::Right => rc.left = rc.right - thickness_px,
            }

            let mut abd = APPBARDATA {
                cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                hWnd: self.hwnd,
                uEdge: self.current_edge,
                rc,
                ..Default::default()
            };
            let _ = SHAppBarMessage(ABM_QUERYPOS, &mut abd);

            match self.settings.side {
                DockSide::Top => abd.rc.bottom = abd.rc.top + thickness_px,
                DockSide::Bottom => abd.rc.top = abd.rc.bottom - thickness_px,
                DockSide::Left => abd.rc.right = abd.rc.left + thickness_px,
                DockSide::Right => abd.rc.left = abd.rc.right - thickness_px,
            }

            if !self.settings.auto_hide {
                if self.revealed_rect != abd.rc {
                    let _ = SHAppBarMessage(ABM_SETPOS, &mut abd);
                }
                self.revealed_rect = abd.rc;
                self.collapsed_rect = build_collapsed_rect(abd.rc, self.settings.side);
                self.is_revealed = true;
                self.stop_slide();
                self.apply_rect(self.revealed_rect);
            } else {
                self.revealed_rect = abd.rc;
                self.collapsed_rect = build_collapsed_rect(abd.rc, self.settings.side);
                let target = if self.is_revealed && !self.is_fullscreen {
                    self.revealed_rect
                } else {
                    self.collapsed_rect
                };
                self.apply_rect(target);
                if self.is_revealed && !self.is_fullscreen {
                    let _ = SetTimer(Some(self.hwnd), TIMER_COLLAPSE, 1200, None);
                } else if !self.is_fullscreen {
                    let _ = SetTimer(Some(self.hwnd), TIMER_REVEAL_POLL, 50, None);
                }
            }

            let w = (self.revealed_rect.right - self.revealed_rect.left).max(1) as u32;
            let h = (self.revealed_rect.bottom - self.revealed_rect.top).max(1) as u32;
            let _ = self.renderer.resize(w, h, dpi as u32);
        }
    }

    fn apply_rect(&self, rect: RECT) {
        unsafe {
            if self.is_fullscreen {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
                return;
            }
            let w = rect.right - rect.left;
            let h = rect.bottom - rect.top;
            if w <= 0 || h <= 0 {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            } else {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                let _ = SetWindowPos(
                    self.hwnd,
                    None,
                    rect.left,
                    rect.top,
                    w,
                    h,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS,
                );
            }
        }
    }

    fn start_slide(&mut self, revealing: bool) {
        self.stop_slide();
        self.is_revealed = revealing;
        let (from, to, dur) = if revealing {
            (self.collapsed_rect, self.revealed_rect, SLIDE_REVEAL_MS)
        } else {
            (self.revealed_rect, self.collapsed_rect, SLIDE_COLLAPSE_MS)
        };
        self.slide = Some(SlideAnim {
            from,
            to,
            start: Instant::now(),
            duration_ms: dur,
            revealing,
        });
        unsafe {
            let _ = SetTimer(Some(self.hwnd), TIMER_SLIDE, 16, None);
        }
    }

    fn stop_slide(&mut self) {
        self.slide = None;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_SLIDE);
        }
    }

    fn evaluate_fullscreen(&mut self) {
        let fs = is_foreground_fullscreen(self.hwnd, self.abn_fullscreen);
        if !fs {
            self.abn_fullscreen = false;
        }
        if fs != self.is_fullscreen {
            self.is_fullscreen = fs;
            if fs {
                self.stop_slide();
                FLYOUT_STATE.with(|f| {
                    if let Ok(mut g) = f.try_borrow_mut() {
                        if let Some(fly) = g.as_mut() {
                            fly.hide();
                        }
                    }
                });
                if self.settings.auto_hide {
                    self.is_revealed = false;
                }
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                    let _ = SetWindowPos(
                        self.hwnd,
                        Some(HWND_BOTTOM),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
                self.is_topmost = false;
            } else {
                if self.settings.auto_hide {
                    self.is_revealed = false;
                    self.apply_rect(self.collapsed_rect);
                    unsafe {
                        let _ = SetTimer(Some(self.hwnd), TIMER_REVEAL_POLL, 50, None);
                    }
                } else {
                    self.is_revealed = true;
                    self.apply_rect(self.revealed_rect);
                }
            }
        }
        self.update_topmost();
    }

    fn update_topmost(&mut self) {
        unsafe {
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            if self.settings.always_on_top && !self.is_fullscreen {
                if !self.is_topmost {
                    let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
                    self.is_topmost = true;
                }
            } else if self.is_fullscreen {
                let _ = SetWindowPos(self.hwnd, Some(HWND_BOTTOM), 0, 0, 0, 0, flags);
                self.is_topmost = false;
            } else {
                let _ = SetWindowPos(self.hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, flags);
                self.is_topmost = false;
            }
        }
    }

    fn setup_tray_icon(&mut self) {
        unsafe {
            let icon = LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
            let mut nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: 1,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                uCallbackMessage: WM_TRAYICON,
                hIcon: icon,
                ..Default::default()
            };
            let tip: Vec<u16> = "Thermo (Rust)".encode_utf16().collect();
            let len = tip.len().min(nid.szTip.len() - 1);
            nid.szTip[..len].copy_from_slice(&tip[..len]);
            self.tray_created = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
        }
    }

    fn remove_tray_icon(&mut self) {
        if !self.tray_created {
            return;
        }
        unsafe {
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: 1,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            self.tray_created = false;
        }
    }
}

#[derive(Clone)]
struct MonitorEntry {
    rect: RECT,
}

unsafe extern "system" fn enum_mon_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    _rc: *mut RECT,
    data: LPARAM,
) -> BOOL {
    let list = unsafe { &mut *(data.0 as *mut Vec<MonitorEntry>) };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(hmon, &mut mi).as_bool() } {
        list.push(MonitorEntry { rect: mi.rcMonitor });
    }
    BOOL(1)
}

fn enumerate_monitors() -> Vec<MonitorEntry> {
    let mut list: Vec<MonitorEntry> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_mon_proc),
            LPARAM((&mut list as *mut Vec<MonitorEntry>) as isize),
        );
    }
    list.sort_by_key(|m| (m.rect.left, m.rect.top));
    list
}

fn lerp_i32(a: i32, b: i32, t: f64) -> i32 {
    (a as f64 + (b - a) as f64 * t).round() as i32
}

fn build_collapsed_rect(mut r: RECT, side: DockSide) -> RECT {
    match side {
        DockSide::Top => r.bottom = r.top,
        DockSide::Bottom => r.top = r.bottom,
        DockSide::Left => r.right = r.left,
        DockSide::Right => r.left = r.right,
    }
    r
}

fn is_window_cloaked(hwnd: HWND) -> bool {
    unsafe {
        let mut cloaked: u32 = 0;
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
    }
}

fn is_window_fullscreen_on_monitor(hwnd: HWND, dock_hwnd: HWND, dock_mon: HMONITOR, mon: RECT) -> bool {
    unsafe {
        if hwnd.0.is_null()
            || hwnd == dock_hwnd
            || !IsWindowVisible(hwnd).as_bool()
            || IsIconic(hwnd).as_bool()
            || is_window_cloaked(hwnd)
        {
            return false;
        }

        let is_flyout = FLYOUT_STATE.with(|f| {
            f.try_borrow().ok().and_then(|g| g.as_ref().map(|fl| fl.hwnd == hwnd)).unwrap_or(false)
        });
        if is_flyout {
            return false;
        }

        let mut cls = [0u16; 128];
        let len = GetClassNameW(hwnd, &mut cls) as usize;
        let class_name = String::from_utf16_lossy(&cls[..len]);
        if matches!(
            class_name.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "CEF-OSC-WIDGET"
                | "MultitaskingViewFrame"
                | "TaskSwitcherWnd"
                | "XamlExplorerHostIslandWindow"
                | "ForegroundStaging"
        ) {
            return false;
        }

        if MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) != dock_mon {
            return false;
        }

        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return false;
        }
        rect.left <= mon.left
            && rect.top <= mon.top
            && rect.right >= mon.right
            && rect.bottom >= mon.bottom
    }
}

struct FsSearchCtx {
    dock_hwnd: HWND,
    dock_mon: HMONITOR,
    mon: RECT,
    found: bool,
}

unsafe extern "system" fn enum_fs_win_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = unsafe { &mut *(lparam.0 as *mut FsSearchCtx) };
    if is_window_fullscreen_on_monitor(hwnd, ctx.dock_hwnd, ctx.dock_mon, ctx.mon) {
        ctx.found = true;
        return BOOL(0);
    }
    BOOL(1)
}

fn is_foreground_fullscreen(dock_hwnd: HWND, abn_fullscreen: bool) -> bool {
    unsafe {
        let dock_mon = MonitorFromWindow(dock_hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(dock_mon, &mut mi).as_bool() {
            return false;
        }
        let m = mi.rcMonitor;

        let fg = GetForegroundWindow();
        if is_window_fullscreen_on_monitor(fg, dock_hwnd, dock_mon, m) {
            return true;
        }

        if let Ok(state) = SHQueryUserNotificationState() {
            if state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE {
                return true;
            }
        }

        // Only keep fullscreen active when foreground is a small overlay/toast/toolwindow
        // (never keep hidden if the user Alt+Tab'd to another normal app window).
        let fg_is_transient = if fg.0.is_null() || !IsWindowVisible(fg).as_bool() {
            true
        } else {
            let ex = GetWindowLongW(fg, GWL_EXSTYLE) as u32;
            let mut r = RECT::default();
            let small = GetWindowRect(fg, &mut r).is_ok()
                && ((r.right - r.left) < (m.right - m.left) * 2 / 3
                    || (r.bottom - r.top) < (m.bottom - m.top) * 2 / 3);
            (ex & WS_EX_TOOLWINDOW.0) != 0 || small
        };

        if !fg_is_transient && !abn_fullscreen {
            return false;
        }

        if abn_fullscreen && fg_is_transient {
            return true;
        }

        if fg_is_transient {
            let mut ctx = FsSearchCtx {
                dock_hwnd,
                dock_mon,
                mon: m,
                found: false,
            };
            let _ = EnumWindows(
                Some(enum_fs_win_proc),
                LPARAM((&mut ctx as *mut FsSearchCtx) as isize),
            );
            return ctx.found;
        }

        false
    }
}

unsafe extern "system" fn foreground_win_event(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    APP_STATE.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            if let Some(state) = guard.as_mut() {
                state.evaluate_fullscreen();
            }
        }
    });
}

fn show_details_flyout(state: &AppState, anchor_dip: D2D_RECT_F) {
    FLYOUT_STATE.with(|cell| {
        let Ok(mut guard) = cell.try_borrow_mut() else { return };
        let Some(flyout) = guard.as_mut() else { return };

        unsafe {
            let dpi = GetDpiForWindow(state.hwnd).max(96) as f32;
            let scale = dpi / 96.0;
            let fly_dip_w = 290.0f32;
            let fly_dip_h = if state.reading.helper_connected { 352.0f32 } else { 390.0f32 };
            let fly_px_w = (fly_dip_w * scale).round() as i32;
            let fly_px_h = (fly_dip_h * scale).round() as i32;

            let bar = state.revealed_rect;
            let mon = state.monitor_bounds;
            let anchor_center_x = bar.left + (((anchor_dip.left + anchor_dip.right) * 0.5) * scale).round() as i32;
            let anchor_center_y = bar.top + (((anchor_dip.top + anchor_dip.bottom) * 0.5) * scale).round() as i32;

            let margin = (8.0 * scale).round() as i32;
            let (mut x, mut y) = match state.settings.side {
                DockSide::Top => (anchor_center_x - fly_px_w / 2, bar.bottom + margin),
                DockSide::Bottom => (anchor_center_x - fly_px_w / 2, bar.top - fly_px_h - margin),
                DockSide::Left => (bar.right + margin, anchor_center_y - fly_px_h / 2),
                DockSide::Right => (bar.left - fly_px_w - margin, anchor_center_y - fly_px_h / 2),
            };
            x = x.clamp(mon.left + margin, (mon.right - fly_px_w - margin).max(mon.left));
            y = y.clamp(mon.top + margin, (mon.bottom - fly_px_h - margin).max(mon.top));

            if flyout.renderer.is_none() {
                flyout.renderer = D2DRenderer::new(flyout.hwnd, fly_px_w as u32, fly_px_h as u32, dpi as u32).ok();
            } else if let Some(ref mut renderer) = flyout.renderer {
                let _ = renderer.resize(fly_px_w as u32, fly_px_h as u32, dpi as u32);
            }
            apply_backdrop(flyout.hwnd, state.settings.backdrop, state.is_light);
            flyout.btn_hovered = false;
            flyout.render(&state.reading, state.is_light);
            flyout.visible = true;

            let _ = SetWindowPos(
                flyout.hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                fly_px_w,
                fly_px_h,
                SWP_SHOWWINDOW,
            );
            let _ = SetForegroundWindow(flyout.hwnd);
        }
    });
}

fn show_add_metric_menu(state: &mut AppState, section: DockSection) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        for (i, &kind) in MetricKind::ALL.iter().enumerate() {
            let m = state.settings.metrics.iter().find(|p| p.kind == kind);
            let status = match m {
                Some(p) if !p.visible => "Hidden".into(),
                Some(p) if p.section == section => "Here".into(),
                Some(p) => format!("{:?}", p.section),
                None => "Hidden".into(),
            };
            let label = format!("{}  ({})", kind.display_name(), status);
            let wide: Vec<u16> = label.encode_utf16().chain(std::iter::once(0)).collect();
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                (CMD_ADD_TO_SECTION_BASE + i as u32) as usize,
                PCWSTR(wide.as_ptr()),
            );
        }

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(state.hwnd);
        let cmd = TrackPopupMenuEx(menu, (TPM_RETURNCMD | TPM_LEFTBUTTON).0, pt.x, pt.y, state.hwnd, None).0 as u32;
        let _ = DestroyMenu(menu);

        if cmd >= CMD_ADD_TO_SECTION_BASE && cmd < CMD_ADD_TO_SECTION_BASE + MetricKind::ALL.len() as u32 {
            let kind = MetricKind::ALL[(cmd - CMD_ADD_TO_SECTION_BASE) as usize];
            state.settings.move_metric_to_section(kind, section, true);
            state.settings.save();
            state.redraw();
        }
    }
}

fn show_context_menu(state: &mut AppState, target_metric: Option<MetricKind>) {
    unsafe {
        let Ok(root) = CreatePopupMenu() else { return };
        let Ok(pos_sub) = CreatePopupMenu() else { let _ = DestroyMenu(root); return };
        let Ok(size_sub) = CreatePopupMenu() else { let _ = DestroyMenu(root); let _ = DestroyMenu(pos_sub); return };
        let Ok(mon_sub) = CreatePopupMenu() else { let _ = DestroyMenu(root); let _ = DestroyMenu(pos_sub); let _ = DestroyMenu(size_sub); return };
        let Ok(bg_sub) = CreatePopupMenu() else { let _ = DestroyMenu(root); let _ = DestroyMenu(pos_sub); let _ = DestroyMenu(size_sub); let _ = DestroyMenu(mon_sub); return };
        let Ok(metrics_sub) = CreatePopupMenu() else {
            let _ = DestroyMenu(root);
            let _ = DestroyMenu(pos_sub);
            let _ = DestroyMenu(size_sub);
            let _ = DestroyMenu(mon_sub);
            let _ = DestroyMenu(bg_sub);
            return;
        };

        let append_item = |m: HMENU, id: u32, text: &str, checked: bool| {
            let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
            let _ = AppendMenuW(m, flags, id as usize, PCWSTR(wide.as_ptr()));
        };

        append_item(
            root,
            CMD_EDIT_TOGGLE,
            if state.is_edit_mode { "Done Editing (Esc)" } else { "Edit" },
            false,
        );
        let _ = AppendMenuW(root, MF_SEPARATOR, 0, None);

        let is_vert = matches!(state.settings.side, DockSide::Left | DockSide::Right);
        if let Some(kind) = target_metric {
            let cur_sec = state.settings.metrics.iter().find(|m| m.kind == kind).map(|m| m.section);
            if let Ok(block_sub) = CreatePopupMenu() {
                append_item(block_sub, CMD_CTX_MOVE_START, if is_vert { "Place at Top (Start)" } else { "Place on Left (Start)" }, cur_sec == Some(DockSection::Start));
                append_item(block_sub, CMD_CTX_MOVE_CENTER, "Place in Center", cur_sec == Some(DockSection::Center));
                append_item(block_sub, CMD_CTX_MOVE_END, if is_vert { "Place at Bottom (End)" } else { "Place on Right (End)" }, cur_sec == Some(DockSection::End));
                let _ = AppendMenuW(block_sub, MF_SEPARATOR, 0, None);
                append_item(block_sub, CMD_CTX_SHIFT_EARLIER, if is_vert { "Move Up" } else { "Move Left" }, false);
                append_item(block_sub, CMD_CTX_SHIFT_LATER, if is_vert { "Move Down" } else { "Move Right" }, false);
                let _ = AppendMenuW(block_sub, MF_SEPARATOR, 0, None);
                append_item(block_sub, CMD_CTX_HIDE, "Hide This Metric", false);
                let title = format!("Block: {}", kind.display_name());
                let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
                let _ = AppendMenuW(root, MF_POPUP, block_sub.0 as usize, PCWSTR(wide.as_ptr()));
                let _ = AppendMenuW(root, MF_SEPARATOR, 0, None);
            }
        }

        append_item(pos_sub, CMD_SIDE_TOP, "Top", state.settings.side == DockSide::Top);
        append_item(pos_sub, CMD_SIDE_BOTTOM, "Bottom", state.settings.side == DockSide::Bottom);
        append_item(pos_sub, CMD_SIDE_LEFT, "Left", state.settings.side == DockSide::Left);
        append_item(pos_sub, CMD_SIDE_RIGHT, "Right", state.settings.side == DockSide::Right);
        let _ = AppendMenuW(root, MF_POPUP, pos_sub.0 as usize, w!("Position"));

        append_item(size_sub, CMD_SIZE_DEFAULT, "Default", state.settings.dock_size == DockSize::Default);
        append_item(size_sub, CMD_SIZE_COMPACT, "Compact", state.settings.dock_size == DockSize::Compact);
        let _ = AppendMenuW(root, MF_POPUP, size_sub.0 as usize, w!("Size"));

        append_item(mon_sub, CMD_MONITOR_AUTO, "Auto (Current Display)", state.settings.monitor_index.is_none());
        let monitors = enumerate_monitors();
        for (idx, m) in monitors.iter().enumerate() {
            let label = format!(
                "Display {} ({}×{})",
                idx + 1,
                m.rect.right - m.rect.left,
                m.rect.bottom - m.rect.top
            );
            append_item(mon_sub, CMD_MONITOR_BASE + idx as u32, &label, state.settings.monitor_index == Some(idx));
        }
        let _ = AppendMenuW(root, MF_POPUP, mon_sub.0 as usize, w!("Display"));

        append_item(bg_sub, CMD_BACKDROP_ACRYLIC, "Acrylic", state.settings.backdrop == DockBackdrop::Acrylic);
        append_item(bg_sub, CMD_BACKDROP_MICA, "Mica", state.settings.backdrop == DockBackdrop::Mica);
        append_item(bg_sub, CMD_BACKDROP_MICA_ALT, "Mica Alt", state.settings.backdrop == DockBackdrop::MicaAlt);
        append_item(bg_sub, CMD_BACKDROP_TRANSPARENT, "Transparent", state.settings.backdrop == DockBackdrop::Transparent);
        let _ = AppendMenuW(root, MF_POPUP, bg_sub.0 as usize, w!("Theme / Backdrop"));

        for (i, &kind) in MetricKind::ALL.iter().enumerate() {
            let vis = state.settings.metrics.iter().find(|m| m.kind == kind).map_or(true, |m| m.visible);
            append_item(metrics_sub, CMD_METRIC_VIS_BASE + i as u32, kind.display_name(), vis);
        }
        let _ = AppendMenuW(metrics_sub, MF_SEPARATOR, 0, None);
        append_item(metrics_sub, CMD_SHOW_SUBTITLES, "Show Clocks & Fan RPM Subtext", state.settings.show_subtitles);
        let _ = AppendMenuW(root, MF_POPUP, metrics_sub.0 as usize, w!("Metrics"));

        let _ = AppendMenuW(root, MF_SEPARATOR, 0, None);
        append_item(root, CMD_ALWAYS_ON_TOP, "Always stay on top", state.settings.always_on_top);
        append_item(root, CMD_AUTO_HIDE, "Auto-hide dock", state.settings.auto_hide);
        append_item(root, CMD_STARTUP, "Start with Windows", is_startup_enabled());

        let _ = AppendMenuW(root, MF_SEPARATOR, 0, None);
        append_item(
            root,
            CMD_INSTALL_HELPER,
            if state.reading.helper_connected {
                "Restart CPU & Fan Sensor Helper"
            } else {
                "Enable CPU & Fan Sensor Helper"
            },
            false,
        );

        let _ = AppendMenuW(root, MF_SEPARATOR, 0, None);
        append_item(root, CMD_QUIT, "Quit Thermo (Rust)", false);

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(state.hwnd);
        let cmd = TrackPopupMenuEx(root, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, pt.x, pt.y, state.hwnd, None).0 as u32;
        let _ = DestroyMenu(root);

        match cmd {
            CMD_EDIT_TOGGLE => {
                state.is_edit_mode = !state.is_edit_mode;
                state.redraw();
            }
            CMD_SIDE_TOP => { state.settings.side = DockSide::Top; state.settings.save(); state.apply_settings_and_position(); }
            CMD_SIDE_BOTTOM => { state.settings.side = DockSide::Bottom; state.settings.save(); state.apply_settings_and_position(); }
            CMD_SIDE_LEFT => { state.settings.side = DockSide::Left; state.settings.save(); state.apply_settings_and_position(); }
            CMD_SIDE_RIGHT => { state.settings.side = DockSide::Right; state.settings.save(); state.apply_settings_and_position(); }
            CMD_SIZE_DEFAULT => { state.settings.dock_size = DockSize::Default; state.settings.save(); state.apply_settings_and_position(); }
            CMD_SIZE_COMPACT => { state.settings.dock_size = DockSize::Compact; state.settings.save(); state.apply_settings_and_position(); }
            CMD_BACKDROP_ACRYLIC => { state.settings.backdrop = DockBackdrop::Acrylic; state.settings.save(); state.apply_settings_and_position(); }
            CMD_BACKDROP_MICA => { state.settings.backdrop = DockBackdrop::Mica; state.settings.save(); state.apply_settings_and_position(); }
            CMD_BACKDROP_MICA_ALT => { state.settings.backdrop = DockBackdrop::MicaAlt; state.settings.save(); state.apply_settings_and_position(); }
            CMD_BACKDROP_TRANSPARENT => { state.settings.backdrop = DockBackdrop::Transparent; state.settings.save(); state.apply_settings_and_position(); }
            CMD_SHOW_SUBTITLES => { state.settings.show_subtitles = !state.settings.show_subtitles; state.settings.save(); state.redraw(); }
            CMD_ALWAYS_ON_TOP => { state.settings.always_on_top = !state.settings.always_on_top; state.settings.save(); state.update_topmost(); }
            CMD_AUTO_HIDE => {
                state.settings.auto_hide = !state.settings.auto_hide;
                state.settings.save();
                state.is_revealed = true;
                state.apply_settings_and_position();
            }
            CMD_STARTUP => set_startup_enabled(!is_startup_enabled()),
            CMD_INSTALL_HELPER => install_and_start_helper(),
            CMD_MONITOR_AUTO => {
                state.settings.monitor_index = None;
                state.settings.save();
                state.apply_settings_and_position();
            }
            c if c >= CMD_MONITOR_BASE && c < CMD_MONITOR_BASE + 16 => {
                state.settings.monitor_index = Some((c - CMD_MONITOR_BASE) as usize);
                state.settings.save();
                state.apply_settings_and_position();
            }
            CMD_CTX_MOVE_START | CMD_CTX_MOVE_CENTER | CMD_CTX_MOVE_END => {
                if let Some(kind) = target_metric {
                    let sec = match cmd {
                        CMD_CTX_MOVE_START => DockSection::Start,
                        CMD_CTX_MOVE_END => DockSection::End,
                        _ => DockSection::Center,
                    };
                    state.settings.move_metric_to_section(kind, sec, true);
                    state.settings.save();
                    state.redraw();
                }
            }
            CMD_CTX_SHIFT_EARLIER => {
                if let Some(kind) = target_metric {
                    state.settings.shift_metric_order(kind, -1);
                    state.settings.save();
                    state.redraw();
                }
            }
            CMD_CTX_SHIFT_LATER => {
                if let Some(kind) = target_metric {
                    state.settings.shift_metric_order(kind, 1);
                    state.settings.save();
                    state.redraw();
                }
            }
            CMD_CTX_HIDE => {
                if let Some(kind) = target_metric {
                    if let Some(m) = state.settings.metrics.iter_mut().find(|m| m.kind == kind) {
                        m.visible = false;
                    }
                    state.settings.save();
                    state.redraw();
                }
            }
            CMD_QUIT => {
                let _ = PostMessageW(Some(state.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            c if c >= CMD_METRIC_VIS_BASE && c < CMD_METRIC_VIS_BASE + MetricKind::ALL.len() as u32 => {
                let kind = MetricKind::ALL[(c - CMD_METRIC_VIS_BASE) as usize];
                if let Some(m) = state.settings.metrics.iter_mut().find(|m| m.kind == kind) {
                    m.visible = !m.visible;
                }
                state.settings.save();
                state.redraw();
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn flyout_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let handled = FLYOUT_STATE.with(|cell| {
        let Ok(mut guard) = cell.try_borrow_mut() else { return None };
        let Some(fly) = guard.as_mut() else { return None };

        match msg {
            WM_ACTIVATE => {
                if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                    fly.hide();
                }
                Some(LRESULT(0))
            }
            WM_KEYDOWN => {
                if wparam.0 == VK_ESCAPE_KEY {
                    fly.hide();
                }
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                if !fly.tracking_leave {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe { let _ = TrackMouseEvent(&mut tme); }
                    fly.tracking_leave = true;
                }
                let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32;
                let dx = ((lparam.0 & 0xFFFF) as i16 as f32) * 96.0 / dpi;
                let dy = (((lparam.0 >> 16) & 0xFFFF) as i16 as f32) * 96.0 / dpi;
                let over = fly.enable_btn_rect.is_some_and(|r| dx >= r.left && dx <= r.right && dy >= r.top && dy <= r.bottom);
                if over != fly.btn_hovered {
                    fly.btn_hovered = over;
                    APP_STATE.with(|a| {
                        if let Ok(ag) = a.try_borrow() {
                            if let Some(app) = ag.as_ref() {
                                fly.render(&app.reading, app.is_light);
                            }
                        }
                    });
                }
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                fly.tracking_leave = false;
                if fly.btn_hovered {
                    fly.btn_hovered = false;
                    APP_STATE.with(|a| {
                        if let Ok(ag) = a.try_borrow() {
                            if let Some(app) = ag.as_ref() {
                                fly.render(&app.reading, app.is_light);
                            }
                        }
                    });
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32;
                let dx = ((lparam.0 & 0xFFFF) as i16 as f32) * 96.0 / dpi;
                let dy = (((lparam.0 >> 16) & 0xFFFF) as i16 as f32) * 96.0 / dpi;
                if fly.enable_btn_rect.is_some_and(|r| dx >= r.left && dx <= r.right && dy >= r.top && dy <= r.bottom) {
                    fly.hide();
                    install_and_start_helper();
                }
                Some(LRESULT(0))
            }
            _ => None,
        }
    });

    if let Some(res) = handled {
        res
    } else {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let handled: Option<LRESULT> = APP_STATE.with(|cell| {
        let Ok(mut guard) = cell.try_borrow_mut() else { return None };
        let Some(state) = guard.as_mut() else { return None };

        if msg == state.wm_taskbar_created {
            state.remove_tray_icon();
            state.setup_tray_icon();
            state.destroy_appbar();
            state.create_appbar();
            return Some(LRESULT(0));
        }

        match msg {
            WM_WINDOWPOSCHANGING => {
                let pos = unsafe { &mut *(lparam.0 as *mut WINDOWPOS) };
                if (pos.flags.0 & SWP_HIDEWINDOW.0) != 0
                    && !(state.is_fullscreen || (state.settings.auto_hide && !state.is_revealed))
                {
                    pos.flags.0 &= !SWP_HIDEWINDOW.0;
                    pos.flags.0 |= SWP_SHOWWINDOW.0;
                }
                Some(LRESULT(0))
            }
            WM_SENSOR_UPDATE => {
                if let Ok(r) = state.shared_reading.lock() {
                    state.reading = r.clone();
                }
                state.evaluate_fullscreen();
                state.redraw();
                Some(LRESULT(0))
            }
            WM_DISPLAYCHANGE => {
                state.update_appbar_position();
                state.evaluate_fullscreen();
                state.redraw();
                Some(LRESULT(0))
            }
            WM_SETTINGCHANGE => {
                let new_light = is_system_light_theme();
                if new_light != state.is_light {
                    state.is_light = new_light;
                    apply_backdrop(hwnd, state.settings.backdrop, state.is_light);
                    let backdrop = state.settings.backdrop;
                    FLYOUT_STATE.with(|f| {
                        if let Ok(fg) = f.try_borrow() {
                            if let Some(fly) = fg.as_ref() {
                                apply_backdrop(fly.hwnd, backdrop, new_light);
                            }
                        }
                    });
                }
                if wparam.0 == SPI_SETWORKAREA.0 as usize {
                    state.update_appbar_position();
                }
                state.redraw();
                Some(LRESULT(0))
            }
            WM_DPICHANGED => {
                state.update_appbar_position();
                state.redraw();
                Some(LRESULT(0))
            }
            WM_APP_CALLBACK => {
                match wparam.0 as u32 {
                    ABN_POSCHANGED => {
                        state.update_appbar_position();
                        state.redraw();
                    }
                    ABN_FULLSCREENAPP => {
                        state.abn_fullscreen = lparam.0 != 0;
                        state.evaluate_fullscreen();
                    }
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_TRAYICON => {
                let mouse_msg = lparam.0 as u32;
                if mouse_msg == WM_RBUTTONUP || mouse_msg == WM_LBUTTONUP {
                    show_context_menu(state, None);
                }
                Some(LRESULT(0))
            }
            WM_KEYDOWN => {
                if wparam.0 == VK_ESCAPE_KEY && state.is_edit_mode {
                    state.is_edit_mode = false;
                    state.dragging_metric = None;
                    state.drag_cursor_dip = None;
                    state.redraw();
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDBLCLK => {
                state.is_edit_mode = !state.is_edit_mode;
                state.redraw();
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                let px = (lparam.0 & 0xFFFF) as i16 as i32;
                let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let (dx, dy) = state.client_px_to_dip(px, py);

                if !state.tracking_mouse_leave {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut tme);
                    }
                    state.tracking_mouse_leave = true;
                }

                if state.settings.auto_hide {
                    unsafe {
                        let _ = KillTimer(Some(hwnd), TIMER_COLLAPSE);
                    }
                }

                if let (Some(HitTarget::Metric(kind)), Some((ox, oy))) = (state.pressed, state.press_origin_dip) {
                    if state.is_edit_mode && state.dragging_metric.is_none() {
                        if (dx - ox) * (dx - ox) + (dy - oy) * (dy - oy) >= 25.0 {
                            state.dragging_metric = Some(kind);
                        }
                    }
                    if state.dragging_metric.is_some() {
                        state.drag_cursor_dip = Some((dx, dy));
                        state.redraw();
                        return Some(LRESULT(0));
                    }
                }

                let new_hover = state.hit_test(dx, dy);
                if new_hover != state.hovered {
                    state.hovered = new_hover;
                    state.redraw();
                }
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                state.tracking_mouse_leave = false;
                if state.hovered.is_some() || state.pressed.is_some() {
                    state.hovered = None;
                    if state.dragging_metric.is_none() {
                        state.pressed = None;
                    }
                    state.redraw();
                }
                if state.settings.auto_hide && state.is_revealed {
                    unsafe {
                        let _ = SetTimer(Some(hwnd), TIMER_COLLAPSE, 250, None);
                    }
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                let px = (lparam.0 & 0xFFFF) as i16 as i32;
                let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let (dx, dy) = state.client_px_to_dip(px, py);
                let hit = state.hit_test(dx, dy);
                state.pressed = hit;
                state.press_origin_dip = Some((dx, dy));
                if state.is_edit_mode && matches!(hit, Some(HitTarget::Metric(_))) {
                    unsafe {
                        let _ = SetCapture(hwnd);
                    }
                }
                state.redraw();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let px = (lparam.0 & 0xFFFF) as i16 as i32;
                let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let (dx, dy) = state.client_px_to_dip(px, py);

                if let Some(drag_kind) = state.dragging_metric.take() {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    state.drag_cursor_dip = None;
                    state.pressed = None;
                    state.press_origin_dip = None;

                    let hit = state.hit_test(dx, dy);
                    match hit {
                        Some(HitTarget::AddButton(sec)) => {
                            state.settings.move_metric_to_section(drag_kind, sec, true);
                        }
                        _ => {
                            let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32;
                            let is_vert = matches!(state.settings.side, DockSide::Left | DockSide::Right);
                            let ratio = if is_vert {
                                let dip_h = ((state.revealed_rect.bottom - state.revealed_rect.top).max(1) as f32 * 96.0 / dpi).max(1.0);
                                (dy / dip_h).clamp(0.0, 1.0) as f64
                            } else {
                                let dip_w = ((state.revealed_rect.right - state.revealed_rect.left).max(1) as f32 * 96.0 / dpi).max(1.0);
                                (dx / dip_w).clamp(0.0, 1.0) as f64
                            };
                            if let Some(m) = state.settings.metrics.iter_mut().find(|m| m.kind == drag_kind) {
                                m.section = DockSection::Free;
                                m.free_position_ratio = ratio;
                                m.visible = true;
                            }
                        }
                    }
                    state.settings.save();
                    state.redraw();
                    return Some(LRESULT(0));
                }

                if state.is_edit_mode {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }

                let was_pressed = state.pressed.take();
                state.press_origin_dip = None;
                state.redraw();

                let hit = state.hit_test(dx, dy);
                if hit.is_some() && hit == was_pressed {
                    match hit.unwrap() {
                        HitTarget::AddButton(sec) if state.is_edit_mode => show_add_metric_menu(state, sec),
                        HitTarget::Metric(kind) => {
                            if let Some(hrect) = state.hits.iter().find(|h| h.target == HitTarget::Metric(kind)) {
                                show_details_flyout(state, hrect.rect);
                            }
                        }
                        _ => {}
                    }
                }
                Some(LRESULT(0))
            }
            WM_RBUTTONUP => {
                let px = (lparam.0 & 0xFFFF) as i16 as i32;
                let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let (dx, dy) = state.client_px_to_dip(px, py);
                let target = match state.hit_test(dx, dy) {
                    Some(HitTarget::Metric(k)) => Some(k),
                    _ => None,
                };
                show_context_menu(state, target);
                Some(LRESULT(0))
            }
            WM_TIMER => {
                match wparam.0 {
                    TIMER_COLLAPSE => unsafe {
                        let _ = KillTimer(Some(hwnd), TIMER_COLLAPSE);
                        if state.settings.auto_hide && state.is_revealed {
                            let mut pt = POINT::default();
                            let _ = GetCursorPos(&mut pt);
                            let r = state.revealed_rect;
                            let inside = pt.x >= r.left && pt.x <= r.right && pt.y >= r.top && pt.y <= r.bottom;
                            if !inside {
                                state.start_slide(false);
                                let _ = SetTimer(Some(hwnd), TIMER_REVEAL_POLL, 50, None);
                            }
                        }
                    },
                    TIMER_REVEAL_POLL => unsafe {
                        if !state.settings.auto_hide || state.is_revealed || state.is_fullscreen {
                            let _ = KillTimer(Some(hwnd), TIMER_REVEAL_POLL);
                        } else {
                            let mut pt = POINT::default();
                            if GetCursorPos(&mut pt).is_ok() {
                                let r = state.revealed_rect;
                                let hit = match state.settings.side {
                                    DockSide::Top => pt.x >= r.left && pt.x <= r.right && pt.y >= r.top && pt.y <= r.top + 4,
                                    DockSide::Bottom => pt.x >= r.left && pt.x <= r.right && pt.y >= r.bottom - 4 && pt.y <= r.bottom + 4,
                                    DockSide::Left => pt.y >= r.top && pt.y <= r.bottom && pt.x >= r.left && pt.x <= r.left + 4,
                                    DockSide::Right => pt.y >= r.top && pt.y <= r.bottom && pt.x >= r.right - 4 && pt.x <= r.right + 4,
                                };
                                if hit {
                                    let _ = KillTimer(Some(hwnd), TIMER_REVEAL_POLL);
                                    state.start_slide(true);
                                    state.update_topmost();
                                }
                            }
                        }
                    },
                    TIMER_SLIDE => {
                        if let Some(ref anim) = state.slide {
                            let elapsed = anim.start.elapsed().as_secs_f64() * 1000.0;
                            let raw = (elapsed / anim.duration_ms).clamp(0.0, 1.0);
                            let eased = 1.0 - (1.0 - raw).powi(3);
                            let rect = RECT {
                                left: lerp_i32(anim.from.left, anim.to.left, eased),
                                top: lerp_i32(anim.from.top, anim.to.top, eased),
                                right: lerp_i32(anim.from.right, anim.to.right, eased),
                                bottom: lerp_i32(anim.from.bottom, anim.to.bottom, eased),
                            };
                            let done = raw >= 1.0;
                            let revealed_after = anim.revealing;
                            state.apply_rect(rect);
                            if done {
                                state.stop_slide();
                                state.is_revealed = revealed_after;
                                if !revealed_after && state.settings.auto_hide && !state.is_fullscreen {
                                    unsafe {
                                        let _ = SetTimer(Some(hwnd), TIMER_REVEAL_POLL, 50, None);
                                    }
                                }
                            }
                        } else {
                            state.stop_slide();
                        }
                    }
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_QUERYENDSESSION => Some(LRESULT(1)),
            WM_ENDSESSION | WM_CLOSE => {
                unsafe {
                    if !state.foreground_hook.is_invalid() {
                        let _ = UnhookWinEvent(state.foreground_hook);
                    }
                    state.remove_tray_icon();
                    state.destroy_appbar();
                    FLYOUT_STATE.with(|f| {
                        if let Ok(mut g) = f.try_borrow_mut() {
                            if let Some(fly) = g.take() {
                                let _ = DestroyWindow(fly.hwnd);
                            }
                        }
                    });
                    if msg == WM_CLOSE {
                        let _ = DestroyWindow(hwnd);
                        PostQuitMessage(0);
                    }
                }
                Some(LRESULT(0))
            }
            WM_DESTROY => {
                unsafe { PostQuitMessage(0); }
                Some(LRESULT(0))
            }
            _ => None,
        }
    });

    if let Some(res) = handled {
        res
    } else {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}

fn main() -> windows::core::Result<()> {
    if std::env::args().any(|a| a.eq_ignore_ascii_case("--helper")) {
        sensors::run_helper_loop();
    }

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT(-4isize as *mut c_void));
        let _mutex = CreateMutexW(None, true, w!("Local\\ThermoRustDockSingleInstance"))?;
        if windows::Win32::Foundation::GetLastError() == windows::Win32::Foundation::ERROR_ALREADY_EXISTS {
            return Ok(());
        }

        enable_dark_mode_menus();

        let hinstance = GetModuleHandleW(None)?;
        let class_name = w!("ThermoRustDockWnd");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassExW(&wc);

        let flyout_class = w!("ThermoRustFlyoutWnd");
        let fwc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(flyout_wnd_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: flyout_class,
            ..Default::default()
        };
        RegisterClassExW(&fwc);

        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
            class_name,
            w!("Thermo (Rust)"),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            800,
            38,
            None,
            None,
            Some(hinstance.into()),
            None,
        )?;
        configure_borderless(hwnd);

        let flyout_hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
            flyout_class,
            w!("Thermo Telemetry"),
            WS_POPUP,
            0,
            0,
            276,
            280,
            Some(hwnd),
            None,
            Some(hinstance.into()),
            None,
        )?;
        configure_rounded_popup(flyout_hwnd);

        let settings = DockSettings::load();
        let is_light = is_system_light_theme();
        apply_backdrop(hwnd, settings.backdrop, is_light);
        apply_backdrop(flyout_hwnd, settings.backdrop, is_light);

        let dpi = GetDpiForWindow(hwnd).max(96);
        let renderer = D2DRenderer::new(hwnd, 800, 38, dpi)?;
        let shared_reading = Arc::new(Mutex::new(HardwareReading::default()));

        FLYOUT_STATE.with(|f| {
            *f.borrow_mut() = Some(FlyoutState {
                hwnd: flyout_hwnd,
                renderer: None,
                visible: false,
                btn_hovered: false,
                enable_btn_rect: None,
                tracking_leave: false,
            });
        });

        let fg_hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(foreground_win_event),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );

        let wm_taskbar = RegisterWindowMessageW(w!("TaskbarCreated"));

        let mut app_state = AppState {
            hwnd,
            renderer,
            settings,
            reading: HardwareReading::default(),
            shared_reading: shared_reading.clone(),
            hits: Vec::new(),
            is_light,
            is_edit_mode: false,
            hovered: None,
            pressed: None,
            press_origin_dip: None,
            dragging_metric: None,
            drag_cursor_dip: None,
            tracking_mouse_leave: false,
            appbar_registered: false,
            autohide_registered: false,
            current_edge: ABE_TOP,
            is_topmost: false,
            is_fullscreen: false,
            abn_fullscreen: false,
            is_revealed: true,
            revealed_rect: RECT::default(),
            collapsed_rect: RECT::default(),
            monitor_bounds: RECT { left: 0, top: 0, right: 1920, bottom: 1080 },
            slide: None,
            wm_taskbar_created: wm_taskbar,
            tray_created: false,
            foreground_hook: fg_hook,
        };

        app_state.setup_tray_icon();
        app_state.create_appbar();
        app_state.evaluate_fullscreen();
        app_state.redraw();

        APP_STATE.with(|cell| {
            *cell.borrow_mut() = Some(app_state);
        });

        let hwnd_raw = hwnd.0 as usize;
        std::thread::spawn(move || {
            let mut poller = SensorPoller::new();
            loop {
                let r = poller.poll();
                if let Ok(mut guard) = shared_reading.lock() {
                    *guard = r;
                }
                let target = HWND(hwnd_raw as *mut c_void);
                if PostMessageW(Some(target), WM_SENSOR_UPDATE, WPARAM(0), LPARAM(0)).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1500));
            }
        });

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    std::process::exit(0);
}
