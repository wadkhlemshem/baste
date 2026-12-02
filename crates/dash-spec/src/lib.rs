//! What every version of the dashboard test app shares.
//!
//! - [`spec`]: the layout, colours, texts and data of the app. It is the
//!   `gui-bench` project's spec file, copied unchanged (see `NOTICE`), so the
//!   app here draws what the published benchmark's apps draw.
//! - [`Model`]: the app's state and behaviour, independent of any UI
//!   framework, as `sheet_spec::Model` is for the spreadsheet.

mod model;
// Kept byte for byte as upstream has it, so not formatted or linted here.
#[rustfmt::skip]
#[allow(clippy::all)]
pub mod spec;
pub mod workloads;

pub use model::{Model, Observable};
