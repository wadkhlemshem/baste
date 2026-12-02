//! Plays a harness script against the app off screen.
//!
//! The driver stands in for `iced_winit`: it owns the loop that a windowed
//! Iced app gets from its shell, and follows the same sequence per frame.
//! Events go to the retained [`UserInterface`]; if that produced messages,
//! the interface is torn down to its cache, the app is updated, `view` runs
//! and the interface is rebuilt; then it is drawn and presented.
//!
//! How the harness stages map onto Iced:
//!
//! | Stage          | Iced work                                             |
//! |----------------|-------------------------------------------------------|
//! | `input`        | `UserInterface::update` with the frame's events       |
//! | `state`        | `App::update` for each message                        |
//! | `build`        | `App::view`                                           |
//! | `layout`       | `UserInterface::build`: widget-tree diff **and** layout, which Iced does not separate |
//! | `paint`        | the redraw event, then `UserInterface::draw`          |
//! | `gpu_submit`   | `Renderer::present` into an off-screen texture        |
//! | `gpu_complete` | spinning until the GPU has finished that submission   |
//!
//! Key presses skip the widget tree and reach the app as [`Msg::Key`], which
//! is what a `keyboard::listen()` subscription does in the windowed app.

use std::time::{Duration, Instant};

use harness::{Driver, Input, Key, Recorder, Script, Stage};
use iced::advanced::{clipboard, renderer};
use iced::{Event, Font, Pixels, Point, Size, Theme, mouse, window};
use iced_runtime::user_interface::{self, UserInterface};
use iced_wgpu::graphics::{Shell, Viewport, color};
use iced_wgpu::{Engine, Renderer, wgpu};
use sheet_spec::{Config, KeyInput, Model, WINDOW_HEIGHT, WINDOW_WIDTH};

use crate::{App, Msg};

pub struct IcedDriver {
    app: App,
    device: wgpu::Device,
    format: wgpu::TextureFormat,
    renderer: Renderer,
    target: wgpu::TextureView,
    viewport: Viewport,
    cache: user_interface::Cache,
    cursor: mouse::Cursor,
    /// Wall-clock anchor of virtual time zero, for Iced's redraw timestamps.
    epoch: Instant,
    theme: Theme,
    gpu: String,
}

fn target(device: &wgpu::Device, format: wgpu::TextureFormat, size: Size<u32>) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("off-screen frame"),
            size: wgpu::Extent3d {
                width: size.width,
                height: size.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

/// Blocks until the GPU has finished every submission.
///
/// This spins instead of using wgpu's blocking wait, because on Metal that
/// wait sleeps in 1 ms steps: it reported about 1.3 or 1.5 ms for any frame,
/// which hid the real GPU time and added a step-shaped error to frame totals.
fn wait_for_gpu(device: &wgpu::Device, submission: wgpu::SubmissionIndex) {
    let start = Instant::now();
    loop {
        match device.poll(wgpu::PollType::Poll) {
            Ok(status) if !status.is_queue_empty() => {}
            _ => return,
        }
        if start.elapsed() > Duration::from_secs(1) {
            // Something is stuck; stop burning a core and let wgpu wait.
            let _ = device.poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: None,
            });
            return;
        }
        std::hint::spin_loop();
    }
}

