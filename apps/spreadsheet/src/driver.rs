//! Plays a harness script against the app off screen.
//!
//! How the harness stages map onto the engine:
//!
//! | Stage          | Engine work                                            |
//! |----------------|--------------------------------------------------------|
//! | `input`        | hit-testing each event to find the handler it means    |
//! | `state`        | running those handlers against the model               |
//! | `build`        | `view`, then the diff into the retained tree           |
//! | `layout`       | computing layout                                       |
//! | `paint`        | walking the retained tree into draw commands           |
//! | `gpu_submit`   | turning draw commands into GPU buffers and submitting  |
//! | `gpu_complete` | spinning until the GPU has finished that submission    |
//!
//! Unlike the Iced driver's `layout` stage, this one does not include the
//! diff, which is counted under `build`.
//!
//! Key presses go straight to the model, as they do in the Iced version.

use baste_core::{Action, Event, Ui};
use harness::{Driver, Input, Key, Recorder, Script, Stage};
use render::{Color, Gpu, OffscreenTarget, Renderer, Scene, TextSystem};
use sheet_spec::{Config, KeyInput, Model, WINDOW_HEIGHT, WINDOW_WIDTH};

use crate::view;

pub struct EngineDriver {
    model: Model,
    ui: Ui<Model>,
    text: TextSystem,
    gpu: Gpu,
    renderer: Renderer,
    target: OffscreenTarget,
    /// The retained tree does not yet match the model.
    stale: bool,
    /// A handler found while drawing a frame, to run with the next one, as it
    /// would on the next turn of a windowed event loop.
    carried: Option<Action<Model>>,
}

impl EngineDriver {
    /// Panics if no GPU adapter is available.
    pub fn new(config: Config) -> Self {
        let gpu = Gpu::headless();
        EngineDriver {
            model: Model::new(config),
            ui: Ui::new(WINDOW_WIDTH as f32, WINDOW_HEIGHT as f32),
            text: TextSystem::new(),
            renderer: Renderer::new(&gpu, render::FORMAT),
            target: OffscreenTarget::new(&gpu, WINDOW_WIDTH, WINDOW_HEIGHT),
            gpu,
            stale: true,
            carried: None,
        }
    }

    pub fn model(&self) -> &Model {
        &self.model
    }

    /// GPU adapter name and backend, for the run's machine description.
    pub fn gpu(&self) -> &str {
        &self.gpu.description
    }

    /// Nodes in the retained tree.
    pub fn nodes(&self) -> usize {
        self.ui.len()
    }

    /// Drops the retained tree. The next run rebuilds it from nothing.
    pub fn drop_ui(&mut self) {
        self.ui = Ui::new(self.target.width as f32, self.target.height as f32);
        self.stale = true;
    }

    /// RGBA pixels of the last frame drawn.
    pub fn screenshot(&self) -> Vec<u8> {
        self.target.read_pixels(&self.gpu)
    }
}

impl Driver for EngineDriver {
    fn run(&mut self, script: &Script, recorder: &mut Recorder) {
        // The interface exists before the first event arrives, as it does in
        // a window. Events are routed against the tree as last laid out.
        if self.stale {
            self.ui.build(view(&self.model), &mut self.text);
            self.ui.layout();
            self.stale = false;
        }

        for frame in &script.frames {
            recorder.begin();

            let mut actions: Vec<Action<Model>> = self.carried.take().into_iter().collect();
            let mut keys: Vec<KeyInput> = Vec::new();
            let mut resized = None;
            {
                let _stage = Stage::Input.enter();
                for input in &frame.inputs {
                    let event = match *input {
                        Input::CursorMoved { x, y } => Event::CursorMoved { x, y },
                        Input::MouseDown => Event::MouseDown,
                        Input::MouseUp => Event::MouseUp,
                        Input::Scroll { lines } => Event::Scroll { lines },
                        Input::Key(key) => {
                            keys.push(match key {
                                Key::Char(c) => KeyInput::Char(c),
                                Key::Enter => KeyInput::Enter,
                                Key::Escape => KeyInput::Escape,
                                Key::Backspace => KeyInput::Backspace,
                            });
                            continue;
                        }
                        Input::Resize { width, height } => {
                            resized = Some((width, height));
                            continue;
                        }
                    };
                    actions.extend(self.ui.route(event));
                }
            }

            {
                let _stage = Stage::State.enter();
                if self.model.has_feed() {
                    self.model.tick(frame.at);
                    self.stale = true;
                }
                self.stale |= !actions.is_empty() || !keys.is_empty() || resized.is_some();
                for key in keys {
                    self.model.key(key);
                }
                if let Some((width, height)) = resized {
                    self.model.resized(height as f32);
                    self.ui.resize(width as f32, height as f32);
                    self.target = OffscreenTarget::new(&self.gpu, width, height);
                }
                for action in actions {
                    action.run(&mut self.model);
                }
            }

            if self.stale {
                {
                    let _stage = Stage::Build.enter();
                    self.ui.build(view(&self.model), &mut self.text);
                }
                let _stage = Stage::Layout.enter();
                self.ui.layout();
                self.stale = false;
            }

            let mut scene = Scene::new(self.target.width as f32, self.target.height as f32);
            {
                let _stage = Stage::Paint.enter();
                self.carried = self.ui.settle_hover();
                self.ui.paint(&mut scene);
                self.text.end_frame();
            }
            let submission = {
                let _stage = Stage::GpuSubmit.enter();
                self.renderer
                    .render(&self.gpu, &mut self.text, &self.target.view, Color::WHITE, &scene)
            };
            {
                let _stage = Stage::GpuComplete.enter();
                self.gpu.wait(submission);
            }

            recorder.end(frame);
        }
    }
}
