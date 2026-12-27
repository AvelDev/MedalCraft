//! The message above the game. Under Wayland it is a surface of the layer shell, which KDE
//! Plasma and the desktops built on wlroots have; elsewhere a window of X11 that the window
//! manager does not touch. Neither ever takes the keyboard or a click.
use super::card::{Card, Painter};
use crate::{
    displays::DisplayInfo,
    overlay::{Message, position},
};
use medalcraft_core::{Error, Result, config::OverlayPlace, session::is_wayland};
use std::{
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    time::{Duration, Instant},
};

/// From the edge of the monitor, without scaling.
const MARGIN: i32 = 24;
/// How long a desktop may take to give the surface its size.
const PATIENCE: Duration = Duration::from_secs(1);

/// Ends its thread when it is dropped.
pub struct Overlay(Sender<Message>);

impl Overlay {
    pub fn start() -> Result<Self> {
        let (messages, waiting) = channel();
        let (ready, answer) = channel();
        std::thread::Builder::new()
            .name("overlay".into())
            .spawn(move || match Screen::open() {
                Ok(screen) => {
                    let _ = ready.send(Ok(()));
                    run(screen, &waiting);
                }
                Err(e) => {
                    let _ = ready.send(Err(e));
                }
            })?;
        let no_answer = |_| Error::backend("the desktop did not answer the overlay");
        answer.recv_timeout(3 * PATIENCE).map_err(no_answer)??;
        Ok(Self(messages))
    }

    pub fn show(&self, message: Message) {
        if self.0.send(message).is_err() {
            tracing::warn!("the overlay is gone");
        }
    }
}

enum Screen {
    Layers(Box<layers::Layers>),
    X11(Box<x11::Windows>),
}

impl Screen {
    fn open() -> Result<Self> {
        if is_wayland() {
            match layers::Layers::open() {
                Ok(layers) => return Ok(Self::Layers(Box::new(layers))),
                Err(e) => tracing::info!(error = %e, "no layer shell, the overlay uses X11"),
            }
        }
        let broken = |e| Error::backend(format!("no window for the overlay: {e}"));
        let windows = x11::Windows::open().map_err(broken)?;
        Ok(Self::X11(Box::new(windows)))
    }

    fn scale(&self) -> f32 {
        match self {
            Self::Layers(l) => l.scale() as f32,
            Self::X11(w) => w.scale,
        }
    }

    fn show(&mut self, card: &Card, place: OverlayPlace) -> Result<()> {
        match self {
            Self::Layers(l) => l.show(card, place),
            Self::X11(w) => {
                let broken = |e| Error::backend(format!("X11: {e}"));
                w.show(card, place).map_err(broken)
            }
        }
    }

    fn hide(&mut self) {
        match self {
            Self::Layers(l) => l.hide(),
            Self::X11(w) => w.hide(),
        }
    }

    /// News of the desktop that wait; false when the connection is gone.
    fn listen(&mut self) -> bool {
        match self {
            Self::Layers(l) => l.listen(),
            Self::X11(w) => w.listen(),
        }
    }
}

