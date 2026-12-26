//! Pictures of a Wayland screen: the ScreenCast portal asks the user once, PipeWire brings
//! the pictures. The desktop copies them to the main memory; surfaces of the graphics card
//! could not be handed to the FFmpeg process.
use super::secrets::Secrets;
use ashpd::desktop::{
    PersistMode, ResponseError, Session,
    screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType},
};
use async_trait::async_trait;
use futures_util::StreamExt;
use medalcraft_core::{
    Error, Result,
    video::{Picture, Pictures, PixelFormat, ScreenAccess, ScreenPermit, ScreenRequest, Sharing},
};
use pipewire::{
    self as pw,
    properties::properties,
    spa::{
        buffer::{ChunkFlags, DataType, meta::MetaVideoCrop},
        param::{
            ParamType,
            format::{FormatProperties, MediaSubtype, MediaType},
            format_utils::parse_format,
            video::{VideoFormat, VideoInfoRaw},
        },
        pod::{Object, Pod, Property, Value, object, property},
        utils::{Direction, Fraction, Rectangle, SpaTypes},
    },
    stream::{StreamFlags, StreamState},
};
use std::{
    os::fd::OwnedFd,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak},
    time::Duration,
};

/// Members of the parameter objects, from `spa/param/buffers.h`.
const BUFFERS_DATA_TYPE: u32 = pw::spa::sys::SPA_PARAM_BUFFERS_dataType;
const META_TYPE: u32 = pw::spa::sys::SPA_PARAM_META_type;
const META_SIZE: u32 = pw::spa::sys::SPA_PARAM_META_size;

#[derive(Default)]
struct Newest {
    picture: Option<Picture>,
    ended: bool,
}

/// Holds only the newest picture, so a slow reader gets no backlog.
#[derive(Default)]
struct Slot {
    newest: Mutex<Newest>,
    changed: Condvar,
}

impl Slot {
    fn lock(&self) -> MutexGuard<'_, Newest> {
        self.newest.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn end(&self) {
        self.lock().ended = true;
        self.changed.notify_all();
    }

    fn next(&self, after: u64, patience: Duration) -> Result<Option<Picture>> {
        let newer = |p: &Picture| p.number > after;
        let (newest, _) = self
            .changed
            .wait_timeout_while(self.lock(), patience, |n| {
                !n.ended && !n.picture.as_ref().is_some_and(newer)
            })
            .unwrap_or_else(PoisonError::into_inner);
        if newest.ended {
            return Err(Error::backend("the desktop ended the sharing"));
        }
        Ok(newest.picture.clone().filter(newer))
    }
}

/// Closing the session also closes a question that is still open.
struct Open {
    session: Arc<Session<Screencast>>,
    watch: tokio::task::AbortHandle,
}

impl Open {
    /// `slot` ends when the desktop closes the session.
    async fn new(session: Session<Screencast>, slot: Arc<Slot>) -> Self {
        let session = Arc::new(session);
        let watched = Arc::clone(&session);
        let (ready, listening) = tokio::sync::oneshot::channel();
        let watch = tokio::spawn(async move {
            let Ok(closed) = watched.receive_closed().await else {
                return;
            };
            let _ = ready.send(());
            let mut closed = std::pin::pin!(closed);
            closed.next().await;
            tracing::info!("the desktop closed the screen session");
            slot.end();
        });
        let open = Self {
            session,
            watch: watch.abort_handle(),
        };
        let _ = listening.await;
        open
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.watch.abort();
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let session = Arc::clone(&self.session);
        runtime.spawn(async move {
            if let Err(e) = session.close().await {
                tracing::debug!(error = %e, "the screen session was already closed");
            }
        });
    }
}

/// A granted permission. The pictures flow until the last owner lets go of it.
struct Live {
    slot: Arc<Slot>,
    stop: pw::channel::Sender<()>,
    _session: Open,
}

impl ScreenPermit for Live {
    fn is_alive(&self) -> bool {
        !self.slot.lock().ended
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.slot.end();
        let _ = self.stop.send(());
    }
}

const OTHER_MONITOR: &str = "another monitor was chosen";

pub struct ScreenPortal {
    secrets: Secrets,
    live: Mutex<Option<(ScreenRequest, Weak<Live>)>>,
    /// One question at a time.
    asking: tokio::sync::Mutex<()>,
    /// For the second picture, which has consents of its own.
    second: Option<Second>,
}

#[derive(Default)]
struct Second {
    /// Corner of the monitor that is shared now.
    place: Mutex<Option<(i32, i32)>>,
}

