//! The message window. It exists while the overlay is on, but is visible only for the few
//! seconds of a message, so in between it costs the game nothing.
use crate::overlay::{Message, Tone, position};
use ::windows::Win32::{
    Foundation::{COLORREF, E_NOTIMPL, HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::{
        Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute},
        Gdi::{
            BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreateSolidBrush,
            DEFAULT_CHARSET, DRAW_TEXT_FORMAT, DT_CALCRECT, DT_END_ELLIPSIS, DT_NOPREFIX,
            DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, EndPaint, FW_SEMIBOLD, FillRect,
            GetDC, GetMonitorInfoW, HDC, HFONT, InvalidateRect, MONITOR_DEFAULTTOPRIMARY,
            MONITORINFO, MonitorFromWindow, OUT_DEFAULT_PRECIS, PAINTSTRUCT, ReleaseDC,
            SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
        },
    },
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
            GetForegroundWindow, GetMessageW, HTTRANSPARENT, HWND_TOPMOST, KillTimer, LWA_ALPHA,
            MA_NOACTIVATE, MSG, PostMessageW, PostQuitMessage, RegisterClassW, SW_HIDE,
            SWP_NOACTIVATE, SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetTimer,
            SetWindowDisplayAffinity, SetWindowPos, ShowWindow, WDA_EXCLUDEFROMCAPTURE, WM_APP,
            WM_CLOSE, WM_DESTROY, WM_MOUSEACTIVATE, WM_NCHITTEST, WM_PAINT, WM_TIMER, WNDCLASSW,
            WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
            WS_POPUP,
        },
    },
};
use ::windows::core::w;
use medalcraft_core::{Error, Result};
use std::{cell::RefCell, sync::mpsc, thread::JoinHandle};

const SHOWN_MS: u32 = 3000;
const SHOW: u32 = WM_APP;
const TIMER: usize = 1;
const OPACITY: u8 = 235;
/// Sizes at 96 DPI.
const HEIGHT: f32 = 42.0;
const PADDING: f32 = 16.0;
const DOT: f32 = 9.0;
const GAP: f32 = 10.0;
const FONT: f32 = 15.0;
const MARGIN: f32 = 24.0;
const MAX_TEXT: f32 = 420.0;

const fn rgb(r: u32, g: u32, b: u32) -> COLORREF {
    COLORREF(r | g << 8 | b << 16)
}
const CARD: COLORREF = rgb(0x1b, 0x1b, 0x21);
const TEXT: COLORREF = rgb(0xf4, 0xf4, 0xf5);

fn dot(tone: Tone) -> COLORREF {
    match tone {
        Tone::Good => rgb(0x4a, 0xde, 0x80),
        Tone::Bad => rgb(0xff, 0x8f, 0x8f),
        Tone::Recording => rgb(0xef, 0x44, 0x44),
    }
}

struct Shown {
    text: Vec<u16>,
    tone: Tone,
    scale: f32,
}

thread_local! {
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
}

pub struct Overlay {
    hwnd: isize,
    thread: Option<JoinHandle<()>>,
}

impl Overlay {
    /// Fails when Windows would not keep the window out of recordings (before 10 2004).
    pub fn start() -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("overlay".into())
            .spawn(move || {
                let created = create();
                let ok = created.is_ok();
                let _ = tx.send(created);
                if ok {
                    run();
                }
            })
            .map_err(|e| Error::backend(format!("spawn overlay thread: {e}")))?;
        let hwnd = rx
            .recv()
            .map_err(|_| Error::backend("overlay thread exited"))?
            .map_err(|e| Error::backend(format!("no overlay window: {e}")))?;
        Ok(Self {
            hwnd,
            thread: Some(thread),
        })
    }

    /// Replaces the message on the screen, if any.
    pub fn show(&self, message: Message) {
        let message = Box::into_raw(Box::new(message));
        let hwnd = HWND(self.hwnd as *mut _);
        // SAFETY: the window procedure takes the box over; it is freed here when the
        // message was not queued.
        unsafe {
            if PostMessageW(Some(hwnd), SHOW, WPARAM(0), LPARAM(message as isize)).is_err() {
                drop(Box::from_raw(message));
            }
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        let hwnd = HWND(self.hwnd as *mut _);
        // SAFETY: a window that is already gone only makes the call fail.
        let asked = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let (Ok(()), Some(thread)) = (asked, self.thread.take()) {
            let _ = thread.join();
        }
    }
}

