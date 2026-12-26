//! The message window. It exists while the overlay is on, but is visible only for the few
//! seconds of a message, so in between it costs the game nothing.
use super::card::{self, Card};
use crate::overlay::{Message, position};
use ::windows::Win32::{
    Foundation::{COLORREF, E_NOTIMPL, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM},
    Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
        CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject,
        GetMonitorInfoW, HBITMAP, HDC, HGDIOBJ, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
        MonitorFromWindow, SelectObject,
    },
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow,
            GetMessageW, HTTRANSPARENT, HWND_TOPMOST, KillTimer, MA_NOACTIVATE, MSG, PostMessageW,
            PostQuitMessage, RegisterClassW, SPI_GETCLIENTAREAANIMATION, SW_HIDE, SWP_NOACTIVATE,
            SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetTimer,
            SetWindowDisplayAffinity, SetWindowPos, ShowWindow, SystemParametersInfoW, ULW_ALPHA,
            UpdateLayeredWindow, WDA_EXCLUDEFROMCAPTURE, WM_APP, WM_CLOSE, WM_DESTROY,
            WM_MOUSEACTIVATE, WM_NCHITTEST, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
        },
    },
};
use ::windows::core::{BOOL, w};
use medalcraft_core::{Error, Result, config::OverlayPlace};
use std::{
    cell::RefCell,
    sync::mpsc,
    thread::JoinHandle,
    time::{Duration, Instant},
};

const SHOW: u32 = WM_APP;
const TIMER: usize = 1;
/// While the card moves. In between the timer sleeps until the card has to go.
const FRAME_MS: u64 = 15;
const APPEAR: Duration = Duration::from_millis(220);
/// Sizes at 96 DPI. The movement is small: it should catch the eye, not take it from the game.
const MARGIN: f32 = 24.0;
const SLIDE: f32 = 8.0;

/// The card in the form that the window takes.
struct Picture {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
}

impl Picture {
    fn new(card: &Card) -> ::windows::core::Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: card.width,
                // From the top down.
                biHeight: -card.height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        // SAFETY: the bitmap has four bytes for every pixel, as many as the card; the objects
        // are owned by the result.
        unsafe {
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            std::ptr::copy_nonoverlapping(card.pixels.as_ptr(), bits.cast(), card.pixels.len());
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, bitmap.into());
            Ok(Self { dc, bitmap, old })
        }
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        // SAFETY: owned only here; the bitmap leaves the device context before it goes.
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

struct Shown {
    picture: Picture,
    size: SIZE,
    /// Where it rests, and from how far below it comes.
    at: POINT,
    slide: f32,
    since: Instant,
    until: Instant,
}

thread_local! {
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
    static LIBRARY: RefCell<Option<card::Library>> = const { RefCell::new(None) };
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
                // Here, not in the destructors at the end of the thread.
                SHOWN.take();
                LIBRARY.take();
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

pub(super) fn can_be_left_out() -> bool {
    super::build_number().is_some_and(|build| build >= FIRST_BUILD)
}

fn create() -> ::windows::core::Result<isize> {
    if !can_be_left_out() {
        return Err(E_NOTIMPL.into());
    }
    LIBRARY.set(Some(card::Library::start().ok_or(E_NOTIMPL)?));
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
        if let Err(e) = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) {
            let _ = DestroyWindow(hwnd);
            return Err(e);
        }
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

/// People can switch the movements of Windows off.
pub fn moves() -> bool {
    let mut on = BOOL(1);
    // SAFETY: this query writes one BOOL.
    let asked = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut on).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    asked.is_err() || on.as_bool()
}