impl ScreenPortal {
    pub fn new(profile: Option<&str>) -> Self {
        Self {
            secrets: Secrets::new(profile),
            live: Mutex::default(),
            asking: tokio::sync::Mutex::default(),
            second: None,
        }
    }

    pub fn for_second(profile: Option<&str>) -> Self {
        Self {
            second: Some(Second::default()),
            ..Self::new(profile)
        }
    }

    /// Like `ask`, but only the monitor with this corner will do. The desktop shows its own
    /// list, and nobody can tell it which one is wanted.
    pub async fn share(
        &self,
        request: ScreenRequest,
        place: Option<(i32, i32)>,
    ) -> Result<Arc<dyn ScreenPermit>> {
        let _one = self.asking.lock().await;
        let shown = || {
            let second = self.second.as_ref()?;
            *second.place.lock().unwrap_or_else(PoisonError::into_inner)
        };
        if let Some((known, live)) = self.current()
            && (known, shown()) == (request, place)
            && live.is_alive()
        {
            return Ok(live);
        }
        let live = self.open(request, place).await?;
        if let Some(second) = &self.second {
            *second.place.lock().unwrap_or_else(PoisonError::into_inner) = place;
        }
        *self.live.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((request, Arc::downgrade(&live)));
        Ok(live)
    }

    fn current(&self) -> Option<(ScreenRequest, Arc<Live>)> {
        let live = self.live.lock().unwrap_or_else(PoisonError::into_inner);
        let (request, live) = live.as_ref()?;
        Some((*request, live.upgrade()?))
    }

    async fn open(&self, request: ScreenRequest, place: Option<(i32, i32)>) -> Result<Arc<Live>> {
        match self.open_once(request, place).await {
            // The consent was for a monitor chosen before; the desktop asks about this one.
            Err(Error::InvalidState(OTHER_MONITOR)) => {}
            other => return other,
        }
        match self.open_once(request, place).await {
            Err(Error::InvalidState(OTHER_MONITOR)) => {
                Err(Error::PermissionDenied(OTHER_MONITOR.into()))
            }
            other => other,
        }
    }

    async fn open_once(
        &self,
        request: ScreenRequest,
        place: Option<(i32, i32)>,
    ) -> Result<Arc<Live>> {
        super::register().await;
        let portal = Screencast::new().await.map_err(no_portal)?;
        let kind = if request.window {
            SourceType::WINDOW
        } else {
            SourceType::MONITOR
        };
        let kinds = portal.available_source_types().await.map_err(no_portal)?;
        if !kinds.contains(kind) {
            return Err(Error::unsupported(
                "this desktop does not share such a source",
            ));
        }
        let cursor = if request.cursor {
            CursorMode::EMBEDDED
        } else {
            CursorMode::HIDDEN
        };
        let cursors = portal.available_cursor_modes().await.unwrap_or_default();
        let once = request.sharing != Sharing::Usual;
        let key = match self.second {
            Some(_) => super::secrets::second_key(request.window),
            None => super::secrets::screen_key(request.window, once),
        };
        // Without a token the desktop shows its window again.
        let token = match request.sharing {
            Sharing::Anew => None,
            _ => self.secrets.get(key).await,
        };
        let session = portal
            .create_session(Default::default())
            .await
            .map_err(failed)?;
        let slot = Arc::new(Slot::default());
        let session = Open::new(session, Arc::clone(&slot)).await;
        let handle = &*session.session;
        let mut options = SelectSourcesOptions::default()
            .set_sources(kind)
            .set_multiple(false)
            .set_cursor_mode(cursors.contains(cursor).then_some(cursor));
        if portal.version() >= 4 {
            options = options
                .set_persist_mode(PersistMode::ExplicitlyRevoked)
                .set_restore_token(token.as_deref());
        }
        portal
            .select_sources(handle, options)
            .await
            .and_then(|r| r.response())
            .map_err(failed)?;
        let given = portal
            .start(handle, None, Default::default())
            .await
            .and_then(|r| r.response())
            .map_err(failed)?;
        let stream = given
            .streams()
            .first()
            .ok_or_else(|| Error::PermissionDenied("no source was chosen".into()))?;
        if let (Some(wanted), Some(chosen)) = (place, stream.position())
            && wanted != chosen
        {
            self.secrets.remove(key);
            // Without a consent from before the user has chosen it just now.
            return Err(match token {
                Some(_) => Error::InvalidState(OTHER_MONITOR),
                None => Error::PermissionDenied(OTHER_MONITOR.into()),
            });
        }
        // A token works once; the answer brings the next one.
        match given.restore_token() {
            Some(new) => self.secrets.set(key, new.to_owned()),
            None if token.is_some() => self.secrets.remove(key),
            None => {}
        }
        let node = stream.pipe_wire_node_id();
        let remote = portal
            .open_pipe_wire_remote(handle, Default::default())
            .await
            .map_err(failed)?;
        let (stop, stopped) = pw::channel::channel();
        let fps = request.fps;
        let pictures = Arc::clone(&slot);
        std::thread::Builder::new()
            .name("screen".into())
            .spawn(move || {
                if let Err(e) = receive(remote, node, fps, &pictures, stopped) {
                    tracing::warn!(error = %e, "no pictures from PipeWire");
                }
                pictures.end();
            })?;
        tracing::info!(window = request.window, "the screen is shared");
        Ok(Arc::new(Live {
            slot,
            stop,
            _session: session,
        }))
    }
}

