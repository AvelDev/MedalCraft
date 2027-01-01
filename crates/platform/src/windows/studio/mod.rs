//! Pictures that need work before they are recorded: several mixed into one, and those of a
//! monitor in HDR. FFmpeg would do it on the processor, after copying every picture there. Here
//! the graphics card does it, and only the finished ones go through the main memory.
mod mixer;
mod shutter;

use super::{displays, qpc_100ns};
use crate::screens::SystemScreens;
use ::windows::{
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::ID3D11Texture2D,
            Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Dxgi::IDXGIDevice,
            Gdi::{ClientToScreen, HMONITOR, MONITOR_DEFAULTTONEAREST, MonitorFromWindow},
        },
        System::{
            Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
            WinRT::{
                Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
                Graphics::Capture::IGraphicsCaptureItemInterop,
            },
        },
        UI::WindowsAndMessaging::{GetClientRect, IsIconic},
    },
    core::{IInspectable, Interface, factory},
};
use medalcraft_core::{
    Error, Result,
    config::Region,
    video::{
        CaptureTarget, Light, Picture, Pictures, PixelFormat, Screens, Studio, Treatment,
        picture_size,
    },
};
use mixer::{Card, Mixer, Part, failed};
use shutter::{Shutter, Step};
use std::{
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// Windows tells about a picture a moment after it was shown, in 100 ns.
const LATE: i64 = 40_000;
/// How long the first picture may take.
const START: Duration = Duration::from_secs(8);
/// Pictures that Windows may make before they are taken.
const POOL: i32 = 4;

pub struct WindowsStudio;

enum Seen {
    Monitor(u64, Option<Region>),
    Window(u64),
}

/// `None` for what is not taken from a screen here.
fn seen(target: &CaptureTarget) -> Option<Seen> {
    match target {
        CaptureTarget::Monitor { handle, part, .. } => Some(Seen::Monitor(*handle, *part)),
        CaptureTarget::Display(index) => {
            let index: u32 = index.parse().ok()?;
            let mut all = displays::list().into_iter();
            let handle = all.find(|d| d.index == index)?.handle;
            Some(Seen::Monitor(handle, None))
        }
        CaptureTarget::Window(selector) => {
            let Some(id) = selector.strip_prefix("id:") else {
                return SystemScreens
                    .window_of(selector)
                    .map(|w| Seen::Window(w.handle));
            };
            let id = id.split(':').next()?;
            let hex = id.strip_prefix("0x").map(|h| u64::from_str_radix(h, 16));
            Some(Seen::Window(hex.unwrap_or_else(|| id.parse()).ok()?))
        }
        _ => None,
    }
}

fn window(handle: u64) -> HWND {
    HWND(handle as usize as *mut _)
}

impl Seen {
    fn monitor(&self) -> u64 {
        match self {
            Self::Monitor(handle, _) => *handle,
            // SAFETY: a handle of a window that is gone gives the nearest monitor.
            Self::Window(w) => unsafe {
                MonitorFromWindow(window(*w), MONITOR_DEFAULTTONEAREST).0 as usize as u64
            },
        }
    }

    /// What is recorded of a picture of this size.
    fn part(&self, (width, height): (u32, u32)) -> Part {
        let whole = (0, 0, width, height);
        match self {
            Self::Monitor(_, None) => whole,
            Self::Monitor(_, Some(r)) => {
                let (x, y) = (r.x.min(width - 1), r.y.min(height - 1));
                (x, y, r.width.min(width - x), r.height.min(height - y))
            }
            Self::Window(w) => inside(window(*w), (width, height)).unwrap_or(whole),
        }
    }
}

/// The window without its title and borders, in the pixels of its picture.
fn inside(window: HWND, (width, height): (u32, u32)) -> Option<Part> {
    let (mut frame, mut client, mut corner) = (RECT::default(), RECT::default(), POINT::default());
    // SAFETY: the pointers are to live variables, and the size is that of `frame`.
    unsafe {
        if IsIconic(window).as_bool() {
            return None;
        }
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            std::ptr::from_mut(&mut frame).cast(),
            size_of::<RECT>() as u32,
        )
        .ok()?;
        GetClientRect(window, &mut client).ok()?;
        if !ClientToScreen(window, &mut corner).as_bool() {
            return None;
        }
    }
    let left = u32::try_from(corner.x - frame.left).unwrap_or(0);
    let top = u32::try_from(corner.y - frame.top).unwrap_or(0);
    let own = |length: i32, from: u32, all: u32| {
        let length = u32::try_from(length).ok()?;
        Some(length.min(all.checked_sub(from)?)).filter(|l| *l > 1)
    };
    let (w, h) = (
        own(client.right, left, width)?,
        own(client.bottom, top, height)?,
    );
    Some((left, top, w, h))
}

