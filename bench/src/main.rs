//! Runs the benchmark workloads and stores the results.
//!
//! Each invocation writes a directory under `bench/results/` named
//! `<commit>_<machine>_<mode>_<UTC time>` with:
//!
//! - `frames.csv`: one row per frame per run, with per-stage timings
//! - `summary.csv`: one row per workload over the counted frames of all runs.
//!   The `cpu_*` columns leave out the wait for the GPU to finish
//! - `meta.json`: commit, machine, mode, parameters, and creation, teardown
//!   and memory figures per grid variant

use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use clap::{Parser, ValueEnum};
use dashboard::DashDriver;
use dashboard_iced::IcedDashDriver;
use harness::{Driver, Recorder, STAGES, Sample, Script, StageLayer, Summary, alloc, percentile};
use serde::Serialize;
use sheet_spec::Config;
use sheet_spec::workloads;
use spreadsheet::EngineDriver;
use spreadsheet_iced::IcedDriver;
use tracing_subscriber::layer::SubscriberExt;

#[global_allocator]
static ALLOCATOR: alloc::Counting = alloc::Counting;

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Grid {
    /// Only the rows on screen are built.
    Virtualized,
    /// Every row is built.
    Full,
    Both,
}

#[derive(Parser)]
#[command(about = "Runs the spreadsheet benchmark workloads and stores the results")]
struct Args {
    /// Runs per workload, each on a freshly created app.
    #[arg(long, default_value_t = 5)]
    runs: usize,
    /// Rows per sheet.
    #[arg(long, default_value_t = 3000)]
    rows: usize,
    /// The test app to run.
    #[arg(long, value_enum, default_value = "spreadsheet")]
    app: App,
    #[arg(long, value_enum, default_value = "iced")]
    mode: Mode,
    #[arg(long, value_enum, default_value = "both")]
    grid: Grid,
    /// Only run workloads whose name contains one of these, separated by commas.
    #[arg(long)]
    filter: Option<String>,
    /// Instead of the usual workloads, run the edit workload at each of these
    /// fan-outs (cells changed per edit), separated by commas.
    #[arg(long, value_delimiter = ',')]
    fanouts: Vec<usize>,
    /// Where result directories are created.
    #[arg(long, default_value = concat!(env!("CARGO_MANIFEST_DIR"), "/results"))]
    out: PathBuf,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum App {
    /// The spreadsheet: the number of cells an edit changes is a parameter.
    Spreadsheet,
    /// The gui-bench dashboard. `--grid` and `--fanouts` do not apply.
    Dashboard,
}

/// The implementation under test.
#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Mode {
    /// The Iced version of the app: the external reference.
    Iced,
    /// The engine with every candidate boundary merged: any change re-runs
    /// and diffs the whole view.
    Coarse,
    /// The engine with every candidate boundary split: a change re-runs only
    /// the scopes that read what changed.
    Fine,
    /// The engine with candidates split down to one level of nesting and
    /// merged below it: a fixed configuration between the two.
    Split1,
    /// Split down to two levels.
    Split2,
    /// Split down to three levels.
    Split3,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::Iced => "iced",
            Mode::Coarse => "coarse",
            Mode::Fine => "fine",
            Mode::Split1 => "split1",
            Mode::Split2 => "split2",
            Mode::Split3 => "split3",
        }
    }

    /// The engine mode, or `None` for Iced.
    fn engine(self) -> Option<spreadsheet::Mode> {
        Some(match self {
            Mode::Iced => return None,
            Mode::Coarse => spreadsheet::Mode::Coarse,
            Mode::Fine => spreadsheet::Mode::Fine,
            Mode::Split1 => spreadsheet::Mode::SplitToDepth(1),
            Mode::Split2 => spreadsheet::Mode::SplitToDepth(2),
            Mode::Split3 => spreadsheet::Mode::SplitToDepth(3),
        })
    }
}

/// What the runner needs from an implementation besides playing scripts.
trait Subject: Driver {
    /// GPU adapter name and backend.
    fn gpu(&self) -> String;
    /// What memory is counted per: cells the spreadsheet builds, or the
    /// elements the dashboard's spec counts.
    fn elements(&self) -> usize;
    /// Drops what the framework retains for the interface between frames.
    fn drop_ui(&mut self);
}

impl Subject for IcedDriver {
    fn gpu(&self) -> String {
        IcedDriver::gpu(self).to_owned()
    }
    fn elements(&self) -> usize {
        self.model().built_cells()
    }
    fn drop_ui(&mut self) {
        IcedDriver::drop_ui(self);
    }
}