impl IcedDriver {
    /// Panics if no GPU adapter is available.
    pub fn new(config: Config) -> Self {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .expect("no GPU adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("no GPU device");
        let info = adapter.get_info();

        // The same choice Iced's own compositor makes.
        let format = if color::GAMMA_CORRECTION {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        let engine = Engine::new(&adapter, device.clone(), queue, format, None, Shell::headless());
        let renderer = Renderer::new(engine, Font::DEFAULT, Pixels(16.0));
        let size = Size::new(WINDOW_WIDTH, WINDOW_HEIGHT);
        let app = App::new(config);

        IcedDriver {
            theme: app.theme(),
            app,
            target: target(&device, format, size),
            device,
            format,
            renderer,
            viewport: Viewport::with_physical_size(size, 1.0),
            cache: user_interface::Cache::new(),
            cursor: mouse::Cursor::Unavailable,
            epoch: Instant::now(),
            gpu: format!("{} ({:?})", info.name, info.backend),
        }
    }

    pub fn model(&self) -> &Model {
        self.app.model()
    }

    /// GPU adapter name and backend, for the run's machine description.
    pub fn gpu(&self) -> &str {
        &self.gpu
    }

    /// Drops everything Iced retains for the interface between frames. The
    /// next run rebuilds it from nothing.
    pub fn drop_ui(&mut self) {
        self.cache = user_interface::Cache::new();
    }

    /// RGBA pixels of the last frame drawn. Only meaningful after a run.
    pub fn screenshot(&mut self) -> Vec<u8> {
        self.renderer
            .screenshot(&self.viewport, self.theme.palette().background)
    }
}

impl Driver for IcedDriver {
    fn run(&mut self, script: &Script, recorder: &mut Recorder) {
        let IcedDriver {
            app,
            device,
            format,
            renderer,
            target: frame_target,
            viewport,
            cache,
            cursor,
            epoch,
            theme,
            ..
        } = self;
        let style = renderer::Style {
            text_color: theme.palette().text,
        };
        let background = theme.palette().background;
        let mut clipboard = clipboard::Null;

        let mut ui = UserInterface::build(app.view(), viewport.logical_size(), std::mem::take(cache), renderer);
        // Messages produced while drawing a frame are handled with the next
        // one, as they would be on the next turn of a windowed event loop.
        let mut carried: Vec<Msg> = Vec::new();

        for frame in &script.frames {
            recorder.begin();

            let mut messages = std::mem::take(&mut carried);
            if app.model().has_feed() {
                messages.push(Msg::Tick(frame.at));
            }
            let mut resized = false;
            let outdated = {
                let _stage = Stage::Input.enter();
                let mut events = Vec::with_capacity(frame.inputs.len());
                for input in &frame.inputs {
                    match *input {
                        Input::CursorMoved { x, y } => {
                            let position = Point::new(x, y);
                            *cursor = mouse::Cursor::Available(position);
                            events.push(Event::Mouse(mouse::Event::CursorMoved { position }));
                        }
                        Input::MouseDown => {
                            events.push(Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)));
                        }
                        Input::MouseUp => {
                            events.push(Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)));
                        }
                        Input::Scroll { lines } => {
                            // Iced's wheel deltas are positive toward earlier content.
                            let delta = mouse::ScrollDelta::Lines { x: 0.0, y: -lines };
                            events.push(Event::Mouse(mouse::Event::WheelScrolled { delta }));
                        }
                        Input::Key(key) => messages.push(Msg::Key(match key {
                            Key::Char(c) => KeyInput::Char(c),
                            Key::Enter => KeyInput::Enter,
                            Key::Escape => KeyInput::Escape,
                            Key::Backspace => KeyInput::Backspace,
                        })),
                        Input::Resize { width, height } => {
                            let size = Size::new(width, height);
                            *viewport = Viewport::with_physical_size(size, 1.0);
                            *frame_target = target(device, *format, size);
                            events.push(Event::Window(window::Event::Resized(viewport.logical_size())));
                            messages.push(Msg::Resized(height as f32));
                            resized = true;
                        }
                    }
                }
                let (state, _) = ui.update(&events, *cursor, renderer, &mut clipboard, &mut messages);
                matches!(state, user_interface::State::Outdated)
            };

            if !messages.is_empty() || outdated || resized {
                let cache = ui.into_cache();
                {
                    let _stage = Stage::State.enter();
                    for message in messages {
                        app.update(message);
                    }
                }
                let element = {
                    let _stage = Stage::Build.enter();
                    app.view()
                };
                let _stage = Stage::Layout.enter();
                ui = UserInterface::build(element, viewport.logical_size(), cache, renderer);
            }

            {
                let _stage = Stage::Paint.enter();
                let redraw = Event::Window(window::Event::RedrawRequested(*epoch + frame.at));
                let _ = ui.update(&[redraw], *cursor, renderer, &mut clipboard, &mut carried);
                ui.draw(renderer, theme, &style, *cursor);
            }
            let submission = {
                let _stage = Stage::GpuSubmit.enter();
                renderer.present(Some(background), *format, frame_target, viewport)
            };
            {
                let _stage = Stage::GpuComplete.enter();
                wait_for_gpu(device, submission);
            }

            recorder.end(frame);
        }

        *cache = ui.into_cache();
    }
}
