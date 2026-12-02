//! Runs an app in a window: winit for the window and input, wgpu for the
//! surface. Benchmarks do not use this; they drive the engine off screen.

use std::sync::Arc;

use baste_core::{El, Event, Mode, Runtime, Ui};
use render::{Color, Gpu, Renderer, Scene, TextSystem};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{Key as WinitKey, NamedKey};
use winit::window::{Window, WindowId};

pub use winit::error::EventLoopError;

/// A key press, reduced to what the test apps need.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Escape,
    Backspace,
}

/// The function that describes the whole screen from the app's signals.
pub type RootView<S> = Box<dyn Fn(&mut Runtime) -> El<S>>;

/// Creates an app's signals from its state and returns the root view.
pub type Mount<S> = Box<dyn FnOnce(&mut S, &mut Runtime) -> RootView<S>>;

/// Brings an app's signals up to date with its state.
pub type Sync<S> = Box<dyn FnMut(&mut S, &mut Runtime)>;

/// An app: its state, how to show it, and what keys and resizing do to it.
pub struct App<S> {
    pub title: &'static str,
    /// Initial size in logical pixels.
    pub size: (u32, u32),
    pub mode: Mode,
    pub state: S,
    /// Creates the app's signals from its state and returns the root view.
    pub mount: Mount<S>,
    /// Runs after anything changed the state, to bring the signals up to date.
    pub sync: Sync<S>,
    pub on_key: fn(&mut S, Key),
    /// Called with the new height in logical pixels.
    pub on_resize: fn(&mut S, f32),
}

struct Graphics {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    gpu: Gpu,
    renderer: Renderer,
}

struct Runner<S> {
    app: App<S>,
    rt: Runtime,
    ui: Ui<S>,
    text: TextSystem,
    graphics: Option<Graphics>,
}

impl<S: 'static> Runner<S> {
    /// Brings the signals up to date with the state and schedules a redraw.
    fn changed(&mut self) {
        (self.app.sync)(&mut self.app.state, &mut self.rt);
        if let Some(graphics) = &self.graphics {
            graphics.window.request_redraw();
        }
    }

    /// Routes an event to its handler and runs it.
    fn dispatch(&mut self, event: Event) {
        if let Some(action) = self.ui.route(event) {
            action.run(&mut self.app.state);
        }
        self.changed();
    }

    fn redraw(&mut self) {
        self.ui.update(&mut self.rt, &mut self.text);
        self.ui.layout(&mut self.text);
        // A scroll may have put something else under the cursor.
        if let Some(action) = self.ui.settle_hover() {
            action.run(&mut self.app.state);
            self.changed();
        }
        let Some(graphics) = &mut self.graphics else { return };

        let scale = graphics.window.scale_factor() as f32;
        let (width, height) = (
            graphics.config.width as f32 / scale,
            graphics.config.height as f32 / scale,
        );
        let mut scene = Scene::new(width, height);
        self.ui.paint(&mut scene);
        self.text.end_frame();

        let frame = match graphics.surface.get_current_texture() {
            Ok(frame) => frame,
            // The surface changed under us; set it up again and draw next time.
            Err(_) => {
                graphics.surface.configure(&graphics.gpu.device, &graphics.config);
                graphics.window.request_redraw();
                return;
            }
        };
        let target = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        graphics
            .renderer
            .render(&graphics.gpu, &mut self.text, &target, Color::WHITE, &scene);
        frame.present();
    }
}

impl<S: 'static> ApplicationHandler for Runner<S> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.graphics.is_some() {
            return;
        }
        let (width, height) = self.app.size;
        let attributes = Window::default_attributes()
            .with_title(self.app.title)
            .with_inner_size(LogicalSize::new(width, height));
        let window = Arc::new(event_loop.create_window(attributes).expect("could not create a window"));
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let surface = instance
            .create_surface(window.clone())
            .expect("could not create a surface");
        let gpu = Gpu::new(&instance, Some(&surface));

        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .expect("the adapter was chosen for this surface");
        // Colours are written as sRGB bytes without conversion.
        config.format = config.format.remove_srgb_suffix();
        surface.configure(&gpu.device, &config);

        let renderer = Renderer::new(&gpu, config.format);
        self.graphics = Some(Graphics {
            window,
            surface,
            config,
            gpu,
            renderer,
        });
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _window: WindowId, event: WindowEvent) {
        let Some(graphics) = &mut self.graphics else { return };
        let scale = graphics.window.scale_factor();
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::RedrawRequested => self.redraw(),
            WindowEvent::Resized(size) => {
                graphics.config.width = size.width.max(1);
                graphics.config.height = size.height.max(1);
                graphics.surface.configure(&graphics.gpu.device, &graphics.config);
                let logical = size.to_logical::<f32>(scale);
                self.ui.resize(logical.width, logical.height);
                (self.app.on_resize)(&mut self.app.state, logical.height);
                self.changed();
            }
            WindowEvent::CursorMoved { position, .. } => {
                let position = position.to_logical::<f32>(scale);
                self.dispatch(Event::CursorMoved {
                    x: position.x,
                    y: position.y,
                });
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => self.dispatch(match state {
                ElementState::Pressed => Event::MouseDown,
                ElementState::Released => Event::MouseUp,
            }),
            WindowEvent::MouseWheel { delta, .. } => {
                // winit's deltas are positive toward earlier content.
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y,
                    MouseScrollDelta::PixelDelta(position) => -(position.y / scale) as f32 / 60.0,
                };
                self.dispatch(Event::Scroll { lines });
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let key = match &event.logical_key {
                    WinitKey::Named(NamedKey::Enter) => Some(Key::Enter),
                    WinitKey::Named(NamedKey::Escape) => Some(Key::Escape),
                    WinitKey::Named(NamedKey::Backspace) => Some(Key::Backspace),
                    _ => event.text.as_ref().and_then(|text| text.chars().next()).map(Key::Char),
                };
                if let Some(key) = key {
                    (self.app.on_key)(&mut self.app.state, key);
                    self.changed();
                }
            }
            _ => {}
        }
    }
}

/// Opens a window and runs `app` in it until the window is closed.
pub fn run<S: 'static>(mut app: App<S>) -> Result<(), EventLoopError> {
    let event_loop = EventLoop::new()?;
    let (width, height) = app.size;
    let mut rt = Runtime::new();
    let mut ui = Ui::new(width as f32, height as f32, app.mode);
    let mount = std::mem::replace(&mut app.mount, Box::new(|_, _| unreachable!("mounted once")));
    let view = mount(&mut app.state, &mut rt);
    ui.mount(&mut rt, view);
    let mut runner = Runner {
        rt,
        ui,
        app,
        text: TextSystem::new(),
        graphics: None,
    };
    event_loop.run_app(&mut runner)
}