fn no_portal(e: ashpd::Error) -> Error {
    tracing::warn!(error = %e, "no ScreenCast portal");
    Error::unsupported("this desktop has no screen sharing portal")
}

fn failed(e: ashpd::Error) -> Error {
    match e {
        ashpd::Error::Response(ResponseError::Cancelled | ResponseError::Other) => {
            Error::PermissionDenied("the screen was not shared".into())
        }
        e => Error::backend(format!("ScreenCast portal: {e}")),
    }
}

#[async_trait]
impl ScreenAccess for ScreenPortal {
    async fn ask(&self, request: ScreenRequest) -> Result<Arc<dyn ScreenPermit>> {
        let _one = self.asking.lock().await;
        if let Some((known, live)) = self.current()
            && known == request
            && live.is_alive()
        {
            return Ok(live);
        }
        let live = self.open(request, None).await?;
        *self.live.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((request, Arc::downgrade(&live)));
        Ok(live)
    }
}

impl Pictures for ScreenPortal {
    fn next(&self, after: u64, patience: Duration) -> Result<Option<Picture>> {
        // Without the lock: the permit may be given back in the meantime.
        let slot = self.current().map(|(_, live)| Arc::clone(&live.slot));
        slot.ok_or(Error::InvalidState("the screen is not shared"))?
            .next(after, patience)
    }
}

const FORMATS: [(VideoFormat, PixelFormat); 4] = [
    (VideoFormat::BGRx, PixelFormat::Bgrx),
    (VideoFormat::RGBx, PixelFormat::Rgbx),
    // The transparency of a window does not matter in a video.
    (VideoFormat::BGRA, PixelFormat::Bgrx),
    (VideoFormat::RGBA, PixelFormat::Rgbx),
];

fn bytes(object: Object) -> Result<Vec<u8>> {
    let written = std::io::Cursor::new(Vec::new());
    pw::spa::pod::serialize::PodSerializer::serialize(written, &Value::Object(object))
        .map(|(c, _)| c.into_inner())
        .map_err(|e| Error::backend(format!("PipeWire parameter: {e:?}")))
}

fn formats(fps: u32) -> Object {
    object!(
        SpaTypes::ObjectParamFormat,
        ParamType::EnumFormat,
        property!(FormatProperties::MediaType, Id, MediaType::Video),
        property!(FormatProperties::MediaSubtype, Id, MediaSubtype::Raw),
        property!(
            FormatProperties::VideoFormat,
            Choice,
            Enum,
            Id,
            FORMATS[0].0,
            FORMATS[0].0,
            FORMATS[1].0,
            FORMATS[2].0,
            FORMATS[3].0,
        ),
        property!(
            FormatProperties::VideoSize,
            Choice,
            Range,
            Rectangle,
            Rectangle {
                width: 1920,
                height: 1080
            },
            Rectangle {
                width: 1,
                height: 1
            },
            Rectangle {
                width: 16384,
                height: 16384
            }
        ),
        // Pictures come when something changes, but not more often than this.
        property!(
            FormatProperties::VideoFramerate,
            Fraction,
            Fraction { num: 0, denom: 1 }
        ),
        property!(
            FormatProperties::VideoMaxFramerate,
            Choice,
            Range,
            Fraction,
            Fraction { num: fps, denom: 1 },
            Fraction { num: 1, denom: 1 },
            Fraction { num: fps, denom: 1 }
        ),
    )
}

