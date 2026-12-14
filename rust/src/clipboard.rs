//! egui-winit consumes Ctrl+V when there is no text clipboard format.
//! Observe paste only on Folio's own window, before the text adapter.
use eframe::egui::Context;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    OnceLock,
};
use windows_sys::Win32::{
    Foundation::*,
    System::DataExchange::*,
    UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};
static REQUEST: AtomicBool = AtomicBool::new(false);
static CTX: OnceLock<Context> = OnceLock::new();
static PNG: OnceLock<u32> = OnceLock::new();

pub fn install(cc: &eframe::CreationContext<'_>) {
    let Ok(handle) = cc.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win) = handle.as_raw() else {
        return;
    };
    let _ = CTX.set(cc.egui_ctx.clone());
    // The callback has static storage and holds no borrowed window data.
    unsafe {
        let _ = PNG.set(RegisterClipboardFormatW([80, 78, 71, 0].as_ptr()));
        SetWindowSubclass(win.hwnd.get() as HWND, Some(on_message), 712, 0);
    }
}
fn paste_key(key: usize, ctrl: bool, repeat: bool) -> bool {
    key == VK_V as usize && ctrl && !repeat
}
unsafe extern "system" fn on_message(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        RemoveWindowSubclass(hwnd, Some(on_message), id);
    }
    if msg == WM_KEYDOWN && paste_key(w, GetKeyState(VK_CONTROL as i32) < 0, l & (1 << 30) != 0) {
        // Text wins: copies from Office or browsers carry a picture next to the text, and
        // that paste belongs to the focused terminal or note.
        // CF_UNICODETEXT and CF_TEXT.
        let text = [13u32, 1]
            .iter()
            .any(|&format| IsClipboardFormatAvailable(format) != 0);
        if !text
            && [2, 8, 17, *PNG.get().unwrap_or(&0)]
                .iter()
                .any(|&format| format != 0 && IsClipboardFormatAvailable(format) != 0)
        {
            REQUEST.store(true, Ordering::Release);
            if let Some(ctx) = CTX.get() {
                ctx.request_repaint();
            }
            return 0;
        }
    }
    DefSubclassProc(hwnd, msg, w, l)
}
pub fn take() -> bool {
    REQUEST.swap(false, Ordering::AcqRel)
}
#[test]
fn routing() {
    assert!(paste_key(86, true, false));
    assert!(!paste_key(86, false, false));
    assert!(!paste_key(86, true, true));
    assert!(!paste_key(65, true, false));
}
