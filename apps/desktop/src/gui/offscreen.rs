//! The window of the application drawn in memory for tests. Nothing gets to the screen: the
//! platform here has no windows, no input and no clipboard.
use super::MainWindow;
use slint::{
    ComponentHandle, PhysicalSize, PlatformError, Rgb8Pixel, SharedPixelBuffer, SharedString,
    platform::{
        Platform, WindowAdapter, WindowEvent,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
        update_timers_and_animations,
    },
};
use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Duration};

struct InMemory(Rc<MinimalSoftwareWindow>, std::time::Instant);

impl Platform for InMemory {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
    fn duration_since_start(&self) -> Duration {
        self.1.elapsed()
    }
}

/// For a window other than the main one: it takes the next one that the thread makes.
pub fn bare(width: u32, height: u32) -> Rc<MinimalSoftwareWindow> {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let platform = InMemory(window.clone(), std::time::Instant::now());
    slint::platform::set_platform(Box::new(platform)).expect("no other platform");
    window.set_size(PhysicalSize::new(width, height));
    window
}

pub struct Offscreen {
    window: Rc<MinimalSoftwareWindow>,
    pub ui: MainWindow,
    lasting: RefCell<Vec<Rgb8Pixel>>,
    /// Without the scale
    pub width: u32,
}

impl Offscreen {
    /// Each test has its own thread, and Slint keeps the platform for one thread.
    pub fn new(width: u32, height: u32) -> Self {
        Self::scaled(width, height, 1.0)
    }

    /// `width` and `height` as on a screen without scaling.
    pub fn scaled(width: u32, height: u32, scale: f32) -> Self {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        let platform = InMemory(window.clone(), std::time::Instant::now());
        slint::platform::set_platform(Box::new(platform)).expect("no other platform");
        let ui = MainWindow::new().expect("the window");
        ui.show().expect("shown in memory");
        ui.window().dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
        let pixels = |side: u32| (side as f32 * scale) as u32;
        window.set_size(PhysicalSize::new(pixels(width), pixels(height)));
        let me = Self {
            window,
            ui,
            lasting: RefCell::default(),
            width,
        };
        me.press_nothing();
        me
    }

    /// Lets timers and `changed` callbacks run.
    pub fn press_nothing(&self) {
        for _ in 0..3 {
            update_timers_and_animations();
            self.draw();
        }
    }

    pub fn press(&self, key: impl Into<SharedString>) {
        let text = key.into();
        let window = self.ui.window();
        window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        window.dispatch_event(WindowEvent::KeyReleased { text });
        self.press_nothing();
    }

    pub fn click(&self, x: f32, y: f32) {
        let position = slint::LogicalPosition::new(x, y);
        let button = slint::platform::PointerEventButton::Left;
        let window = self.ui.window();
        window.dispatch_event(WindowEvent::PointerMoved { position });
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
        self.press_nothing();
    }

    pub fn drag(&self, from: (f32, f32), to: (f32, f32)) {
        let at = |(x, y): (f32, f32)| slint::LogicalPosition::new(x, y);
        let button = slint::platform::PointerEventButton::Left;
        let window = self.ui.window();
        let send = |e| {
            window.dispatch_event(e);
            self.press_nothing();
        };
        send(WindowEvent::PointerMoved { position: at(from) });
        send(WindowEvent::PointerPressed {
            position: at(from),
            button,
        });
        send(WindowEvent::PointerMoved { position: at(to) });
        send(WindowEvent::PointerReleased {
            position: at(to),
            button,
        });
    }

    pub fn draw(&self) -> SharedPixelBuffer<Rgb8Pixel> {
        let size = self.window.size();
        let mut buffer = SharedPixelBuffer::<Rgb8Pixel>::new(size.width, size.height);
        let stride = size.width as usize;
        self.window.request_redraw();
        self.window.draw_if_needed(|renderer| {
            renderer.render(buffer.make_mut_slice(), stride);
        });
        buffer
    }

    /// One turn of the event loop: draws only what has changed, and tells how many pixels.
    pub fn draw_if_needed(&self) -> u32 {
        let size = self.window.size();
        let mut buffer = self.lasting.borrow_mut();
        buffer.resize((size.width * size.height) as usize, Rgb8Pixel::default());
        let mut drawn = 0;
        self.window.draw_if_needed(|renderer| {
            renderer.set_repaint_buffer_type(RepaintBufferType::ReusedBuffer);
            let region = renderer.render(&mut buffer, size.width as usize);
            drawn = region
                .iter()
                .map(|(_, s)| s.width * s.height)
                .sum::<u32>()
                .max(1);
            renderer.set_repaint_buffer_type(RepaintBufferType::NewBuffer);
        });
        drawn
    }

    /// For people: a file in the folder from `MEDALCRAFT_TEST_PICTURES`, if there is one.
    pub fn picture(&self, name: &str) {
        let Some(folder) = std::env::var_os("MEDALCRAFT_TEST_PICTURES").map(PathBuf::from) else {
            return;
        };
        let buffer = self.draw();
        let (width, height) = (buffer.width(), buffer.height());
        image::save_buffer(
            folder.join(format!("{name}.png")),
            buffer.as_bytes(),
            width,
            height,
            image::ColorType::Rgb8,
        )
        .expect("a picture for people");
    }
}