/// A picture with the part to take, and when it was shown.
struct Frame {
    texture: ID3D11Texture2D,
    part: Part,
    /// By the performance counter, in 100 ns.
    shown: i64,
}

/// Where the pictures come from.
trait Frames {
    /// Nothing new after `patience`: `None`. An error: there will be no more.
    fn next(&mut self, patience: Duration) -> Result<Option<Frame>>;
}

/// Windows Graphics Capture.
struct Screen {
    seen: Seen,
    device: IDirect3DDevice,
    format: DirectXPixelFormat,
    size: SizeInt32,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    news: mpsc::Receiver<()>,
    closed: Arc<AtomicBool>,
}

impl Screen {
    fn new(card: &Card, seen: Seen, hdr: bool, cursor: bool, often: Duration) -> Result<Self> {
        let failed = failed("capture of the screen");
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>();
        // SAFETY: both handles may be old: the calls fail then.
        let item: GraphicsCaptureItem = unsafe {
            match &seen {
                Seen::Monitor(handle, _) => {
                    let monitor = HMONITOR(*handle as usize as *mut _);
                    interop.and_then(|i| i.CreateForMonitor(monitor))
                }
                Seen::Window(w) => interop.and_then(|i| i.CreateForWindow(window(*w))),
            }
        }
        .map_err(&failed)?;
        let dxgi = card.device.cast::<IDXGIDevice>().map_err(&failed)?;
        // SAFETY: the device is live.
        let device = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }
            .and_then(|d: IInspectable| d.cast::<IDirect3DDevice>())
            .map_err(&failed)?;
        let format = if hdr {
            DirectXPixelFormat::R16G16B16A16Float
        } else {
            DirectXPixelFormat::B8G8R8A8UIntNormalized
        };
        let (tell, news) = mpsc::sync_channel(1);
        let closed = Arc::new(AtomicBool::new(false));
        let ended = Arc::clone(&closed);
        let open = || {
            let size = item.Size()?;
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, format, POOL, size)?;
            let arrived =
                TypedEventHandler::new(move |_, _: ::windows::core::Ref<IInspectable>| {
                    let _ = tell.try_send(());
                    Ok(())
                });
            pool.FrameArrived(&arrived)?;
            let gone = TypedEventHandler::new(move |_, _: ::windows::core::Ref<IInspectable>| {
                ended.store(true, Ordering::Relaxed);
                Ok(())
            });
            item.Closed(&gone)?;
            let session = pool.CreateCaptureSession(&item)?;
            let _ = session.SetIsCursorCaptureEnabled(cursor);
            // Older systems do not know these: a border, or 60 pictures in a second.
            let _ = session.SetIsBorderRequired(false);
            let _ = session.SetMinUpdateInterval(often.into());
            session.StartCapture()?;
            Ok::<_, ::windows::core::Error>((size, pool, session))
        };
        let (size, pool, session) = open().map_err(&failed)?;
        Ok(Self {
            seen,
            device,
            format,
            size,
            pool,
            session,
            news,
            closed,
        })
    }
}

