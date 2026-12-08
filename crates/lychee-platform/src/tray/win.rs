//! The Windows notification area icon (`Shell_NotifyIconW`), run by a thread of its own with a
//! hidden window that receives the icon's messages.

use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use crossbeam_channel::Sender;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, GetMonitorInfoW,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_SELECT, NINF_KEY,
    NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, GetMessageW,
    GetSystemMetrics, HICON, ICONINFO, MSG, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
    SM_CXSMICON, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WNDCLASSW,
};
use windows::core::{BOOL, GUID, w};

use super::{Icon, Rect, TrayEvent, unpremultiply};

/// The icon's number among its window's icons.
const ICON_ID: u32 = 1;
/// What the shell sends when something happens to the icon.
const WM_TRAY: u32 = WM_APP + 1;
/// From `set_tooltip`, on another thread.
const WM_TOOLTIP: u32 = WM_APP + 2;

pub struct Tray {
    /// The hidden window, as a number: a window handle can be used from any thread.
    hwnd: isize,
    tooltip: Arc<Mutex<String>>,
}

impl Tray {
    pub fn start(icon: Icon, tooltip: &str, events: Sender<TrayEvent>) -> Option<Tray> {
        let tooltip = Arc::new(Mutex::new(tooltip.to_string()));
        let (ready_tx, ready_rx) = crossbeam_channel::bounded(1);
        let shared = tooltip.clone();
        std::thread::Builder::new()
            .name("lychee-tray".into())
            .spawn(move || run(&icon, shared, events, &ready_tx))
            .ok()?;
        let hwnd = ready_rx.recv().ok()??;
        Some(Tray { hwnd, tooltip })
    }

    pub fn set_tooltip(&self, text: &str) {
        if let Ok(mut tooltip) = self.tooltip.lock() {
            *tooltip = text.to_string();
        }
        // SAFETY: any thread may post to a window.
        let _ = unsafe { PostMessageW(Some(self.hwnd()), WM_TOOLTIP, WPARAM(0), LPARAM(0)) };
    }

    fn hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut _)
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // The window takes the icon out and ends its thread.
        let _ = unsafe { PostMessageW(Some(self.hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

struct State {
    icon: HICON,
    tooltip: Arc<Mutex<String>>,
    events: Sender<TrayEvent>,
    /// Sent to every top-level window when Explorer starts (again): the icon has to be added anew.
    taskbar_created: u32,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn run(icon: &Icon, tooltip: Arc<Mutex<String>>, events: Sender<TrayEvent>, ready: &Sender<Option<isize>>) {
    // SAFETY: plain Win32 calls; the window and the icon belong to this thread and live as long.
    unsafe {
        let hwnd = match create_window() {
            Ok(hwnd) => hwnd,
            Err(e) => {
                tracing::warn!("no notification area icon: {e}");
                let _ = ready.send(None);
                return;
            }
        };
        let size = u32::try_from(GetSystemMetrics(SM_CXSMICON)).unwrap_or(16).max(16);
        let hicon = make_icon(icon, size).unwrap_or_default();
        let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
        STATE.with(|s| *s.borrow_mut() = Some(State { icon: hicon, tooltip, events, taskbar_created }));
        // Started before the taskbar (with Windows): TaskbarCreated adds it.
        if !add_icon(hwnd) {
            tracing::debug!("no taskbar yet for the notification area icon");
        }
        let _ = ready.send(Some(hwnd.0 as isize));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if !hicon.is_invalid() {
            let _ = DestroyIcon(hicon);
        }
    }
}

unsafe fn create_window() -> windows::core::Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: w!("LycheeTrayIcon"),
            ..Default::default()
        };
        // Fails harmlessly when the class is still registered from an earlier icon.
        RegisterClassW(&class);
        // A hidden top-level window: message-only windows don't hear TaskbarCreated.
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("LycheeTrayIcon"),
            w!("Lychee"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }
}

fn notify_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: ICON_ID, ..Default::default() }
}

/// The tooltip, cut to what fits.
fn set_tip(data: &mut NOTIFYICONDATAW, text: &str) {
    let mut wide: Vec<u16> = text.encode_utf16().take(data.szTip.len() - 1).collect();
    if wide.last().is_some_and(|u| (0xD800..0xDC00).contains(u)) {
        wide.pop();
    }
    data.szTip = [0; 128];
    data.szTip[..wide.len()].copy_from_slice(&wide);
}