/// First build that leaves a window out of captures. Earlier ones report success too, but
/// record a black rectangle in its place.
const FIRST_BUILD: u32 = 19041;

fn create() -> ::windows::core::Result<isize> {
    if super::build_number().is_none_or(|build| build < FIRST_BUILD) {
        return Err(E_NOTIMPL.into());
    }
    let class = w!("MedalCraftOverlay");
    // SAFETY: the class and its name are static, and the window belongs to this thread,
    // which also runs its message loop.
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        // A second registration fails, and the first one stays valid.
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: class,
            ..Default::default()
        });
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            class,
            w!("MedalCraft overlay"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance),
            None,
        )?;
        let hidden_from_capture = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)
            .and_then(|()| SetLayeredWindowAttributes(hwnd, COLORREF(0), OPACITY, LWA_ALPHA));
        if let Err(e) = hidden_from_capture {
            let _ = DestroyWindow(hwnd);
            return Err(e);
        }
        // Rounded corners exist from Windows 11 on.
        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const round).cast(),
            size_of_val(&round) as u32,
        );
        Ok(hwnd.0 as isize)
    }
}

fn run() {
    let mut msg = MSG::default();
    // SAFETY: `msg` is valid for every call; the loop ends with the window.
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            DispatchMessageW(&msg);
        }
    }
}

fn font(scale: f32) -> HFONT {
    // SAFETY: only plain values and a static string are passed.
    unsafe {
        CreateFontW(
            -(FONT * scale).round() as i32,
            0,
            0,
            0,
            FW_SEMIBOLD.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            w!("Segoe UI"),
        )
    }
}

fn draw_text(dc: HDC, shown: &mut Shown, area: &mut RECT, extra: DRAW_TEXT_FORMAT) {
    let font = font(shown.scale);
    let format = DT_SINGLELINE | DT_NOPREFIX | DT_VCENTER | extra;
    // SAFETY: the device context is valid during the call, and the font is taken out of
    // it before it is deleted.
    unsafe {
        let old = SelectObject(dc, font.into());
        DrawTextW(dc, &mut shown.text, area, format);
        SelectObject(dc, old);
        let _ = DeleteObject(font.into());
    }
}

fn text_width(dc: HDC, shown: &mut Shown) -> i32 {
    let mut area = RECT::default();
    draw_text(dc, shown, &mut area, DT_CALCRECT);
    area.right - area.left
}

/// On the monitor of the window in front, which is the game.
fn show(hwnd: HWND, message: Message) {
    // SAFETY: all structures are live and sized as the calls expect; a handle that is no
    // longer valid only makes a call fail.
    unsafe {
        let monitor = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return;
        }
        let (mut dpi, mut dpi_y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
        let scale = dpi as f32 / 96.0;
        let px = |v: f32| (v * scale).round() as i32;
        let mut shown = Shown {
            text: message.text.encode_utf16().collect(),
            tone: message.tone,
            scale,
        };
        let dc = GetDC(Some(hwnd));
        let text = text_width(dc, &mut shown).min(px(MAX_TEXT)) + 2;
        ReleaseDC(Some(hwnd), dc);
        let size = (px(2.0 * PADDING + DOT + GAP) + text, px(HEIGHT));
        let m = info.rcMonitor;
        let area = (m.left, m.top, m.right, m.bottom);
        let (x, y) = position(message.place, area, size, px(MARGIN));
        SHOWN.with_borrow_mut(|s| *s = Some(shown));
        let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, size.0, size.1, flags);
        let _ = InvalidateRect(Some(hwnd), None, false);
        SetTimer(Some(hwnd), TIMER, SHOWN_MS, None);
    }
}

