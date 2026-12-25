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
use std::{path::PathBuf, rc::Rc, time::Duration};

struct InMemory(Rc<MinimalSoftwareWindow>, std::time::Instant);

impl Platform for InMemory {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
    fn duration_since_start(&self) -> Duration {
        self.1.elapsed()
    }
}

pub struct Offscreen {
    window: Rc<MinimalSoftwareWindow>,
    pub ui: MainWindow,
}

impl Offscreen {
    /// Each test has its own thread, and Slint keeps the platform for one thread.
    pub fn new(width: u32, height: u32) -> Self {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        let platform = InMemory(window.clone(), std::time::Instant::now());
        slint::platform::set_platform(Box::new(platform)).expect("no other platform");
        let ui = MainWindow::new().expect("the window");
        ui.show().expect("shown in memory");
        window.set_size(PhysicalSize::new(width, height));
        let me = Self { window, ui };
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

    fn draw(&self) -> SharedPixelBuffer<Rgb8Pixel> {
        let size = self.window.size();
        let mut buffer = SharedPixelBuffer::<Rgb8Pixel>::new(size.width, size.height);
        let stride = size.width as usize;
        self.window.request_redraw();
        self.window.draw_if_needed(|renderer| {
            renderer.render(buffer.make_mut_slice(), stride);
        });
        buffer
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