impl Subject for EngineDriver {
    fn gpu(&self) -> String {
        EngineDriver::gpu(self).to_owned()
    }
    fn elements(&self) -> usize {
        self.model().built_cells()
    }
    fn drop_ui(&mut self) {
        EngineDriver::drop_ui(self);
    }
}

impl Subject for DashDriver {
    fn gpu(&self) -> String {
        DashDriver::gpu(self).to_owned()
    }
    fn elements(&self) -> usize {
        dashboard::spec_elements(self.model().rows())
    }
    fn drop_ui(&mut self) {
        DashDriver::drop_ui(self);
    }
}

impl Subject for IcedDashDriver {
    fn gpu(&self) -> String {
        IcedDashDriver::gpu(self).to_owned()
    }
    fn elements(&self) -> usize {
        dashboard::spec_elements(self.model().rows())
    }
    fn drop_ui(&mut self) {
        IcedDashDriver::drop_ui(self);
    }
}

/// Makes a fresh instance of the app under test.
type Make = Box<dyn Fn() -> Box<dyn Subject>>;

/// One workload: its script and the app it runs against.
struct Job {
    name: String,
    script: Script,
    make: Make,
}

#[derive(Serialize)]
struct Machine {
    cpu: String,
    os: &'static str,
    arch: &'static str,
    gpu: String,
}

/// Creation, teardown and memory for one grid variant.
#[derive(Serialize)]
struct Lifecycle {
    grid: &'static str,
    /// Cells the spreadsheet builds, or elements the dashboard's spec counts.
    cells: usize,
    /// Building, laying out and drawing the whole interface from nothing.
    first_frame_ms: f64,
    /// Dropping what the framework retains for the interface between frames.
    teardown_ms: f64,
    /// Heap bytes still held after the first frame, per cell. Includes
    /// renderer caches filled by that frame, such as the glyph atlas.
    retained_bytes_per_cell: f64,
    /// Peak heap bytes during the first frame, per cell.
    peak_bytes_per_cell: f64,
}

#[derive(Serialize)]
struct Meta {
    commit: String,
    /// The working tree had uncommitted changes outside `bench/results`.
    dirty: bool,
    /// The app, `spreadsheet` or `dashboard`.
    app: &'static str,
    mode: String,
    machine: Machine,
    utc: String,
    rows: usize,
    runs: usize,
    filter: Option<String>,
    /// The fan-outs of a fan-out sweep; empty for the usual workloads.
    fanouts: Vec<usize>,
    lifecycle: Vec<Lifecycle>,
}

