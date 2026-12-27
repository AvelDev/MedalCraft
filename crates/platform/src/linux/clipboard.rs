//! The clipboard under Wayland as an ordinary application has it: the selection belongs to our
//! window that has the keyboard. The other way, which needs no window, is closed in Flatpak.
//! Files are also given through the portal, because another sandbox does not see their paths.
//! Files that are dragged out of the window go the same way.
use ashpd::documents::file_transfer::{AddFilesOptions, FileTransfer, StartTransferOptions};
use std::{
    ffi::c_void,
    io::Write,
    os::{fd::OwnedFd, unix::ffi::OsStrExt},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
    backend::{Backend, ObjectId},
    delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_callback::WlCallback,
        wl_data_device::{self, WlDataDevice},
        wl_data_device_manager::{DndAction, WlDataDeviceManager},
        wl_data_offer::WlDataOffer,
        wl_data_source::{self, WlDataSource},
        wl_keyboard::{self, WlKeyboard},
        wl_pointer::{self, ButtonState, WlPointer},
        wl_registry::{self, WlRegistry},
        wl_seat::{self, WlSeat},
        wl_surface::WlSurface,
    },
};

/// The left button, as Linux numbers them.
const LEFT: u32 = 0x110;

const PORTAL: &str = "application/vnd.portal.filetransfer";

pub enum Content {
    Text(String),
    Png(Vec<u8>),
    Files(Vec<PathBuf>),
}

impl Content {
    fn kinds(&self) -> &'static [&'static str] {
        match self {
            Self::Text(_) => &["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"],
            Self::Png(_) => &["image/png"],
            Self::Files(_) => &[PORTAL, "text/uri-list", "x-special/gnome-copied-files"],
        }
    }

    /// Everything but the portal, which has to be asked first.
    fn data(&self, kind: &str) -> Vec<u8> {
        match self {
            Self::Text(text) => text.clone().into_bytes(),
            Self::Png(data) => data.clone(),
            Self::Files(files) => {
                let uris = files.iter().map(|f| uri(f));
                match kind {
                    "text/uri-list" => uris.map(|u| u + "\r\n").collect::<String>(),
                    _ => uris.fold("copy".to_owned(), |all, u| all + "\n" + &u),
                }
                .into_bytes()
            }
        }
    }
}

fn uri(path: &Path) -> String {
    let mut uri = "file://".to_owned();
    for b in path.as_os_str().as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'.' | b'_' | b'~' => {
                uri.push(char::from(*b));
            }
            b => uri.push_str(&format!("%{b:02X}")),
        }
    }
    uri
}

/// What was copied, with the transfer of the portal that is open for it.
struct Copied {
    content: Content,
    transfer: Mutex<Option<Transfer>>,
}

/// The portal forgets the files when the connection ends.
struct Transfer {
    key: String,
    _runtime: tokio::runtime::Runtime,
    _portal: FileTransfer,
}

impl Transfer {
    fn new(files: &[PathBuf]) -> Result<Self, Box<dyn std::error::Error>> {
        let files = files.iter().map(std::fs::File::open);
        let files = files.collect::<Result<Vec<_>, _>>()?;
        // One thread that goes on: the connection has to answer in the meantime.
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()?;
        let (key, portal) = runtime.block_on(async {
            let bus = ashpd::zbus::Connection::session().await?;
            let portal = FileTransfer::with_connection(bus).await?;
            let options = StartTransferOptions::default()
                .set_writable(false)
                .set_auto_stop(false);
            let key = portal.start_transfer(options).await?;
            let options = AddFilesOptions::default();
            portal.add_files(&key, &files, options).await?;
            Ok::<_, ashpd::Error>((key, portal))
        })?;
        Ok(Self {
            key,
            _runtime: runtime,
            _portal: portal,
        })
    }
}

impl Copied {
    fn give(&self, kind: &str, to: OwnedFd) {
        let data = match (&self.content, kind) {
            (Content::Files(files), PORTAL) => {
                let mut open = self.transfer.lock().unwrap_or_else(PoisonError::into_inner);
                if open.is_none() {
                    match Transfer::new(files) {
                        Ok(transfer) => *open = Some(transfer),
                        Err(e) => tracing::warn!(error = %e, "files not given to the portal"),
                    }
                }
                let key = open.as_ref().map(|t| t.key.clone().into_bytes());
                key.unwrap_or_default()
            }
            (content, kind) => content.data(kind),
        };
        // The reader may have changed its mind.
        let _ = std::fs::File::from(to).write_all(&data);
    }
}

struct State {
    /// Number of the event that gave the keyboard to our window or of the last key.
    serial: Arc<Mutex<Option<u32>>>,
    /// The press of the left button that has not ended.
    press: Arc<Mutex<Option<u32>>>,
    keyboard: Option<WlKeyboard>,
    pointer: Option<WlPointer>,
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(
        state: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(has),
        } = event
        {
            if has.contains(wl_seat::Capability::Keyboard) && state.keyboard.is_none() {
                state.keyboard = Some(seat.get_keyboard(queue, ()));
            }
            if has.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                state.pointer = Some(seat.get_pointer(queue, ()));
            }
        }
    }
}

