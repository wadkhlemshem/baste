//! Benchmark harness, independent of any UI framework and of the test app.
//!
//! A [`Script`] is a list of frames on a virtual clock, each with the input
//! events that arrive before it. A [`Driver`] plays a script against one app
//! on one framework, off screen, and brackets each frame with
//! [`Recorder::begin`] and [`Recorder::end`]. Inside a frame the driver marks pipeline stages with
//! [`Stage::enter`], which are ordinary `tracing` spans: [`StageLayer`]
//! collects them for the CSV output and any other layer (Tracy) sees them too.
//!
//! Nothing here reads the wall clock to decide what happens, so a script
//! always produces the same sequence of app states. Only the timings vary.

pub mod alloc;
mod stage;
mod stats;

use std::fmt::Write as _;
use std::time::{Duration, Instant};

pub use stage::{STAGES, Stage, StageLayer};
pub use stats::{BUDGET_60HZ, BUDGET_144HZ, Summary, percentile};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    CursorMoved {
        x: f32,
        y: f32,
    },
    /// Left button, at the last cursor position.
    MouseDown,
    MouseUp,
    /// Wheel scroll in lines; positive moves toward later content.
    Scroll {
        lines: f32,
    },
    Key(Key),
    Resize {
        width: u32,
        height: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Escape,
    Backspace,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    /// Virtual time of the frame.
    pub at: Duration,
    /// Inputs that arrive before the frame, in order.
    pub inputs: Vec<Input>,
    /// Whether the frame counts in the summary. Set-up frames (moving to a
    /// cell before the edit under test, say) are recorded but not counted.
    pub measured: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Script {
    pub frames: Vec<Frame>,
}

/// Interval between scripted frames: 60 Hz.
pub const FRAME_INTERVAL: Duration = Duration::from_nanos(16_666_667);

impl Script {
    pub fn new() -> Self {
        Script::default()
    }

    fn push(&mut self, inputs: Vec<Input>, measured: bool) -> &mut Self {
        let at = FRAME_INTERVAL * self.frames.len() as u32;
        self.frames.push(Frame { at, inputs, measured });
        self
    }

    /// Adds a counted frame, one frame interval after the previous one.
    pub fn frame(&mut self, inputs: impl Into<Vec<Input>>) -> &mut Self {
        self.push(inputs.into(), true)
    }

    /// Adds a frame that is recorded but left out of the summary.
    pub fn setup(&mut self, inputs: impl Into<Vec<Input>>) -> &mut Self {
        self.push(inputs.into(), false)
    }
}

/// A left click at a point: move, press, release.
pub fn click((x, y): (f32, f32)) -> [Input; 3] {
    [Input::CursorMoved { x, y }, Input::MouseDown, Input::MouseUp]
}

/// One app on one framework, playable from a script.
pub trait Driver {
    /// Plays the script, bracketing each frame with [`Recorder::begin`] and
    /// [`Recorder::end`]. A frame runs from handling its inputs until the GPU
    /// has finished drawing it.
    fn run(&mut self, script: &Script, recorder: &mut Recorder);
}

/// Timings of one frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sample {
    pub frame: usize,
    pub at: Duration,
    pub measured: bool,
    /// Time in each stage, indexed like [`STAGES`].
    pub stages: [Duration; STAGES.len()],
    /// Wall time from the first input to GPU completion. With no display and
    /// no vsync this is the end-to-end latency of the frame.
    pub total: Duration,
}

impl Sample {
    /// The total without the wait for the GPU to finish. GPU completion is
    /// reported in coarse steps on some backends, which makes short frames
    /// look noisier than the work the framework did.
    pub fn cpu(&self) -> Duration {
        self.total.saturating_sub(self.stages[Stage::GpuComplete as usize])
    }
}

#[derive(Debug, Default)]
pub struct Recorder {
    pub samples: Vec<Sample>,
    started: Option<Instant>,
}

impl Recorder {
    pub fn new() -> Self {
        Recorder::default()
    }

    /// Starts timing a frame. Stage spans entered on this thread from now
    /// until [`Recorder::end`] belong to it. Requires an installed
    /// [`StageLayer`].
    pub fn begin(&mut self) {
        stage::reset();
        self.started = Some(Instant::now());
    }