/// Put the icon in the notification area, and report whether that worked. False while there is
/// no taskbar.
unsafe fn add_icon(hwnd: HWND) -> bool {
    let state = STATE.with(|s| {
        s.borrow()
            .as_ref()
            .map(|s| (s.icon, s.tooltip.lock().map(|t| t.clone()).unwrap_or_default(), s.events.clone()))
    });
    let Some((icon, tip, events)) = state else { return false };
    let mut data = notify_data(hwnd);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
    data.uCallbackMessage = WM_TRAY;
    data.hIcon = icon;
    set_tip(&mut data, &tip);
    let added = unsafe { Shell_NotifyIconW(NIM_ADD, &data).as_bool() };
    if added {
        // Clicks then come as NIN_SELECT, with the icon's position.
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        let _ = unsafe { Shell_NotifyIconW(NIM_SETVERSION, &data) };
    }
    let _ = events.send(TrayEvent::Shown(added));
    added
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_TRAY => {
                // NOTIFYICON_VERSION_4: the event in the low word of lParam, where on screen in wParam.
                let event = (lparam.0 as u32) & 0xffff;
                // A click, Enter or Space on the focused icon, or a right click (the drop-down has
                // what a menu would).
                if event == NIN_SELECT || event == NIN_SELECT | NINF_KEY || event == WM_CONTEXTMENU {
                    let anchor =
                        POINT { x: i32::from(wparam.0 as u16 as i16), y: i32::from((wparam.0 >> 16) as u16 as i16) };
                    clicked(hwnd, anchor);
                }
                LRESULT(0)
            }
            WM_TOOLTIP => {
                let tip = STATE.with(|s| s.borrow().as_ref().and_then(|s| s.tooltip.lock().ok().map(|t| t.clone())));
                if let Some(tip) = tip {
                    let mut data = notify_data(hwnd);
                    data.uFlags = NIF_TIP | NIF_SHOWTIP;
                    set_tip(&mut data, &tip);
                    let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = Shell_NotifyIconW(NIM_DELETE, &notify_data(hwnd));
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ if msg != 0 && STATE.with(|s| s.borrow().as_ref().is_some_and(|s| s.taskbar_created == msg)) => {
                // Explorer started again, with an empty notification area.
                add_icon(hwnd);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// Report a click with where the icon is, the usable part of its monitor and that monitor's scale.
unsafe fn clicked(hwnd: HWND, anchor: POINT) {
    unsafe {
        let id = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: hwnd,
            uID: ICON_ID,
            guidItem: GUID::zeroed(),
        };
        let icon = match Shell_NotifyIconGetRect(&id) {
            Ok(r) => rect(r),
            Err(_) => Rect::new(anchor.x, anchor.y, 1, 1),
        };
        let centre = POINT { x: icon.x + icon.width / 2, y: icon.y + icon.height / 2 };
        let monitor = MonitorFromPoint(centre, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return;
        }
        let (mut dpi, mut dpi_y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
        let event = TrayEvent::Clicked { icon, area: rect(info.rcWork), scale: f64::from(dpi.max(1)) / 96.0 };
        STATE.with(|s| {
            if let Some(s) = s.borrow().as_ref() {
                let _ = s.events.send(event);
            }
        });
    }
}

fn rect(r: RECT) -> Rect {
    Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
}

/// The icon at `size` pixels: 32-bit colour with straight alpha.
unsafe fn make_icon(icon: &Icon, size: u32) -> Option<HICON> {
    let pixels: Vec<u32> = icon.scaled_argb(size).into_iter().map(unpremultiply).collect();
    let side = size as i32;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side,
            // Rows from the top down.
            biHeight: -side,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let mut bits = std::ptr::null_mut();
        let colour = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            let _ = DeleteObject(colour.into());
            return None;
        }
        // 0xAARRGGBB words lie in memory as B, G, R, A: a 32-bit DIB's pixels.
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u32>(), pixels.len());
        // With an alpha channel the mask is ignored, but it has to exist. Its rows are padded to
        // 16 bits.
        let mask_bits = vec![0u8; size.div_ceil(16) as usize * 2 * size as usize];
        let mask = CreateBitmap(side, side, 1, 1, Some(mask_bits.as_ptr().cast()));
        let icon_info = ICONINFO { fIcon: BOOL::from(true), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: colour };
        let hicon = CreateIconIndirect(&icon_info).ok();
        let _ = DeleteObject(colour.into());
        let _ = DeleteObject(mask.into());
        hicon
    }
}
