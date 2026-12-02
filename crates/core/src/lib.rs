//! The engine core: UI code describes the screen as a tree of [`El`]
//! elements, and a retained [`Ui`] tree is patched to match it.
//!
//! This is the `coarse` mode of the engine and, so far, the only one: the
//! whole view is re-run after any change and diffed against the retained
//! tree, as Elm-style frameworks do. Signals, scopes and the other modes
//! build on this in later milestones.
//!
//! App state is a plain value of type `S`. Event handlers are closures that
//! mutate it.

mod element;
mod reactive;
mod ui;

pub use element::{El, Style, column, keyed_column, row, scroll, text};
pub use layout::{Dim, Direction, LayoutStyle};
pub use reactive::{Runtime, ScopeId, Selector, Signal};
pub use render::{Border, Color, Rect};
pub use ui::{Action, BuildStats, Event, Ui};
