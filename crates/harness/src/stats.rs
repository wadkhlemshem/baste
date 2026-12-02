use std::time::Duration;

use crate::{STAGES, Sample};

/// Frame budget at 60 Hz.
pub const BUDGET_60HZ: Duration = Duration::from_micros(16_667);
/// Frame budget at 144 Hz.
pub const BUDGET_144HZ: Duration = Duration::from_micros(6_944);

/// Nearest-rank percentile of an ascending slice; `p` in 0..=100.
/// Panics on an empty slice.
pub fn percentile(sorted: &[Duration], p: f64) -> Duration {
    let rank = (p / 100.0 * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

/// Statistics over the measured frames of one or more runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub frames: usize,
    pub p50: Duration,
    pub p95: Duration,
    pub p99: Duration,
    pub max: Duration,
    /// Percentiles of [`Sample::cpu`]: the total without the wait for the GPU.
    pub cpu_p50: Duration,
    pub cpu_p95: Duration,
    pub cpu_p99: Duration,
    /// [`Sample::cpu`] added up over the measured frames.
    pub cpu_sum: Duration,
    /// Frames whose total exceeded the 60 Hz budget.
    pub missed_60hz: usize,
    /// Frames whose total exceeded the 144 Hz budget.
    pub missed_144hz: usize,
    /// Median time per stage, indexed like [`STAGES`].
    pub stage_p50: [Duration; STAGES.len()],
}

impl Summary {
    /// `None` if no sample is marked as measured.
    pub fn of<'a>(samples: impl IntoIterator<Item = &'a Sample>) -> Option<Summary> {
        let measured: Vec<&Sample> = samples.into_iter().filter(|s| s.measured).collect();
        if measured.is_empty() {
            return None;
        }
        let sorted_by = |key: &dyn Fn(&Sample) -> Duration| {
            let mut v: Vec<Duration> = measured.iter().map(|s| key(s)).collect();
            v.sort_unstable();
            v
        };
        let totals = sorted_by(&|s| s.total);
        let cpu = sorted_by(&|s| s.cpu());
        Some(Summary {
            frames: totals.len(),
            p50: percentile(&totals, 50.0),
            p95: percentile(&totals, 95.0),
            p99: percentile(&totals, 99.0),
            max: totals[totals.len() - 1],
            cpu_p50: percentile(&cpu, 50.0),
            cpu_p95: percentile(&cpu, 95.0),
            cpu_p99: percentile(&cpu, 99.0),
            cpu_sum: cpu.iter().sum(),
            missed_60hz: totals.iter().filter(|t| **t > BUDGET_60HZ).count(),
            missed_144hz: totals.iter().filter(|t| **t > BUDGET_144HZ).count(),
            stage_p50: std::array::from_fn(|i| percentile(&sorted_by(&|s| s.stages[i]), 50.0)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Stage;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// A sample whose stages each took `total_ms`, except a 1 ms GPU wait.
    fn sample(total_ms: u64, measured: bool) -> Sample {
        let mut stages = [ms(total_ms); STAGES.len()];
        stages[Stage::GpuComplete as usize] = ms(1);
        Sample {
            frame: 0,
            at: Duration::ZERO,
            measured,
            stages,
            total: ms(total_ms),
        }
    }

    #[test]
    fn percentiles_use_nearest_rank() {
        let v: Vec<Duration> = (1..=100).map(ms).collect();
        assert_eq!(percentile(&v, 50.0), ms(50));
        assert_eq!(percentile(&v, 95.0), ms(95));
        assert_eq!(percentile(&v, 99.0), ms(99));
        assert_eq!(percentile(&v, 100.0), ms(100));
        assert_eq!(percentile(&[ms(7)], 50.0), ms(7));
        assert_eq!(percentile(&[ms(1), ms(2)], 0.0), ms(1));
    }

    #[test]
    fn the_summary_counts_only_measured_frames_and_missed_budgets() {
        let samples = [sample(1, true), sample(7, true), sample(20, true), sample(500, false)];
        let s = Summary::of(&samples).unwrap();
        assert_eq!(s.frames, 3);
        assert_eq!(s.p50, ms(7));
        assert_eq!(s.max, ms(20));
        assert_eq!(s.missed_60hz, 1);
        assert_eq!(s.missed_144hz, 2);
        assert_eq!(s.stage_p50[0], ms(7));
        assert_eq!((s.cpu_p50, s.cpu_p99), (ms(6), ms(19)));
        assert_eq!(s.cpu_sum, ms(25));
        assert_eq!(Summary::of(&[sample(1, false)]), None);
    }
}