/// Only memory that the processor can read, and the visible part of the buffer: the buffer
/// of a window can be bigger than the window.
fn buffers() -> Result<[Vec<u8>; 2]> {
    let kinds = (1 << DataType::MemPtr.as_raw()) | (1 << DataType::MemFd.as_raw());
    let memory = Object {
        type_: SpaTypes::ObjectParamBuffers.as_raw(),
        id: ParamType::Buffers.as_raw(),
        properties: vec![Property::new(BUFFERS_DATA_TYPE, Value::Int(kinds))],
    };
    let size = std::mem::size_of::<pw::spa::sys::spa_meta_region>() as i32;
    let crop = Object {
        type_: SpaTypes::ObjectParamMeta.as_raw(),
        id: ParamType::Meta.as_raw(),
        properties: vec![
            Property::new(
                META_TYPE,
                Value::Id(pw::spa::utils::Id(pw::spa::sys::SPA_META_VideoCrop)),
            ),
            Property::new(META_SIZE, Value::Int(size)),
        ],
    };
    Ok([bytes(memory)?, bytes(crop)?])
}

/// The part of the buffer with the picture: x, y, width, height.
type Part = (usize, usize, usize, usize);

/// Windows whose picture is on a subsurface get a crop of one pixel from Mutter.
const SMALLEST_CROP: u32 = 16;

/// The crop of the compositor, kept inside the buffer.
fn visible(size: (u32, u32), crop: Option<(i32, i32, u32, u32)>) -> Part {
    let (w, h) = (size.0 as usize, size.1 as usize);
    let Some((x, y, cw, ch)) = crop.filter(|c| c.2.min(c.3) >= SMALLEST_CROP) else {
        return (0, 0, w, h);
    };
    let (x, y) = (x.max(0) as usize, y.max(0) as usize);
    if x >= w || y >= h {
        return (0, 0, w, h);
    }
    (x, y, (cw as usize).min(w - x), (ch as usize).min(h - y))
}

/// Copy rows of four-byte pixels without the padding. False: the buffer is too short.
fn copy(from: &[u8], stride: usize, (x, y, w, h): Part, to: &mut Vec<u8>) -> bool {
    to.clear();
    if stride < (x + w) * 4 || from.len() < (y + h - 1) * stride + (x + w) * 4 {
        return false;
    }
    if x == 0 && stride == w * 4 {
        to.extend_from_slice(&from[y * stride..(y + h) * stride]);
        return true;
    }
    for row in from[y * stride..].chunks(stride).take(h) {
        to.extend_from_slice(&row[x * 4..(x + w) * 4]);
    }
    true
}

#[derive(Default)]
struct Receiver {
    format: VideoInfoRaw,
    number: u64,
    /// Memory of pictures that nobody reads any more.
    pool: Vec<Arc<Vec<u8>>>,
}

impl Receiver {
    fn take(&mut self, buffer: &mut pw::buffer::Buffer<'_>, slot: &Slot) -> Option<()> {
        let size = self.format.size();
        let crop = buffer.find_meta::<MetaVideoCrop>().map(|m| {
            let (at, size) = (m.meta_region().position(), m.meta_region().size());
            (at.x, at.y, size.width, size.height)
        });
        let data = buffer.datas_mut().first_mut()?;
        let chunk = data.chunk();
        // An empty one brings only news about the cursor.
        if chunk.size() == 0 || chunk.flags().contains(ChunkFlags::CORRUPTED) {
            return None;
        }
        let (offset, stride) = (chunk.offset() as usize, chunk.stride());
        let stride = usize::try_from(stride).ok().filter(|s| *s > 0);
        let stride = stride.unwrap_or(size.width as usize * 4);
        let format = self.format.format();
        let format = FORMATS.iter().find(|(f, _)| *f == format)?.1;
        let part = visible((size.width, size.height), crop);
        let from = data.data()?.get(offset..)?;
        let free = self.pool.iter().position(|p| Arc::strong_count(p) == 1);
        let mut memory = free.map(|i| self.pool.swap_remove(i)).unwrap_or_default();
        if !copy(from, stride, part, Arc::make_mut(&mut memory)) {
            return None;
        }
        self.pool.truncate(3);
        self.pool.push(Arc::clone(&memory));
        self.number += 1;
        slot.lock().picture = Some(Picture {
            number: self.number,
            width: part.2 as u32,
            height: part.3 as u32,
            format,
            data: memory,
        });
        slot.changed.notify_all();
        Some(())
    }
}