fn paint(hwnd: HWND) {
    let mut paint = PAINTSTRUCT::default();
    let mut area = RECT::default();
    // SAFETY: BeginPaint and EndPaint are paired, and every object made here is deleted
    // after it has been taken out of the device context.
    unsafe {
        let dc = BeginPaint(hwnd, &mut paint);
        let _ = GetClientRect(hwnd, &mut area);
        SHOWN.with_borrow_mut(|shown| {
            if let Some(shown) = shown {
                draw(dc, shown, area);
            }
        });
        let _ = EndPaint(hwnd, &paint);
    }
}

fn draw(dc: HDC, shown: &mut Shown, area: RECT) {
    let px = |v: f32| (v * shown.scale).round() as i32;
    let mut mark = RECT {
        left: px(PADDING),
        ..area
    };
    let mut text = RECT {
        left: px(PADDING + DOT + GAP),
        right: area.right - px(PADDING) + 2,
        ..area
    };
    // SAFETY: the caller gives a valid device context; the brush is not selected into it,
    // so it can be deleted.
    unsafe {
        let card = CreateSolidBrush(CARD);
        FillRect(dc, &area, card);
        let _ = DeleteObject(card.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, dot(shown.tone));
    }
    let mut circle = Shown {
        text: "●".encode_utf16().collect(),
        ..*shown
    };
    draw_text(dc, &mut circle, &mut mark, DRAW_TEXT_FORMAT(0));
    // SAFETY: as above.
    unsafe { SetTextColor(dc, TEXT) };
    draw_text(dc, shown, &mut text, DT_END_ELLIPSIS);
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        SHOW => {
            // SAFETY: only `Overlay::show` sends this message, with a box it gave away.
            let message = unsafe { Box::from_raw(lparam.0 as *mut Message) };
            show(hwnd, *message);
        }
        WM_TIMER => {
            // SAFETY: the window belongs to this thread.
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER);
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
        WM_PAINT => paint(hwnd),
        WM_NCHITTEST => return LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        // SAFETY: called on the thread of the window's message loop.
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        // SAFETY: called with the arguments that the system gave.
        _ => return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::windows::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, GetPixel,
    };

    /// Drawn on a bitmap, so nothing appears on the screen.
    #[test]
    fn draws_the_dot_and_the_text_on_the_card() {
        let mut shown = Shown {
            text: "Zapisano klip, 0:30".encode_utf16().collect(),
            tone: Tone::Good,
            scale: 1.0,
        };
        let area = RECT {
            right: 220,
            bottom: HEIGHT as i32,
            ..Default::default()
        };
        // SAFETY: every object is made here, used on this thread and deleted at the end.
        unsafe {
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, area.right, area.bottom);
            let old = SelectObject(dc, bitmap.into());
            // The window must be as wide as the whole text.
            let width = text_width(dc, &mut shown);
            assert!((100..180).contains(&width), "{width}");
            draw(dc, &mut shown, area);
            assert_eq!(GetPixel(dc, 1, 1), CARD);
            let green = (16..28)
                .flat_map(|x| (8..34).map(move |y| (x, y)))
                .filter(|(x, y)| GetPixel(dc, *x, *y) == dot(Tone::Good))
                .count();
            assert!(green > 20, "{green}");
            let light = (35..205)
                .flat_map(|x| (8..34).map(move |y| (x, y)))
                .filter(|(x, y)| GetPixel(dc, *x, *y).0 & 0xff > 0xb0)
                .count();
            assert!(light > 100, "{light}");
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            ReleaseDC(None, screen);
        }
    }
}
