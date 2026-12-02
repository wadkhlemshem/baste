//! Plays a harness script against the dashboard off screen. The stages map
//! onto the engine as in the spreadsheet's driver.
//!
//! Key presses go straight to the model, and every frame moves the model's
//! clock to the frame's virtual time, which drives the live values and the
//! spinner.

use std::rc::Rc;

use baste_core::{Action, Event, Mode, Runtime, Ui};
use dash_spec::Model;
use dash_spec::spec;
use harness::{Driver, Input, Recorder, Script, Stage};
use render::{Color, Gpu, OffscreenTarget, Renderer, Scene, TextSystem};

use crate::{Dash, Store, view};

pub struct DashDriver {
    dash: Dash,
    store: Rc<Store>,
    rt: Runtime,
    ui: Ui<Dash>,
    text: TextSystem,
    gpu: Gpu,
    renderer: Renderer,
    target: OffscreenTarget,
}

impl DashDriver {
    /// A dashboard with `rows` orders and messages. Panics if no GPU adapter
    /// is available.
    pub fn new(rows: usize, mode: Mode) -> Self {
        let gpu = Gpu::headless();
        let dash = Dash {
            model: Model::new(rows),
            now: Default::default(),
        };
        let mut rt = Runtime::new();
        let store = Store::new(&dash.model, &mut rt);
        let (width, height) = (spec::WINDOW.0 as u32, spec::WINDOW.1 as u32);
        let mut ui = Ui::new(spec::WINDOW.0, spec::WINDOW.1, mode);
        ui.mount(&mut rt, view(store.clone()));
        let mut text = TextSystem::new();
        // The dashboard sets text in three weights.
        text.use_family_with_weights();
        DashDriver {
            dash,
            store,
            rt,
            ui,
            text,
            renderer: Renderer::new(&gpu, render::FORMAT),
            target: OffscreenTarget::new(&gpu, width, height),
            gpu,
        }
    }

    pub fn model(&self) -> &Model {
        &self.dash.model
    }

    /// GPU adapter name and backend, for the run's machine description.
    pub fn gpu(&self) -> &str {
        &self.gpu.description
    }

    /// Nodes in the retained tree.
    pub fn nodes(&self) -> usize {
        self.ui.len()
    }

    /// Split scopes in the retained tree.
    pub fn scopes(&self) -> usize {
        self.ui.scopes()
    }

    /// Drops the retained tree. The next run rebuilds it from nothing.
    pub fn drop_ui(&mut self) {
        self.ui.clear(&mut self.rt);
    }

    /// RGBA pixels of the last frame drawn.
    pub fn screenshot(&self) -> Vec<u8> {
        self.target.read_pixels(&self.gpu)
    }

    /// The size of the last frame drawn.
    pub fn size(&self) -> (u32, u32) {
        (self.target.width, self.target.height)
    }

    /// Runs dirty scopes, then lays out whatever that changed.
    fn refresh(&mut self) {
        {
            let _stage = Stage::Build.enter();
            self.ui.update(&mut self.rt, &mut self.text);
        }
        let _stage = Stage::Layout.enter();
        self.ui.layout(&mut self.text);
    }
}

impl Driver for DashDriver {
    fn run(&mut self, script: &Script, recorder: &mut Recorder) {
        // The interface exists before the first event arrives.
        self.refresh();

        for frame in &script.frames {
            recorder.begin();

            let mut actions: Vec<Action<Dash>> = Vec::new();
            let mut keys = Vec::new();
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
                            keys.push(key);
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
                self.dash.now = frame.at;
                self.dash.model.advance(frame.at);
                for key in keys {
                    self.dash.model.key(key);
                }
                if let Some((width, height)) = resized {
                    self.ui.resize(width as f32, height as f32);
                    self.target = OffscreenTarget::new(&self.gpu, width, height);
                }
                for action in actions {
                    action.run(&mut self.dash);
                }
                self.store.sync(&self.dash.model, &mut self.rt);
            }

            self.refresh();

            let mut scene = Scene::new(self.target.width as f32, self.target.height as f32);
            {
                let _stage = Stage::Paint.enter();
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
