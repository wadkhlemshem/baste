//! The engine core: UI code describes the screen as a tree of [`El`]
//! elements, and a retained [`Ui`] tree is patched to match it.
//!
//! State that the screen depends on lives in [`Signal`]s. View code marks
//! candidate boundaries with [`scope`], and the [`Mode`] decides which of
//! them are active: in `Coarse` none are, and any change re-runs the whole
//! view and diffs it, as Elm-style frameworks do; in `Fine` all are, and a
//! change re-runs only the scopes that read what changed.
//!
//! Event handlers are closures that mutate a plain app state of type `S`.

mod element;
mod reactive;
mod ui;

pub use element::{El, Style, column, keyed_column, row, scope, scroll, text};
pub use layout::{Align, Dim, Direction, LayoutStyle, Padding};
pub use reactive::{Runtime, ScopeId, Selector, SelectorKey, Signal};
pub use render::{Border, Color, Rect, Shadow};
pub use ui::{Action, BuildStats, Event, Mode, Ui};