impl Frames for Screen {
    fn next(&mut self, patience: Duration) -> Result<Option<Frame>> {
        if self.closed.load(Ordering::Relaxed) {
            return Err(Error::backend("the window is gone"));
        }
        let frame = match self.pool.TryGetNextFrame() {
            Ok(frame) => frame,
            Err(_) => {
                let _ = self.news.recv_timeout(patience);
                match self.pool.TryGetNextFrame() {
                    Ok(frame) => frame,
                    Err(_) => return Ok(None),
                }
            }
        };
        let read = || {
            let size = frame.ContentSize()?;
            let surface = frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?;
            // SAFETY: the surface is live.
            let texture: ID3D11Texture2D = unsafe { surface.GetInterface()? };
            Ok::<_, ::windows::core::Error>((size, texture, frame.SystemRelativeTime()?.Duration))
        };
        let (size, texture, shown) = read().map_err(failed("a picture of the screen"))?;
        if (size.Width, size.Height) != (self.size.Width, self.size.Height)
            && size.Width > 0
            && size.Height > 0
        {
            // This picture has a wrong size: the next one is right.
            drop(texture);
            let _ = frame.Close();
            self.size = size;
            self.pool
                .Recreate(&self.device, self.format, POOL, size)
                .map_err(failed("another size of the screen"))?;
            return Ok(None);
        }
        let size = (size.Width.max(1) as u32, size.Height.max(1) as u32);
        Ok(Some(Frame {
            texture,
            part: self.seen.part(size),
            shown,
        }))
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

/// The last finished picture.
#[derive(Default)]
struct Shelf {
    last: Mutex<(Option<Picture>, Option<String>)>,
    news: Condvar,
    stop: AtomicBool,
}

struct Taken(Arc<Shelf>);

impl Pictures for Taken {
    fn next(&self, after: u64, patience: Duration) -> Result<Option<Picture>> {
        let end = Instant::now() + patience;
        let broken = || Error::backend("the studio broke");
        let mut last = self.0.last.lock().map_err(|_| broken())?;
        loop {
            if let Some(why) = &last.1 {
                return Err(Error::backend(why.clone()));
            }
            if let Some(p) = last.0.as_ref().filter(|p| p.number > after) {
                return Ok(Some(p.clone()));
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            last = self
                .0
                .news
                .wait_timeout(last, left)
                .map_err(|_| broken())?
                .0;
        }
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        self.0.stop.store(true, Ordering::Relaxed);
    }
}

impl Shelf {
    fn put(&self, picture: Picture) {
        if let Ok(mut last) = self.last.lock() {
            last.0 = Some(picture);
        }
        self.news.notify_all();
    }

    fn end(&self, why: String) {
        if let Ok(mut last) = self.last.lock() {
            last.1 = Some(why);
        }
        self.news.notify_all();
    }
}

/// Memory of pictures that nobody reads any more is used again.
#[derive(Default)]
struct Paper(Vec<Arc<Vec<u8>>>);

impl Paper {
    fn sheet(&mut self, bytes: usize) -> Arc<Vec<u8>> {
        let free = self.0.iter().position(|a| Arc::strong_count(a) == 1);
        match free {
            Some(i) => self.0.swap_remove(i),
            None => Arc::new(vec![0; bytes]),
        }
    }

    fn keep(&mut self, sheet: Arc<Vec<u8>>) {
        if self.0.len() < 8 {
            self.0.push(sheet);
        }
    }
}

struct Look {
    size: (u32, u32),
    format: PixelFormat,
    fps: u32,
    open: f64,
    white: f32,
}

/// Takes pictures until nobody wants them. `now` is the performance counter.
fn work(card: Card, frames: &mut dyn Frames, look: &Look, shelf: &Shelf) -> Result<()> {
    let mut mixer = Mixer::new(card, look.size, look.format, look.white)?;
    let begun = Instant::now();
    let first = loop {
        match frames.next(Duration::from_millis(50))? {
            Some(frame) => break frame,
            None if shelf.stop.load(Ordering::Relaxed) => return Ok(()),
            None if begun.elapsed() > START => return Err(Error::backend("no picture to take")),
            None => {}
        }
    };
    let now = || qpc_100ns().map_or(first.shown, |t| t as i64);
    // A screen that stands still may have shown it long ago.
    let mut shutter = Shutter::new(look.fps, look.open, now());
    mixer.show(&first.texture, first.part)?;
    // The first one at once: FFmpeg needs a picture to begin with.
    mixer.add(1.0);
    mixer.done(true);
    let mut paper = Paper::default();
    let mut number = 0;
    while !shelf.stop.load(Ordering::Relaxed) {
        let sheet = mixer.is_waiting().then(|| paper.sheet(mixer.bytes()));
        if let Some(mut sheet) = sheet {
            let ready = match Arc::get_mut(&mut sheet) {
                Some(data) => mixer.take(data)?,
                None => false,
            };
            if ready {
                number += 1;
                shelf.put(Picture {
                    number,
                    width: look.size.0,
                    height: look.size.1,
                    format: look.format,
                    data: Arc::clone(&sheet),
                });
            }
            paper.keep(sheet);
        }
        let end = shutter.next() + LATE;
        let left = Duration::from_nanos((end - now()).max(0) as u64 * 100);
        let patience = match mixer.is_waiting() {
            true => left.min(Duration::from_millis(1)),
            false => left.min(Duration::from_millis(100)),
        };
        let frame = frames.next(patience)?;
        let mut act = |step| match step {
            Step::Add(weight) => mixer.add(weight),
            Step::Done => mixer.done(true),
            Step::Same => mixer.done(false),
        };
        if let Some(frame) = frame {
            shutter.advance(frame.shown.min(now()), &mut act);
            shutter.changed();
            mixer.show(&frame.texture, frame.part)?;
        } else if now() >= end {
            shutter.advance(end - LATE, &mut act);
        }
    }
    Ok(())
}

impl Studio for WindowsStudio {
    fn light(&self, target: &CaptureTarget) -> Option<Light> {
        let monitor = seen(target)?.monitor();
        displays::hdr()
            .into_iter()
            .find(|h| h.monitor == monitor)
            .map(|h| h.light)
    }

    fn open(&self, t: &Treatment) -> Result<Arc<dyn Pictures>> {
        let seen = seen(&t.target).ok_or_else(|| Error::NotFound("the source".into()))?;
        let monitor = seen.monitor();
        let hdr = displays::hdr().into_iter().find(|h| h.monitor == monitor);
        let shelf = Arc::new(Shelf::default());
        let taken = Arc::new(Taken(Arc::clone(&shelf)));
        let t = t.clone();
        let (tell, started) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("studio".into())
            .spawn(move || {
                // SAFETY: paired with the call at the end of this thread, after everything of
                // Windows is gone.
                let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                if let Err(e) = run(&t, seen, hdr, &shelf, &tell) {
                    let _ = tell.try_send(Err(Error::backend(e.to_string())));
                    shelf.end(e.to_string());
                }
                if initialized.is_ok() {
                    // SAFETY: see above.
                    unsafe { CoUninitialize() };
                }
            })
            .map_err(|e| Error::backend(format!("spawn the studio: {e}")))?;
        match started.recv_timeout(START) {
            Ok(result) => result.map(|()| taken as Arc<dyn Pictures>),
            Err(_) => Err(Error::backend("the graphics card does not answer")),
        }
    }
}

fn run(
    t: &Treatment,
    seen: Seen,
    hdr: Option<displays::Hdr>,
    shelf: &Shelf,
    tell: &mpsc::SyncSender<Result<()>>,
) -> Result<()> {
    let card = Card::new(D3D_DRIVER_TYPE_HARDWARE)?;
    let often = match t.blend.is_on() {
        true => Duration::from_millis(1),
        false => Duration::from_secs_f64(0.9 / f64::from(t.fps.max(1))),
    };
    let mut screen = Screen::new(&card, seen, hdr.is_some(), t.cursor, often)?;
    let (width, height) = (
        screen.size.Width.max(2) as u32,
        screen.size.Height.max(2) as u32,
    );
    let part = screen.seen.part((width, height));
    let look = Look {
        size: picture_size((part.2, part.3), t.bound),
        format: t.format,
        fps: t.fps,
        open: t.blend.shutter(),
        white: hdr.map_or(80.0, |h| h.white),
    };
    let _ = tell.try_send(Ok(()));
    work(card, &mut screen, &look, shelf)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two pictures in turns, as from a game.
    struct Game {
        pictures: [ID3D11Texture2D; 2],
        size: (u32, u32),
        fps: i64,
        begun: i64,
        shown: i64,
    }

    impl Game {
        fn new(card: &Card, size: (u32, u32), fps: i64) -> Self {
            let picture = |v| mixer::tests::plain(card, size, [v, v, v, 255]);
            Self {
                pictures: [picture(0), picture(255)],
                size,
                fps,
                begun: qpc_100ns().unwrap() as i64,
                shown: 0,
            }
        }
    }

    impl Frames for Game {
        fn next(&mut self, patience: Duration) -> Result<Option<Frame>> {
            let at = self.begun + self.shown * 10_000_000 / self.fps;
            let early = (at - qpc_100ns().unwrap() as i64).max(0) as u64;
            let early = Duration::from_nanos(early * 100);
            std::thread::sleep(early.min(patience));
            if early > patience {
                return Ok(None);
            }
            self.shown += 1;
            Ok(Some(Frame {
                texture: self.pictures[(self.shown % 2) as usize].clone(),
                part: (0, 0, self.size.0, self.size.1),
                shown: at,
            }))
        }
    }

    /// Runs the whole studio with a game that is not there. Returns the pictures as long as
    /// `seconds` and the time of the processor that they took.
    fn record(
        card: Card,
        size: (u32, u32),
        look: Look,
        game_fps: i64,
        seconds: f64,
    ) -> Vec<Picture> {
        let shelf = Arc::new(Shelf::default());
        let taken = Taken(Arc::clone(&shelf));
        let worker = std::thread::spawn(move || {
            let mut game = Game::new(&card, size, game_fps);
            work(card, &mut game, &look, &shelf)
        });
        let mut all: Vec<Picture> = Vec::new();
        let mut begun = None;
        while begun.is_none_or(|b: Instant| b.elapsed().as_secs_f64() < seconds) {
            let after = all.last().map_or(0, |p| p.number);
            if let Some(p) = taken.next(after, Duration::from_secs(5)).unwrap() {
                begun.get_or_insert_with(Instant::now);
                let data = Arc::new(p.data[..64].to_vec());
                all.push(Picture { data, ..p });
            }
        }
        drop(taken);
        worker.join().unwrap().unwrap();
        all
    }

    #[test]
    fn a_fast_game_becomes_smooth() {
        use ::windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
        let look = |open| Look {
            size: (64, 64),
            format: PixelFormat::Nv12,
            fps: 30,
            open,
            white: 80.0,
        };
        let card = || Card::new(D3D_DRIVER_TYPE_WARP).unwrap();
        // 120 black and white pictures: every one of the 30 is made of four.
        let all = record(card(), (64, 64), look(1.0), 120, 1.5);
        assert!((38..=50).contains(&all.len()), "{}", all.len());
        let grey = |p: &&Picture| p.data[0] > 140 && p.data[0] < 215;
        let good = all.iter().filter(grey).count();
        assert!(good * 10 > all.len() * 7, "{good} of {}", all.len());
        assert!(all.windows(2).all(|p| p[0].number < p[1].number));
        // Without mixing there is no grey.
        let all = record(card(), (64, 64), look(0.0), 120, 0.7);
        assert!(all.iter().all(|p| p.data[0] == 16 || p.data[0] == 235));
    }

    #[test]
    fn a_target_that_is_not_there_is_refused() {
        let treatment = |target| Treatment {
            target,
            bound: (0, 0),
            fps: 60,
            cursor: false,
            blend: medalcraft_core::config::Blend::Strong,
            format: PixelFormat::Nv12,
        };
        for target in [
            CaptureTarget::TestPattern,
            CaptureTarget::Display("77".into()),
            CaptureTarget::Window("id:1:640x480".into()),
            CaptureTarget::Window("no-such-program-7.exe".into()),
        ] {
            assert!(WindowsStudio.open(&treatment(target.clone())).is_err());
            assert!(WindowsStudio.light(&target).is_none_or(|l| l.peak > 0.0));
        }
    }

    /// What mixing costs, with a synthetic game on the real card.
    #[test]
    #[ignore = "loads the graphics card for some seconds"]
    fn cost() {
        use ::windows::Win32::{
            Foundation::FILETIME,
            System::Threading::{GetCurrentProcess, GetProcessTimes},
        };
        let used = || {
            let mut t = [FILETIME::default(); 4];
            let [a, b, c, d] = &mut t;
            // SAFETY: the pointers are to live variables.
            unsafe { GetProcessTimes(GetCurrentProcess(), a, b, c, d) }.unwrap();
            let time = |f: FILETIME| u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime);
            (time(t[2]) + time(t[3])) as f64 / 1e7
        };
        for (size, fps, game, open) in [
            ((1920, 1080), 60, 60, 0.0),
            ((1920, 1080), 60, 240, 1.0),
            ((2560, 1440), 60, 240, 1.0),
            ((3840, 2160), 60, 240, 1.0),
            ((2560, 1440), 120, 480, 1.0),
        ] {
            let card = Card::new(D3D_DRIVER_TYPE_HARDWARE).unwrap();
            let look = Look {
                size,
                format: PixelFormat::Nv12,
                fps,
                open,
                white: 80.0,
            };
            let (begun, before) = (Instant::now(), used());
            let all = record(card, size, look, game, 5.0);
            let seconds = begun.elapsed().as_secs_f64();
            println!(
                "{size:?} {game} -> {fps} open {open}: {:.1} fps, {:.2} of a core",
                all.len() as f64 / 5.0,
                (used() - before) / seconds
            );
        }
    }
}