fn command(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn cpu_name() -> String {
    command("sysctl", &["-n", "machdep.cpu.brand_string"])
        .or_else(|| {
            let info = std::fs::read_to_string("/proc/cpuinfo").ok()?;
            let line = info.lines().find(|l| l.starts_with("model name"))?;
            Some(line.split_once(':')?.1.trim().to_owned())
        })
        .unwrap_or_else(|| "unknown-cpu".into())
}

fn slug(text: &str) -> String {
    let lowered: String = text
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect();
    lowered.split_whitespace().collect::<Vec<_>>().join("-")
}

/// `YYYYMMDD-HHMMSS` in UTC.
fn utc_stamp(since_epoch: Duration) -> String {
    let secs = since_epoch.as_secs();
    // Civil date from a day count (Howard Hinnant's algorithm).
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + (month <= 2) as i64;
    let rem = secs % 86_400;
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

fn lifecycle(grid: &'static str, make: &Make) -> Lifecycle {
    let mut driver = make();
    let mut one_frame = Script::new();
    one_frame.frame([]);

    let before = alloc::live_bytes();
    alloc::reset_peak();
    let start = Instant::now();
    driver.run(&one_frame, &mut Recorder::new());
    let first_frame = start.elapsed();
    let peak = alloc::peak_bytes().saturating_sub(before);
    let retained = alloc::live_bytes().saturating_sub(before);

    let start = Instant::now();
    driver.drop_ui();
    let teardown = start.elapsed();

    let cells = driver.elements();
    Lifecycle {
        grid,
        cells,
        first_frame_ms: ms(first_frame),
        teardown_ms: ms(teardown),
        retained_bytes_per_cell: retained as f64 / cells as f64,
        peak_bytes_per_cell: peak as f64 / cells as f64,
    }
}

/// The spreadsheet's workloads and the app instances to measure creation on.
fn spreadsheet_jobs(args: &Args) -> (Vec<Job>, Vec<(&'static str, Make)>) {
    let mode = args.mode;
    let make = move |config: Config| -> Make {
        Box::new(move || match mode.engine() {
            Some(engine) => Box::new(EngineDriver::new(config, engine)) as Box<dyn Subject>,
            None => Box::new(IcedDriver::new(config)),
        })
    };
    let grids: &[bool] = match args.grid {
        Grid::Virtualized => &[true],
        Grid::Full => &[false],
        Grid::Both => &[true, false],
    };
    let jobs = grids
        .iter()
        .flat_map(|&virtualized| {
            if args.fanouts.is_empty() {
                workloads::all(args.rows, virtualized)
            } else {
                workloads::fanout_sweep(args.rows, virtualized, &args.fanouts)
            }
        })
        .map(|w| Job {
            name: w.name,
            script: w.script,
            make: make(w.config),
        })
        .collect();
    let probes = grids
        .iter()
        .map(|&virtualized| {
            let config = workloads::all(args.rows, virtualized).remove(0).config;
            (if virtualized { "virt" } else { "full" }, make(config))
        })
        .collect();
    (jobs, probes)
}

/// The dashboard's workloads and the app instance to measure creation on.
fn dashboard_jobs(args: &Args) -> (Vec<Job>, Vec<(&'static str, Make)>) {
    let (mode, rows) = (args.mode, args.rows);
    let make = move || -> Make {
        Box::new(move || match mode.engine() {
            Some(engine) => Box::new(DashDriver::new(rows, engine)) as Box<dyn Subject>,
            None => Box::new(IcedDashDriver::new(rows)),
        })
    };
    let jobs = dash_spec::workloads::all()
        .into_iter()
        .map(|w| Job {
            name: w.name,
            script: w.script,
            make: make(),
        })
        .collect();
    (jobs, vec![("dash", make())])
}

fn main() -> std::io::Result<()> {
    let args = Args::parse();
    let subscriber = tracing_subscriber::registry().with(StageLayer);
    #[cfg(feature = "tracy")]
    let subscriber = subscriber.with(tracing_tracy::TracyLayer::default());
    tracing::subscriber::set_global_default(subscriber).expect("no other subscriber is installed");

    let (jobs, probes) = match args.app {
        App::Spreadsheet => spreadsheet_jobs(&args),
        App::Dashboard => dashboard_jobs(&args),
    };
    let workloads: Vec<Job> = jobs
        .into_iter()
        .filter(|job| {
            args.filter
                .as_ref()
                .is_none_or(|f| f.split(',').any(|part| job.name.contains(part)))
        })
        .collect();
    // Result directories of the spreadsheet keep their earlier names.
    let mode = match args.app {
        App::Spreadsheet => args.mode.name().to_owned(),
        App::Dashboard => format!("dashboard-{}", args.mode.name()),
    };

    // Runs are interleaved: every workload once, then every workload again.
    // A stretch of minutes in which the machine is slower then touches one
    // run of many workloads instead of every run of a few.
    let mut gpu = String::new();
    let mut runs: Vec<Vec<Vec<Sample>>> = workloads.iter().map(|_| Vec::new()).collect();
    for run in 0..args.runs {
        for (workload, runs) in workloads.iter().zip(&mut runs) {
            let mut driver = (workload.make)();
            let mut recorder = Recorder::new();
            driver.run(&workload.script, &mut recorder);
            gpu = driver.gpu();
            runs.push(recorder.samples);
        }
        eprintln!("run {} of {} done", run + 1, args.runs);
    }

    let mut frames_csv = format!("{}\n", harness::CSV_HEADER);
    let mut summary_csv = String::from(
        "workload,frames,p50_ms,p95_ms,p99_ms,max_ms,cpu_p50_ms,cpu_p95_ms,cpu_p99_ms,\
         cpu_sum_per_run_ms,missed_60hz,missed_144hz,run_p50_spread_pct,run_cpu_p50_spread_pct",
    );
    for stage in STAGES {
        let _ = write!(summary_csv, ",{}_p50_ms", stage.name());
    }
    summary_csv.push('\n');

    println!(
        "{:<26} {:>6} {:>8} {:>8} {:>8} {:>8} {:>8} {:>6} {:>6} {:>7} {:>7}",
        "workload", "frames", "p50 ms", "p95 ms", "p99 ms", "cpu p50", "cpu p95", ">16.7", ">6.9", "sprd%", "cpu s%"
    );
    for (workload, runs) in workloads.iter().zip(&runs) {
        for (run, samples) in runs.iter().enumerate() {
            frames_csv.push_str(&harness::csv_rows(&workload.name, run, samples));
        }
        let per_run: Vec<Summary> = runs
            .iter()
            .map(|samples| Summary::of(samples).expect("every workload has counted frames"))
            .collect();
        // How far apart the runs' medians are, relative to their median.
        let spread = |key: &dyn Fn(&Summary) -> Duration| {
            let mut medians: Vec<Duration> = per_run.iter().map(key).collect();
            medians.sort_unstable();
            (ms(medians[medians.len() - 1]) - ms(medians[0])) / ms(percentile(&medians, 50.0)) * 100.0
        };
        let (spread, cpu_spread) = (spread(&|s| s.p50), spread(&|s| s.cpu_p50));
        let s = Summary::of(runs.iter().flatten()).expect("every workload has counted frames");
        println!(
            "{:<26} {:>6} {:>8.3} {:>8.3} {:>8.3} {:>8.3} {:>8.3} {:>6} {:>6} {:>7.1} {:>7.1}",
            workload.name,
            s.frames,
            ms(s.p50),
            ms(s.p95),
            ms(s.p99),
            ms(s.cpu_p50),
            ms(s.cpu_p95),
            s.missed_60hz,
            s.missed_144hz,
            spread,
            cpu_spread
        );
        let _ = write!(
            summary_csv,
            "{},{},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{},{},{:.2},{:.2}",
            workload.name,
            s.frames,
            ms(s.p50),
            ms(s.p95),
            ms(s.p99),
            ms(s.max),
            ms(s.cpu_p50),
            ms(s.cpu_p95),
            ms(s.cpu_p99),
            ms(s.cpu_sum) / runs.len() as f64,
            s.missed_60hz,
            s.missed_144hz,
            spread,
            cpu_spread
        );
        for stage in s.stage_p50 {
            let _ = write!(summary_csv, ",{:.4}", ms(stage));
        }
        summary_csv.push('\n');
    }

    let lifecycle: Vec<Lifecycle> = probes.iter().map(|(grid, make)| lifecycle(grid, make)).collect();
    println!();
    for l in &lifecycle {
        println!(
            "{}: {} cells, first frame {:.1} ms, teardown {:.2} ms, {:.0} bytes/cell retained, {:.0} peak",
            l.grid, l.cells, l.first_frame_ms, l.teardown_ms, l.retained_bytes_per_cell, l.peak_bytes_per_cell
        );
    }

    let commit = command("git", &["rev-parse", "--short", "HEAD"]).unwrap_or_else(|| "nocommit".into());
    let dirty = command("git", &["status", "--porcelain", "--", ".", ":!bench/results"]).is_none_or(|s| !s.is_empty());
    let cpu = cpu_name();
    let utc = utc_stamp(SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default());
    let dir = args.out.join(format!(
        "{commit}{}_{}-{}_{mode}_{utc}",
        if dirty { "-dirty" } else { "" },
        slug(&cpu),
        std::env::consts::OS
    ));
    let meta = Meta {
        commit,
        dirty,
        app: match args.app {
            App::Spreadsheet => "spreadsheet",
            App::Dashboard => "dashboard",
        },
        mode,
        machine: Machine {
            cpu,
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            gpu,
        },
        utc,
        rows: args.rows,
        runs: args.runs,
        filter: args.filter,
        fanouts: args.fanouts,
        lifecycle,
    };
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("frames.csv"), frames_csv)?;
    std::fs::write(dir.join("summary.csv"), summary_csv)?;
    std::fs::write(
        dir.join("meta.json"),
        serde_json::to_string_pretty(&meta).expect("plain data serializes") + "\n",
    )?;
    println!("\nresults: {}", dir.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_stamps_are_calendar_dates() {
        assert_eq!(utc_stamp(Duration::ZERO), "19700101-000000");
        assert_eq!(utc_stamp(Duration::from_secs(951_782_400)), "20000229-000000");
        assert_eq!(utc_stamp(Duration::from_secs(1_796_230_923)), "20261202-170203");
    }

    #[test]
    fn slugs_are_safe_in_file_names() {
        assert_eq!(slug("Apple M1 Max"), "apple-m1-max");
        assert_eq!(
            slug("13th Gen Intel(R) Core(TM) i9-13900K"),
            "13th-gen-intel-r-core-tm-i9-13900k"
        );
    }
}