fn run(mut screen: Screen, messages: &Receiver<Message>) {
    // The list of fonts is read with the first message.
    let mut painter: Option<Painter> = None;
    let mut until: Option<Instant> = None;
    loop {
        let wait = match until {
            Some(until) => until.saturating_duration_since(Instant::now()),
            // Now and then for the news about the monitors.
            None => Duration::from_secs(30),
        };
        match messages.recv_timeout(wait) {
            Ok(message) => {
                let painter = painter.get_or_insert_default();
                let card = painter.draw(&message, screen.scale());
                match screen.show(&card, message.place) {
                    Ok(()) => until = Some(Instant::now() + message.shown),
                    Err(e) => {
                        tracing::warn!(error = %e, "the message was not shown");
                        until = None;
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if until.is_some_and(|u| u <= Instant::now()) {
                    screen.hide();
                    until = None;
                }
            }
            Err(RecvTimeoutError::Disconnected) => return screen.hide(),
        }
        if !screen.listen() {
            // The desktop was started again.
            tracing::info!("the overlay lost the desktop");
            until = None;
            match Screen::open() {
                Ok(new) => screen = new,
                Err(_) => std::thread::sleep(PATIENCE),
            }
        }
    }
}

/// The monitor that holds a point, or the main one.
fn monitor_at(monitors: &[DisplayInfo], (x, y): (i32, i32)) -> Option<&DisplayInfo> {
    let has = |d: &&DisplayInfo| {
        (d.x..d.x + d.width as i32).contains(&x) && (d.y..d.y + d.height as i32).contains(&y)
    };
    monitors.iter().find(has).or_else(|| monitors.first())
}

mod layers {
    use super::{Card, Error, MARGIN, OverlayPlace, PATIENCE, Result};
    use smithay_client_toolkit::{
        compositor::{CompositorHandler, CompositorState, Region},
        delegate_compositor, delegate_layer, delegate_output, delegate_registry, delegate_shm,
        output::{OutputHandler, OutputState},
        registry::{ProvidesRegistryState, RegistryState},
        registry_handlers,
        shell::{
            WaylandSurface,
            wlr_layer::{
                Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
                LayerSurfaceConfigure,
            },
        },
        shm::{Shm, ShmHandler, slot::SlotPool},
    };
    use std::time::Instant;
    use wayland_client::{
        Connection, EventQueue, QueueHandle,
        globals::registry_queue_init,
        protocol::{
            wl_output::{Transform, WlOutput},
            wl_shm::Format,
            wl_surface::WlSurface,
        },
    };

    pub struct Layers {
        queue: EventQueue<State>,
        state: State,
    }

    struct State {
        registry: RegistryState,
        outputs: OutputState,
        compositor: CompositorState,
        shell: LayerShell,
        shm: Shm,
        pool: SlotPool,
        surface: Option<LayerSurface>,
        configured: bool,
    }

    fn broken(e: impl std::fmt::Display) -> Error {
        Error::backend(format!("Wayland: {e}"))
    }

    impl Layers {
        pub fn open() -> Result<Self> {
            let connection = Connection::connect_to_env().map_err(broken)?;
            let (globals, mut queue) = registry_queue_init(&connection).map_err(broken)?;
            let handle = queue.handle();
            let shm = Shm::bind(&globals, &handle).map_err(broken)?;
            let mut state = State {
                registry: RegistryState::new(&globals),
                outputs: OutputState::new(&globals, &handle),
                compositor: CompositorState::bind(&globals, &handle).map_err(broken)?,
                shell: LayerShell::bind(&globals, &handle).map_err(broken)?,
                pool: SlotPool::new(256 * 1024, &shm).map_err(broken)?,
                shm,
                surface: None,
                configured: false,
            };
            // The monitors with their scale.
            queue.roundtrip(&mut state).map_err(broken)?;
            Ok(Self { queue, state })
        }

        /// Nobody knows yet where the message will be, so it is sharp on every monitor.
        pub fn scale(&self) -> i32 {
            let outputs = &self.state.outputs;
            let scales = outputs.outputs().filter_map(|o| outputs.info(&o));
            scales.map(|i| i.scale_factor).max().unwrap_or(1).max(1)
        }

        pub fn show(&mut self, card: &Card, place: OverlayPlace) -> Result<()> {
            use OverlayPlace as P;
            let (handle, scale) = (self.queue.handle(), self.scale());
            let state = &mut self.state;
            let surface = state.compositor.create_surface(&handle);
            // No click ever gets here.
            let nothing = Region::new(&state.compositor).map_err(broken)?;
            surface.set_input_region(Some(nothing.wl_region()));
            // The name tells KWin what kind of a window it is, see kwin.js. Without an output
            // the desktop takes the one with the active window.
            let name = Some("on-screen-display");
            let layer = Layer::Overlay;
            let surface = state
                .shell
                .create_layer_surface(&handle, surface, layer, name, None);
            surface.set_anchor(match place {
                P::TopLeft => Anchor::TOP | Anchor::LEFT,
                P::Top => Anchor::TOP,
                P::TopRight => Anchor::TOP | Anchor::RIGHT,
                P::BottomLeft => Anchor::BOTTOM | Anchor::LEFT,
                P::Bottom => Anchor::BOTTOM,
                P::BottomRight => Anchor::BOTTOM | Anchor::RIGHT,
            });
            surface.set_margin(MARGIN, MARGIN, MARGIN, MARGIN);
            surface.set_keyboard_interactivity(KeyboardInteractivity::None);
            // Panels do not move it: a game in full screen covers them anyway.
            surface.set_exclusive_zone(-1);
            let size = (
                card.width.div_ceil(scale as u32),
                card.height.div_ceil(scale as u32),
            );
            surface.set_size(size.0, size.1);
            surface.commit();
            state.configured = false;
            // The old one goes only now, so that nothing blinks between two messages.
            let _old = state.surface.replace(surface);
            let since = Instant::now();
            while !self.state.configured {
                self.queue.roundtrip(&mut self.state).map_err(broken)?;
                if self.state.surface.is_none() || since.elapsed() > PATIENCE {
                    self.state.surface = None;
                    return Err(Error::backend("the desktop gave the overlay no place"));
                }
                if !self.state.configured {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
            // The size in whole points; the card may be a pixel smaller.
            let state = &mut self.state;
            let (width, height) = (size.0 * scale as u32, size.1 * scale as u32);
            let (buffer, canvas) = state
                .pool
                .create_buffer(
                    width as i32,
                    height as i32,
                    width as i32 * 4,
                    Format::Argb8888,
                )
                .map_err(broken)?;
            canvas.fill(0);
            let rows = card.pixels.chunks_exact(card.width as usize * 4);
            for (to, from) in canvas.chunks_exact_mut(width as usize * 4).zip(rows) {
                to[..from.len()].copy_from_slice(from);
            }
            let Some(layer) = &state.surface else {
                return Ok(());
            };
            let surface = layer.wl_surface();
            surface.set_buffer_scale(scale);
            surface.damage_buffer(0, 0, width as i32, height as i32);
            buffer.attach_to(surface).map_err(broken)?;
            layer.commit();
            self.queue.roundtrip(&mut self.state).map_err(broken)?;
            Ok(())
        }

        pub fn hide(&mut self) {
            self.state.surface = None;
            let _ = self.queue.flush();
        }

        pub fn listen(&mut self) -> bool {
            self.queue.roundtrip(&mut self.state).is_ok()
        }
    }

    impl CompositorHandler for State {
        fn scale_factor_changed(
            &mut self,
            _: &Connection,
            _: &QueueHandle<Self>,
            _: &WlSurface,
            _: i32,
        ) {
        }
        fn transform_changed(
            &mut self,
            _: &Connection,
            _: &QueueHandle<Self>,
            _: &WlSurface,
            _: Transform,
        ) {
        }
        fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: u32) {}
        fn surface_enter(
            &mut self,
            _: &Connection,
            _: &QueueHandle<Self>,
            _: &WlSurface,
            _: &WlOutput,
        ) {
        }
        fn surface_leave(
            &mut self,
            _: &Connection,
            _: &QueueHandle<Self>,
            _: &WlSurface,
            _: &WlOutput,
        ) {
        }
    }

    impl OutputHandler for State {
        fn output_state(&mut self) -> &mut OutputState {
            &mut self.outputs
        }
        fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
        fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
        fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    }

    impl LayerShellHandler for State {
        fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, closed: &LayerSurface) {
            // The monitor went away. An older surface may be meant.
            if self.surface.as_ref() == Some(closed) {
                self.surface = None;
            }
        }
        fn configure(
            &mut self,
            _: &Connection,
            _: &QueueHandle<Self>,
            surface: &LayerSurface,
            _: LayerSurfaceConfigure,
            _: u32,
        ) {
            self.configured |= self.surface.as_ref() == Some(surface);
        }
    }

    impl ShmHandler for State {
        fn shm_state(&mut self) -> &mut Shm {
            &mut self.shm
        }
    }

    impl ProvidesRegistryState for State {
        fn registry(&mut self) -> &mut RegistryState {
            &mut self.registry
        }
        registry_handlers![OutputState];
    }

    delegate_compositor!(State);
    delegate_output!(State);
    delegate_shm!(State);
    delegate_layer!(State);
    delegate_registry!(State);
}

mod x11 {
    use super::{Card, MARGIN, OverlayPlace, monitor_at, position};
    use x11rb::{
        connection::Connection,
        protocol::{
            shape::{ConnectionExt as _, SK, SO},
            xproto::{
                ChangeWindowAttributesAux, ClipOrdering, ColormapAlloc, ConnectionExt as _,
                CreateGCAux, CreateWindowAux, Gcontext, ImageFormat, Screen, VisualClass, Visualid,
                Window, WindowClass,
            },
        },
        rust_connection::RustConnection,
        wrapper::ConnectionExt as _,
    };

    type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

    /// A request of X11 may not be longer than this everywhere.
    const PIECE: usize = 200 * 1024;

    pub struct Windows {
        x: RustConnection,
        screen: usize,
        visual: Visualid,
        colormap: u32,
        pub scale: f32,
        shown: Option<Window>,
    }

    /// Colours with transparency.
    fn visual(screen: &Screen) -> Option<Visualid> {
        let depth = screen.allowed_depths.iter().find(|d| d.depth == 32)?;
        let mut all = depth.visuals.iter();
        all.find(|v| v.class == VisualClass::TRUE_COLOR && v.red_mask == 0xff_0000)
            .map(|v| v.visual_id)
    }

    impl Windows {
        pub fn open() -> Result<Self> {
            let (x, screen) = x11rb::connect(None)?;
            let root = &x.setup().roots[screen];
            let visual = visual(root).ok_or("no transparent windows")?;
            let colormap = x.generate_id()?;
            x.create_colormap(ColormapAlloc::NONE, colormap, root.root, visual)?
                .check()?;
            let resources = x11rb::resource_manager::new_from_default(&x)?;
            let dpi = resources.get_value::<f32>("Xft.dpi", "").ok().flatten();
            let scale = dpi.map_or(1.0, |d| (d / 96.0).clamp(1.0, 4.0));
            Ok(Self {
                x,
                screen,
                visual,
                colormap,
                scale,
                shown: None,
            })
        }

        pub fn show(&mut self, card: &Card, place: OverlayPlace) -> Result<()> {
            let x = &self.x;
            let root = &x.setup().roots[self.screen];
            let pointer = x.query_pointer(root.root)?.reply()?;
            let at = (pointer.root_x.into(), pointer.root_y.into());
            let monitors = crate::linux::x11::monitors();
            let area = monitor_at(&monitors, at).map_or(
                (
                    0,
                    0,
                    root.width_in_pixels.into(),
                    root.height_in_pixels.into(),
                ),
                |d| (d.x, d.y, d.x + d.width as i32, d.y + d.height as i32),
            );
            let margin = (MARGIN as f32 * self.scale).round() as i32;
            let size = (card.width as i32, card.height as i32);
            let (left, top) = position(place, area, size, margin);
            let window = x.generate_id()?;
            // The window manager is not asked, so it gives no focus and no frame.
            let how = CreateWindowAux::new()
                .override_redirect(1)
                .background_pixel(0)
                .border_pixel(0)
                .colormap(self.colormap);
            x.create_window(
                32,
                window,
                root.root,
                left.try_into()?,
                top.try_into()?,
                card.width.try_into()?,
                card.height.try_into()?,
                0,
                WindowClass::INPUT_OUTPUT,
                self.visual,
                &how,
            )?
            .check()?;
            let done = self.fill(window, card);
            self.hide();
            self.shown = Some(window);
            if done.is_err() {
                self.hide();
            }
            done
        }

        fn fill(&self, window: Window, card: &Card) -> Result<()> {
            let x = &self.x;
            // No click ever gets here.
            let order = ClipOrdering::UNSORTED;
            x.shape_rectangles(SO::SET, SK::INPUT, order, window, 0, 0, &[])?
                .check()?;
            let picture = x.generate_id()?;
            let (width, height) = (card.width.try_into()?, card.height.try_into()?);
            x.create_pixmap(32, picture, window, width, height)?;
            let gc: Gcontext = x.generate_id()?;
            x.create_gc(gc, picture, &CreateGCAux::new())?;
            let row = card.width as usize * 4;
            let rows = (PIECE / row).max(1);
            for (i, piece) in card.pixels.chunks(rows * row).enumerate() {
                x.put_image(
                    ImageFormat::Z_PIXMAP,
                    picture,
                    gc,
                    width,
                    (piece.len() / row).try_into()?,
                    0,
                    (i * rows).try_into()?,
                    0,
                    32,
                    piece,
                )?;
            }
            // The server paints the background again by itself whenever it has to.
            let background = ChangeWindowAttributesAux::new().background_pixmap(picture);
            x.change_window_attributes(window, &background)?;
            x.free_gc(gc)?;
            x.free_pixmap(picture)?;
            x.map_window(window)?.check()?;
            Ok(())
        }

        pub fn hide(&mut self) {
            if let Some(window) = self.shown.take() {
                let _ = self.x.destroy_window(window);
                let _ = self.x.flush();
            }
        }

        pub fn listen(&mut self) -> bool {
            while let Ok(Some(_)) = self.x.poll_for_event() {}
            self.x.sync().is_ok()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_monitor_of_the_game() {
        let monitor = |index: u32, x| DisplayInfo {
            index,
            name: String::new(),
            title: String::new(),
            id: String::new(),
            handle: 0,
            x,
            y: 0,
            width: 1920,
            height: 1080,
            primary: index == 0,
            ..DisplayInfo::default()
        };
        let all = [monitor(0, 0), monitor(1, 1920)];
        let at = |x| monitor_at(&all, (x, 500)).map(|d| d.index);
        assert_eq!(
            [at(0), at(1919), at(1920), at(9000)].map(Option::unwrap),
            [0, 0, 1, 0]
        );
        assert!(monitor_at(&[], (0, 0)).is_none());
    }
}
