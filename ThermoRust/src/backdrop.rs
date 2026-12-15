use crate::settings::DockBackdrop;
use std::ffi::c_void;
use windows::Win32::Foundation::HWND;
use windows::core::{BOOL, PCSTR, w};
use windows::Win32::Graphics::Dwm::{
    DWM_BB_BLURREGION, DWM_BLURBEHIND, DWMWA_BORDER_COLOR, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWM_SYSTEMBACKDROP_TYPE,
    DWMSBT_AUTO, DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TABBEDWINDOW, DWMSBT_TRANSIENTWINDOW,
    DWMWCP_DONOTROUND, DwmEnableBlurBehindWindow, DwmExtendFrameIntoClientArea,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::CreateRectRgn;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Controls::MARGINS;

const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;
const WCA_ACCENT_POLICY: u32 = 19;
const ACCENT_DISABLED: u32 = 0;
const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;

#[repr(C)]
struct AccentPolicy {
    accent_state: u32,
    accent_flags: u32,
    gradient_color: u32,
    animation_id: u32,
}

#[repr(C)]
struct WindowCompositionAttribData {
    attrib: u32,
    pv_data: *mut c_void,
    cb_data: usize,
}

type FnSetWindowCompositionAttribute =
    unsafe extern "system" fn(HWND, *const WindowCompositionAttribData) -> BOOL;
type FnSetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
type FnFlushMenuThemes = unsafe extern "system" fn();

pub fn enable_dark_mode_menus() {
    unsafe {
        if let Ok(uxtheme) = LoadLibraryW(w!("uxtheme.dll")) {
            // Ordinal 135 = SetPreferredAppMode (1 = AllowDark, 2 = ForceDark)
            if let Some(p) = GetProcAddress(uxtheme, PCSTR(135usize as *const u8)) {
                let set_mode: FnSetPreferredAppMode = std::mem::transmute(p);
                let _ = set_mode(1);
            }
            // Ordinal 136 = FlushMenuThemes
            if let Some(p) = GetProcAddress(uxtheme, PCSTR(136usize as *const u8)) {
                let flush: FnFlushMenuThemes = std::mem::transmute(p);
                flush();
            }
        }
    }
}

pub fn is_system_light_theme() -> bool {
    unsafe {
        let mut value: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let ok = RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        );
        if ok.is_ok() {
            return value != 0;
        }
    }
    false
}

pub fn configure_borderless(hwnd: HWND) {
    unsafe {
        let corner = DWMWCP_DONOTROUND.0 as u32;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&corner as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );

        let border_none = DWMWA_COLOR_NONE;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&border_none as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );

        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }
}

pub fn configure_rounded_popup(hwnd: HWND) {
    unsafe {
        let corner = 2u32; // DWMWCP_ROUND
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&corner as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );

        let border_none = DWMWA_COLOR_NONE;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&border_none as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        );

        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }
}

pub fn apply_backdrop(hwnd: HWND, backdrop: DockBackdrop, is_light: bool) {
    unsafe {
        let dark_mode: i32 = if is_light { 0 } else { 1 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark_mode as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        );

        match backdrop {
            DockBackdrop::Acrylic => {
                // Clear DWM system backdrop first so SetWindowCompositionAttribute controls Acrylic
                set_dwm_system_backdrop(hwnd, DWMSBT_AUTO);
                // Taskbar-matched Acrylic tint
                // Format is AABBGGRR.
                let color = if is_light { 0xD2F3_F3F3 } else { 0xE616_1616 };
                set_accent_policy(hwnd, ACCENT_ENABLE_ACRYLICBLURBEHIND, color);
            }
            DockBackdrop::Mica => {
                set_accent_policy(hwnd, ACCENT_DISABLED, 0);
                set_dwm_system_backdrop(hwnd, DWMSBT_MAINWINDOW);
            }
            DockBackdrop::MicaAlt => {
                set_accent_policy(hwnd, ACCENT_DISABLED, 0);
                set_dwm_system_backdrop(hwnd, DWMSBT_TABBEDWINDOW);
            }
            DockBackdrop::Transparent => {
                set_accent_policy(hwnd, ACCENT_DISABLED, 0);
                set_dwm_system_backdrop(hwnd, DWMSBT_NONE);
                let rgn = CreateRectRgn(0, 0, -1, -1);
                if !rgn.is_invalid() {
                    let bb = DWM_BLURBEHIND {
                        dwFlags: DWM_BB_BLURREGION,
                        fEnable: BOOL(1),
                        hRgnBlur: rgn,
                        fTransitionOnMaximized: BOOL(0),
                    };
                    let _ = DwmEnableBlurBehindWindow(hwnd, &bb);
                }
            }
        }
        let _ = DWMSBT_TRANSIENTWINDOW;
    }
}

unsafe fn set_dwm_system_backdrop(hwnd: HWND, backdrop: DWM_SYSTEMBACKDROP_TYPE) {
    let val = backdrop.0;
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&val as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        )
    };
}

unsafe fn set_accent_policy(hwnd: HWND, accent_state: u32, gradient_color: u32) {
    unsafe {
        if let Ok(user32) = LoadLibraryW(w!("user32.dll")) {
            if let Some(p) = GetProcAddress(user32, PCSTR(c"SetWindowCompositionAttribute".as_ptr().cast())) {
                let func: FnSetWindowCompositionAttribute = std::mem::transmute(p);
                let mut policy = AccentPolicy {
                    accent_state,
                    accent_flags: 0,
                    gradient_color,
                    animation_id: 0,
                };
                let data = WindowCompositionAttribData {
                    attrib: WCA_ACCENT_POLICY,
                    pv_data: (&mut policy as *mut AccentPolicy).cast(),
                    cb_data: std::mem::size_of::<AccentPolicy>(),
                };
                let _ = func(hwnd, &data);
            }
        }
    }
}