/// Runs until the stream ends or `stopped` gets a message.
fn receive(
    remote: OwnedFd,
    node: u32,
    fps: u32,
    slot: &Arc<Slot>,
    stopped: pw::channel::Receiver<()>,
) -> Result<()> {
    let broken = |e: pw::Error| Error::backend(format!("PipeWire: {e}"));
    pw::init();
    let main = pw::main_loop::MainLoopRc::new(None).map_err(broken)?;
    let _stopped = stopped.attach(main.loop_(), {
        let main = main.clone();
        move |()| main.quit()
    });
    let context = pw::context::ContextRc::new(&main, None).map_err(broken)?;
    let core = context.connect_fd_rc(remote, None).map_err(broken)?;
    let stream = pw::stream::StreamBox::new(
        &core,
        "MedalCraft",
        properties! {
            *pw::keys::MEDIA_TYPE => "Video",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Screen",
        },
    )
    .map_err(broken)?;
    let params = buffers()?;
    let _listener = stream
        .add_local_listener_with_user_data(Receiver::default())
        .state_changed({
            let main = main.clone();
            move |_, _, old, new| {
                tracing::debug!(?old, ?new, "screen stream");
                let gone = matches!(new, StreamState::Unconnected) && old != new;
                if gone || matches!(new, StreamState::Error(_)) {
                    main.quit();
                }
            }
        })
        .param_changed(move |stream, receiver, id, param| {
            let Some(param) = param.filter(|_| id == ParamType::Format.as_raw()) else {
                return;
            };
            if !matches!(parse_format(param), Ok((MediaType::Video, _)))
                || receiver.format.parse(param).is_err()
            {
                return;
            }
            tracing::debug!(format = ?receiver.format, "screen format");
            let mut params: Vec<&Pod> = params.iter().filter_map(|p| Pod::from_bytes(p)).collect();
            if let Err(e) = stream.update_params(&mut params) {
                tracing::warn!(error = %e, "PipeWire refused the buffers");
            }
        })
        .process({
            let slot = Arc::clone(slot);
            move |stream, receiver| {
                // Only the newest one counts.
                let mut last = None;
                while let Some(buffer) = stream.dequeue_buffer() {
                    last = Some(buffer);
                }
                if let Some(mut buffer) = last {
                    receiver.take(&mut buffer, &slot);
                }
            }
        })
        .register()
        .map_err(broken)?;
    let wanted = bytes(formats(fps))?;
    let mut wanted: Vec<&Pod> = Pod::from_bytes(&wanted).into_iter().collect();
    stream
        .connect(
            Direction::Input,
            Some(node),
            StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS,
            &mut wanted,
        )
        .map_err(broken)?;
    main.run();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_the_visible_part() {
        let whole = (0, 0, 80, 60);
        assert_eq!(visible((80, 60), None), whole);
        assert_eq!(visible((80, 60), Some((0, 0, 0, 0))), whole);
        assert_eq!(visible((80, 60), Some((0, 0, 1, 1))), whole);
        assert_eq!(visible((80, 60), Some((2, 1, 40, 30))), (2, 1, 40, 30));
        assert_eq!(visible((80, 60), Some((2, 1, 400, 300))), (2, 1, 78, 59));
        // Three pixels in a row and one of padding.
        let from: Vec<u8> = (0..32).collect();
        let mut to = Vec::new();
        assert!(copy(&from, 16, (1, 0, 2, 2), &mut to));
        assert_eq!(
            to,
            [4, 5, 6, 7, 8, 9, 10, 11, 20, 21, 22, 23, 24, 25, 26, 27]
        );
        assert!(copy(&from, 16, (0, 1, 4, 1), &mut to));
        assert_eq!(to, from[16..]);
        assert!(!copy(&from, 16, (0, 0, 4, 3), &mut to), "too short");
        assert!(!copy(&from, 8, (0, 0, 4, 2), &mut to), "rows too short");
    }

    #[test]
    fn a_reader_waits_for_a_newer_picture_and_learns_about_the_end() {
        let slot = Arc::new(Slot::default());
        let short = Duration::from_millis(20);
        assert!(slot.next(0, short).unwrap().is_none());
        slot.lock().picture = Some(Picture {
            number: 1,
            width: 1,
            height: 1,
            format: PixelFormat::Bgrx,
            data: Arc::new(vec![0; 4]),
        });
        assert_eq!(slot.next(0, short).unwrap().unwrap().number, 1);
        assert!(slot.next(1, short).unwrap().is_none());
        let ending = Arc::clone(&slot);
        let end = std::thread::spawn(move || ending.end());
        assert!(slot.next(1, Duration::from_secs(10)).is_err());
        end.join().unwrap();
    }
}