impl Dispatch<WlKeyboard, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let mut known = state.serial.lock().unwrap_or_else(PoisonError::into_inner);
        match event {
            wl_keyboard::Event::Enter { serial, .. } | wl_keyboard::Event::Key { serial, .. } => {
                *known = Some(serial);
            }
            wl_keyboard::Event::Leave { .. } => *known = None,
            _ => {}
        }
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let mut press = state.press.lock().unwrap_or_else(PoisonError::into_inner);
        match event {
            wl_pointer::Event::Button {
                serial,
                button: LEFT,
                state: WEnum::Value(ButtonState::Pressed),
                ..
            } => *press = Some(serial),
            wl_pointer::Event::Button { button: LEFT, .. } | wl_pointer::Event::Leave { .. } => {
                *press = None;
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataSource, Arc<Copied>> for State {
    fn event(
        _: &mut Self,
        source: &WlDataSource,
        event: wl_data_source::Event,
        copied: &Arc<Copied>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { mime_type, fd } => {
                let copied = Arc::clone(copied);
                // A slow reader must not hold back the next one.
                std::thread::spawn(move || copied.give(&mime_type, fd));
            }
            wl_data_source::Event::Cancelled | wl_data_source::Event::DndFinished => {
                source.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    fn event(
        _: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // Nothing is ever pasted here.
        if let wl_data_device::Event::Selection { id: Some(offer) }
        | wl_data_device::Event::Enter {
            id: Some(offer), ..
        } = event
        {
            offer.destroy();
        }
    }

    wayland_client::event_created_child!(State, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ())
    ]);
}

delegate_noop!(State: WlDataDeviceManager);
delegate_noop!(State: ignore WlDataOffer);
delegate_noop!(State: ignore WlCallback);

pub struct Clipboard {
    connection: Connection,
    queue: QueueHandle<State>,
    manager: WlDataDeviceManager,
    device: WlDataDevice,
    serial: Arc<Mutex<Option<u32>>>,
    press: Arc<Mutex<Option<u32>>>,
    leaving: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Clipboard {
    /// # Safety
    /// `display` is the open `wl_display` of our windows and stays open longer than this.
    pub unsafe fn new(display: *mut c_void) -> Result<Self, Box<dyn std::error::Error>> {
        // SAFETY: the caller promises it.
        let backend = unsafe { Backend::from_foreign_display(display.cast()) };
        let connection = Connection::from_backend(backend);
        let (globals, mut events) = registry_queue_init::<State>(&connection)?;
        let queue = events.handle();
        let (serial, press) = (Arc::default(), Arc::default());
        let mut state = State {
            serial: Arc::clone(&serial),
            press: Arc::clone(&press),
            keyboard: None,
            pointer: None,
        };
        let seat: WlSeat = globals.bind(&queue, 1..=5, ())?;
        let manager: WlDataDeviceManager = globals.bind(&queue, 1..=3, ())?;
        let device = manager.get_data_device(&seat, &queue, ());
        // What the seat can do, and then whether our window has the keyboard.
        for _ in 0..2 {
            events.roundtrip(&mut state)?;
        }
        let leaving = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&leaving);
        let thread = std::thread::Builder::new()
            .name("clipboard".into())
            .spawn(move || serve(events, state, &stop))?;
        Ok(Self {
            connection,
            queue,
            manager,
            device,
            serial,
            press,
            leaving,
            thread: Some(thread),
        })
    }

    /// False: no window of ours has the keyboard, and the desktop would not listen.
    pub fn set(&self, content: Content) -> bool {
        let known = *self.serial.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(serial) = known else {
            return false;
        };
        let source = self.source(content);
        self.device.set_selection(Some(&source), serial);
        self.connection.flush().is_ok()
    }

    fn source(&self, content: Content) -> WlDataSource {
        let kinds = content.kinds();
        let copied = Copied {
            content,
            transfer: Mutex::default(),
        };
        let source = self
            .manager
            .create_data_source(&self.queue, Arc::new(copied));
        for kind in kinds {
            source.offer((*kind).into());
        }
        source
    }

    /// Lets the desktop carry the files until the button goes up; only copies can be taken.
    /// False when the button is not down any more.
    ///
    /// # Safety
    /// `surface` is the `wl_surface` of an open window on the display of `new`.
    pub unsafe fn drag(&self, surface: *mut c_void, files: Vec<PathBuf>) -> bool {
        let press = *self.press.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(serial) = press else {
            return false;
        };
        // SAFETY: the caller promises it.
        let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.cast()) };
        let surface = id.map(|id| WlSurface::from_id(&self.connection, id));
        let Ok(Ok(surface)) = surface else {
            return false;
        };
        let source = self.source(Content::Files(files));
        if source.version() >= 3 {
            source.set_actions(DndAction::Copy);
        }
        self.device
            .start_drag(Some(&source), &surface, None, serial);
        self.connection.flush().is_ok()
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        self.leaving.store(true, Ordering::Relaxed);
        // The answer wakes the thread.
        self.connection.display().sync(&self.queue, ());
        let _ = self.connection.flush();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if self.device.version() >= 2 {
            self.device.release();
            let _ = self.connection.flush();
        }
    }
}

fn serve(mut events: EventQueue<State>, mut state: State, leaving: &AtomicBool) {
    while !leaving.load(Ordering::Relaxed) {
        if let Err(e) = events.blocking_dispatch(&mut state) {
            tracing::debug!(error = %e, "the clipboard ends");
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_written_as_the_programs_expect_them() {
        let files = Content::Files(vec!["/games/Mój klip.mp4".into(), "/b/100%.mp4".into()]);
        let text = |kind| String::from_utf8(files.data(kind)).unwrap();
        let (first, second) = ("file:///games/M%C3%B3j%20klip.mp4", "file:///b/100%25.mp4");
        assert_eq!(text("text/uri-list"), format!("{first}\r\n{second}\r\n"));
        assert_eq!(
            text("x-special/gnome-copied-files"),
            format!("copy\n{first}\n{second}")
        );
    }
}