/// On the monitor of the window in front, which is the game.
fn show(hwnd: HWND, message: Message) {
    // SAFETY: all structures are live and sized as the calls expect; a handle that is no
    // longer valid only makes a call fail.
    let (area, scale) = unsafe {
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
        let m = info.rcMonitor;
        ((m.left, m.top, m.right, m.bottom), dpi as f32 / 96.0)
    };
    let card = LIBRARY.with_borrow(|l| Some(card::draw(l.as_ref()?, &message, scale)));
    let Some(card) = card else { return };
    let picture = match Picture::new(&card) {
        Ok(picture) => picture,
        Err(e) => return tracing::warn!(error = %e, "no picture of the message"),
    };
    // The shadow is a part of the picture, but not of the distance from the edge.
    let margin = (MARGIN * scale).round() as i32 - card.shadow;
    let (x, y) = position(message.place, area, (card.width, card.height), margin);
    let from_top = matches!(
        message.place,
        OverlayPlace::TopLeft | OverlayPlace::Top | OverlayPlace::TopRight
    );
    let now = Instant::now();
    // The next message takes the place of the one on the screen without a new entrance.
    let still = !moves() || SHOWN.with_borrow(Option::is_some);
    let since = now.checked_sub(APPEAR).filter(|_| still).unwrap_or(now);
    let size = SIZE {
        cx: card.width,
        cy: card.height,
    };
    SHOWN.set(Some(Shown {
        picture,
        size,
        at: POINT { x, y },
        slide: if from_top { -SLIDE } else { SLIDE } * scale,
        since,
        until: now + message.shown,
    }));
    step(hwnd);
    let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE;
    // SAFETY: the window belongs to this thread.
    unsafe {
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
    }
}

/// How visible the card is, from 0 to 1, and when that changes next. `None`: it is over.
fn phase(since: Duration, left: Option<Duration>, moves: bool) -> Option<(f32, Duration)> {
    let frame = Duration::from_millis(FRAME_MS);
    let part = |d: Duration| (d.as_secs_f32() / APPEAR.as_secs_f32()).min(1.0);
    let left = left.filter(|l| !l.is_zero())?;
    Some(if since < APPEAR {
        // Fast at first, then it settles.
        (1.0 - (1.0 - part(since)).powi(3), frame)
    } else if !moves {
        (1.0, left)
    } else if left > APPEAR {
        (1.0, (left - APPEAR).max(frame))
    } else {
        (part(left), frame)
    })
}

/// Draws the card as it should look now and asks to be called again.
fn step(hwnd: HWND) {
    let next = SHOWN.with_borrow(|shown| {
        let shown = shown.as_ref()?;
        let now = Instant::now();
        let left = shown.until.checked_duration_since(now);
        let (visible, next) = phase(now - shown.since, left, moves())?;
        let at = POINT {
            x: shown.at.x,
            y: shown.at.y + (shown.slide * (1.0 - visible)).round() as i32,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            SourceConstantAlpha: (visible * 255.0) as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
            ..Default::default()
        };
        // SAFETY: the picture is as big as its size says and lives through the call.
        let drawn = unsafe {
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&at),
                Some(&shown.size),
                Some(shown.picture.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        };
        if let Err(e) = drawn {
            tracing::warn!(error = %e, "the message was not drawn");
        }
        Some(next)
    });
    // SAFETY: the window belongs to this thread.
    unsafe {
        if let Some(next) = next {
            SetTimer(Some(hwnd), TIMER, next.as_millis().max(1) as u32, None);
        } else {
            let _ = KillTimer(Some(hwnd), TIMER);
            let _ = ShowWindow(hwnd, SW_HIDE);
            SHOWN.set(None);
        }
    }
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
        WM_TIMER => step(hwnd),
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

    #[test]
    fn a_card_comes_rests_and_goes() {
        let ms = Duration::from_millis;
        let at = |since, left| phase(ms(since), Some(ms(left)), true);
        assert_eq!(at(0, 3000).unwrap().0, 0.0);
        let half = at(110, 2890).unwrap();
        assert!(half.0 > 0.5 && half.0 < 1.0 && half.1 < ms(20));
        // It rests in one step, so the game is left alone.
        assert_eq!(at(220, 2780), Some((1.0, ms(2560))));
        assert!((at(2890, 110).unwrap().0 - 0.5).abs() < 0.01);
        assert_eq!(at(3000, 0), None);
        assert_eq!(phase(ms(3001), None, true), None);
        assert_eq!(phase(ms(220), Some(ms(100)), false), Some((1.0, ms(100))));
    }
}