    /// Ends the frame started by [`Recorder::begin`] and records it as `frame`.
    pub fn end(&mut self, frame: &Frame) {
        let total = self.started.take().expect("Recorder::end without begin").elapsed();
        self.samples.push(Sample {
            frame: self.samples.len(),
            at: frame.at,
            measured: frame.measured,
            stages: stage::take(),
            total,
        });
    }
}

pub const CSV_HEADER: &str = "workload,run,frame,virtual_ms,measured,input_ns,state_ns,build_ns,layout_ns,paint_ns,gpu_submit_ns,gpu_complete_ns,total_ns";

/// CSV rows for one run of one workload, without the header.
pub fn csv_rows(workload: &str, run: usize, samples: &[Sample]) -> String {
    let mut out = String::new();
    for s in samples {
        let _ = write!(
            out,
            "{workload},{run},{},{:.3},{}",
            s.frame,
            s.at.as_secs_f64() * 1e3,
            s.measured as u8
        );
        for stage in s.stages {
            let _ = write!(out, ",{}", stage.as_nanos());
        }
        let _ = writeln!(out, ",{}", s.total.as_nanos());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing_subscriber::layer::SubscriberExt;

    /// Burns a little time in two stages per frame and logs what it was fed.
    struct FakeDriver {
        seen: Vec<(Duration, Vec<Input>)>,
    }

    impl Driver for FakeDriver {
        fn run(&mut self, script: &Script, recorder: &mut Recorder) {
            for frame in &script.frames {
                recorder.begin();
                {
                    let _stage = Stage::Build.enter();
                    std::thread::sleep(Duration::from_millis(2));
                }
                {
                    let _stage = Stage::Paint.enter();
                    std::thread::sleep(Duration::from_millis(1));
                }
                self.seen.push((frame.at, frame.inputs.clone()));
                recorder.end(frame);
            }
        }
    }

    fn script() -> Script {
        let mut s = Script::new();
        s.setup(click((10.0, 20.0)));
        s.frame([Input::Key(Key::Char('7'))]);
        s.frame([]);
        s
    }

    #[test]
    fn frames_are_spaced_on_the_virtual_clock() {
        let s = script();
        assert_eq!(s.frames[0].at, Duration::ZERO);
        assert_eq!(s.frames[2].at, FRAME_INTERVAL * 2);
        assert!(!s.frames[0].measured && s.frames[1].measured);
    }

    #[test]
    fn a_run_records_stage_times_per_frame_and_replays_identically() {
        let subscriber = tracing_subscriber::registry().with(StageLayer);
        tracing::subscriber::with_default(subscriber, || {
            let mut logs = Vec::new();
            for _ in 0..2 {
                let mut driver = FakeDriver { seen: Vec::new() };
                let mut rec = Recorder::new();
                driver.run(&script(), &mut rec);
                assert_eq!(rec.samples.len(), 3);
                for s in &rec.samples {
                    let build = s.stages[Stage::Build as usize];
                    let paint = s.stages[Stage::Paint as usize];
                    assert!(build >= Duration::from_millis(2), "build {build:?}");
                    assert!(paint >= Duration::from_millis(1) && paint < build + Duration::from_millis(2));
                    assert_eq!(s.stages[Stage::Layout as usize], Duration::ZERO);
                    assert!(s.total >= build + paint);
                }
                logs.push(driver.seen);
            }
            assert_eq!(logs[0], logs[1]);
        });
    }

    #[test]
    fn csv_rows_match_the_header() {
        let sample = Sample {
            frame: 3,
            at: Duration::from_millis(50),
            measured: true,
            stages: [1, 2, 3, 4, 5, 6, 7].map(Duration::from_nanos),
            total: Duration::from_nanos(40),
        };
        let rows = csv_rows("hover", 2, &[sample]);
        assert_eq!(rows, "hover,2,3,50.000,1,1,2,3,4,5,6,7,40\n");
        assert_eq!(rows.trim().split(',').count(), CSV_HEADER.split(',').count());
    }
}
