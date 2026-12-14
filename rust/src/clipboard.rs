//! egui-winit consumes Ctrl+V when there is no text clipboard format.
//! Observe paste only on Folio's own window, before the text adapter.
//! Also writes pictures to the clipboard (Copy as image, export.rs) as PNG and CF_DIBV5.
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
/// Folio's window: the clipboard needs an owner window for SetClipboardData to succeed.
static WINDOW: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn install(cc: &eframe::CreationContext<'_>) {
    let Ok(handle) = cc.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win) = handle.as_raw() else {
        return;
    };
    let _ = CTX.set(cc.egui_ctx.clone());
    WINDOW.store(win.hwnd.get() as usize, Ordering::Release);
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

/// A packed DIB with a BITMAPV5HEADER (CF_DIBV5): 32-bit BGRA rows bottom-up with straight
/// alpha and explicit channel masks, so apps that read alpha keep it and the rest see an
/// opaque sRGB bitmap. `rgba` is straight (not premultiplied) RGBA, top row first.
pub(crate) fn dibv5(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    const HEADER: usize = 124;
    let row = width as usize * 4;
    let mut out = Vec::with_capacity(HEADER + row * height as usize);
    let u32le = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_le_bytes());
    u32le(&mut out, HEADER as u32);
    u32le(&mut out, width);
    u32le(&mut out, height); // positive: bottom-up
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    u32le(&mut out, 3); // BI_BITFIELDS
    u32le(&mut out, (row * height as usize) as u32);
    u32le(&mut out, 3780); // 96 dpi in pixels per metre
    u32le(&mut out, 3780);
    u32le(&mut out, 0);
    u32le(&mut out, 0);
    for mask in [0x00FF_0000u32, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000] {
        u32le(&mut out, mask);
    }
    u32le(&mut out, 0x7352_4742); // LCS_sRGB
    out.resize(out.len() + 36 + 12, 0); // endpoints and gamma (unused for sRGB)
    u32le(&mut out, 4); // LCS_GM_IMAGES
    u32le(&mut out, 0);
    u32le(&mut out, 0);
    u32le(&mut out, 0);
    debug_assert_eq!(out.len(), HEADER);
    for y in (0..height as usize).rev() {
        for px in rgba[y * row..(y + 1) * row].chunks_exact(4) {
            out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
    }
    out
}

/// Straight RGBA of a pixmap (tiny-skia keeps premultiplied pixels).
fn straight(pix: &tiny_skia::Pixmap) -> Vec<u8> {
    pix.pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect()
}

/// Puts a picture on the clipboard as PNG (for browsers, chat apps and Office) and as a
/// CF_DIBV5 bitmap (for everything else).
pub(crate) fn put_image(pix: &tiny_skia::Pixmap) -> Result<(), String> {
    let png = pix.encode_png().map_err(|e| e.to_string())?;
    let dib = dibv5(pix.width(), pix.height(), &straight(pix));
    write(png, dib)
}

#[cfg(test)]
thread_local! {
    static TEST_COPY: std::cell::RefCell<Option<(Vec<u8>, Vec<u8>)>> = const { std::cell::RefCell::new(None) };
}
/// Tests never touch the real clipboard: the last copy on this thread, as (PNG, DIB).
#[cfg(test)]
pub(crate) fn take_test_copy() -> Option<(Vec<u8>, Vec<u8>)> {
    TEST_COPY.with(|c| c.borrow_mut().take())
}
#[cfg(test)]
fn write(png: Vec<u8>, dib: Vec<u8>) -> Result<(), String> {
    TEST_COPY.with(|c| *c.borrow_mut() = Some((png, dib)));
    Ok(())
}
#[cfg(not(test))]
fn write(png: Vec<u8>, dib: Vec<u8>) -> Result<(), String> {
    use windows_sys::Win32::System::Memory::*;
    unsafe {
        // Another app may hold the clipboard for a moment.
        let mut open = false;
        for _ in 0..10 {
            if OpenClipboard(WINDOW.load(Ordering::Acquire) as HWND) != 0 {
                open = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        if !open {
            return Err("the clipboard is busy".into());
        }
        EmptyClipboard();
        let put = |format: u32, bytes: &[u8]| -> bool {
            let mem = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
            if mem.is_null() {
                return false;
            }
            let at = GlobalLock(mem) as *mut u8;
            if at.is_null() {
                GlobalFree(mem);
                return false;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), at, bytes.len());
            GlobalUnlock(mem);
            // The clipboard owns the memory once it accepts it.
            if SetClipboardData(format, mem).is_null() {
                GlobalFree(mem);
                return false;
            }
            true
        };
        let png_format = *PNG.get_or_init(|| RegisterClipboardFormatW([80, 78, 71, 0].as_ptr()));
        let a = png_format != 0 && put(png_format, &png);
        let b = put(17, &dib); // CF_DIBV5
        CloseClipboard();
        if a || b {
            Ok(())
        } else {
            Err("Windows refused the image".into())
        }
    }
}

#[test]
fn dib_layout() {
    // 2x2: red, green / blue, half-transparent white (straight alpha).
    let rgba = [255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 128];
    let d = dibv5(2, 2, &rgba);
    assert_eq!(d.len(), 124 + 16);
    let u32at = |i: usize| u32::from_le_bytes(d[i..i + 4].try_into().unwrap());
    assert_eq!((u32at(0), u32at(4), u32at(8)), (124, 2, 2));
    assert_eq!(u16::from_le_bytes([d[12], d[13]]), 1);
    assert_eq!(u16::from_le_bytes([d[14], d[15]]), 32);
    assert_eq!((u32at(16), u32at(20)), (3, 16));
    assert_eq!((u32at(40), u32at(44), u32at(48), u32at(52)), (0xFF0000, 0xFF00, 0xFF, 0xFF00_0000));
    assert_eq!(u32at(56), 0x7352_4742);
    assert_eq!(u32at(108), 4);
    // Bottom row first, BGRA.
    assert_eq!(&d[124..132], &[255, 0, 0, 255, 255, 255, 255, 128]);
    assert_eq!(&d[132..140], &[0, 0, 255, 255, 0, 255, 0, 255]);
    // A premultiplied pixmap comes out straight.
    let mut pix = tiny_skia::Pixmap::new(1, 1).unwrap();
    pix.fill(tiny_skia::Color::from_rgba8(200, 100, 50, 128));
    let s = straight(&pix);
    assert!((s[0] as i32 - 200).abs() <= 2 && (s[1] as i32 - 100).abs() <= 2 && s[3] == 128, "{s:?}");
}
#[test]
fn routing() {
    assert!(paste_key(86, true, false));
    assert!(!paste_key(86, false, false));
    assert!(!paste_key(86, true, true));
    assert!(!paste_key(65, true, false));
}
