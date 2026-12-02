use std::cell::RefCell;
use std::time::{Duration, Instant};

use tracing::span::{EnteredSpan, Id};
use tracing_subscriber::layer::{Context, Layer};
use tracing_subscriber::registry::LookupSpan;

/// The pipeline stages of a frame, in order. Not every framework separates
/// all of them; a driver documents what it folds together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Routing input events to the app's handlers.
    Input,
    /// Applying the resulting changes to app state.
    State,
    /// Running UI code to describe the screen, and diffing where that is a
    /// separate step.
    Build,
    Layout,
    /// Producing draw commands.
    Paint,
    /// Encoding and submitting GPU work.
    GpuSubmit,
    /// Waiting until the GPU has finished the submitted work.
    GpuComplete,
}

pub const STAGES: [Stage; 7] = [
    Stage::Input,
    Stage::State,
    Stage::Build,
    Stage::Layout,
    Stage::Paint,
    Stage::GpuSubmit,
    Stage::GpuComplete,
];

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Stage::Input => "input",
            Stage::State => "state",
            Stage::Build => "build",
            Stage::Layout => "layout",
            Stage::Paint => "paint",
            Stage::GpuSubmit => "gpu_submit",
            Stage::GpuComplete => "gpu_complete",
        }
    }

    fn from_name(name: &str) -> Option<Stage> {
        STAGES.into_iter().find(|s| s.name() == name)
    }

    /// Enters the stage's span; the stage ends when the guard is dropped.
    /// A stage may be entered several times in a frame; the times add up.
    pub fn enter(self) -> EnteredSpan {
        // `info_span!` needs a literal name, hence one arm per stage.
        match self {
            Stage::Input => tracing::info_span!("input"),
            Stage::State => tracing::info_span!("state"),
            Stage::Build => tracing::info_span!("build"),
            Stage::Layout => tracing::info_span!("layout"),
            Stage::Paint => tracing::info_span!("paint"),
            Stage::GpuSubmit => tracing::info_span!("gpu_submit"),
            Stage::GpuComplete => tracing::info_span!("gpu_complete"),
        }
        .entered()
    }
}

#[derive(Default)]
struct Collected {
    totals: [Duration; STAGES.len()],
    /// Start times of the stage spans currently entered, innermost last.
    open: Vec<Instant>,
}

thread_local! {
    static COLLECTED: RefCell<Collected> = RefCell::default();
}

pub(crate) fn reset() {
    COLLECTED.with_borrow_mut(|c| *c = Collected::default());
}

pub(crate) fn take() -> [Duration; STAGES.len()] {
    COLLECTED.with_borrow(|c| c.totals)
}

/// A `tracing` layer that adds up, per thread, the time spent in spans named
/// after a [`Stage`]. Other spans are ignored.
pub struct StageLayer;

fn stage_of<S: tracing::Subscriber + for<'a> LookupSpan<'a>>(id: &Id, ctx: &Context<'_, S>) -> Option<Stage> {
    Stage::from_name(ctx.metadata(id)?.name())
}

impl<S: tracing::Subscriber + for<'a> LookupSpan<'a>> Layer<S> for StageLayer {
    fn on_enter(&self, id: &Id, ctx: Context<'_, S>) {
        if stage_of(id, &ctx).is_some() {
            COLLECTED.with_borrow_mut(|c| c.open.push(Instant::now()));
        }
    }

    fn on_exit(&self, id: &Id, ctx: Context<'_, S>) {
        let now = Instant::now();
        if let Some(stage) = stage_of(id, &ctx) {
            COLLECTED.with_borrow_mut(|c| {
                if let Some(start) = c.open.pop() {
                    c.totals[stage as usize] += now - start;
                }
            });
        }
    }
}
