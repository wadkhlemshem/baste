//! Elements: the short-lived description of the screen that view code builds.

use std::any::Any;
use std::rc::Rc;

use layout::{Dim, Direction, LayoutStyle};
use render::{Border, Color};

use crate::reactive::Runtime;

pub(crate) type Handler<S> = Rc<dyn Fn(&mut S)>;
pub(crate) type ScrollHandler<S> = Rc<dyn Fn(&mut S, f32)>;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Style {
    pub layout: LayoutStyle,
    pub background: Option<Color>,
    pub border: Option<Border>,
    pub radius: f32,
}

pub(crate) enum Kind<S> {
    /// Children matched to the previous build by position.
    Children(Vec<El<S>>),
    /// Children matched to the previous build by key.
    Keyed(Vec<(u64, El<S>)>),
    Text {
        text: Rc<str>,
        size: f32,
        color: Color,
    },
    /// One child that may be taller than this element, scrolled by the wheel.
    Scroll(Box<El<S>>),
    /// A candidate boundary: a function that produces the element.
    Scope(ScopeEl<S>),
}

/// A candidate boundary: the values its view depends on besides signals,
/// and the view. One allocation holds both; a profile of `coarse` mode showed
/// about half of the build stage in the allocator, and a candidate per cell
/// used to cost two allocations.
pub(crate) trait ScopeObj<S> {
    fn deps(&self) -> &dyn Any;
    /// Whether `other` depends on equal values, so that an existing scope
    /// need not run again for it.
    fn same_deps(&self, other: &dyn ScopeObj<S>) -> bool;
    fn view(&self, rt: &mut Runtime) -> El<S>;
}

struct ScopeDef<D, F> {
    deps: D,
    view: F,
}

impl<S, D: PartialEq + 'static, F: Fn(&mut Runtime, &D) -> El<S>> ScopeObj<S> for ScopeDef<D, F> {
    fn deps(&self) -> &dyn Any {
        &self.deps
    }

    fn same_deps(&self, other: &dyn ScopeObj<S>) -> bool {
        other.deps().downcast_ref::<D>() == Some(&self.deps)
    }

    fn view(&self, rt: &mut Runtime) -> El<S> {
        (self.view)(rt, &self.deps)
    }
}

pub(crate) type ScopeEl<S> = Box<dyn ScopeObj<S>>;

/// One element: part of the short-lived description of the screen.
pub struct El<S> {
    pub(crate) kind: Kind<S>,
    pub(crate) style: Style,
    pub(crate) on_press: Option<Handler<S>>,
    pub(crate) on_enter: Option<Handler<S>>,
    pub(crate) on_scroll: Option<ScrollHandler<S>>,
}

fn element<S>(kind: Kind<S>, direction: Direction) -> El<S> {
    let layout = LayoutStyle {
        direction,
        ..LayoutStyle::default()
    };
    El {
        kind,
        style: Style {
            layout,
            ..Style::default()
        },
        on_press: None,
        on_enter: None,
        on_scroll: None,
    }
}

/// Children side by side.
pub fn row<S>(children: impl IntoIterator<Item = El<S>>) -> El<S> {
    element(Kind::Children(children.into_iter().collect()), Direction::Row)
}

/// Children stacked top to bottom.
pub fn column<S>(children: impl IntoIterator<Item = El<S>>) -> El<S> {
    element(Kind::Children(children.into_iter().collect()), Direction::Column)
}

/// Children stacked top to bottom, each with a key that is unique among them.
/// A child keeps its retained node when its key appears again in the next
/// build, wherever it has moved to. Lists whose items move must use this.
pub fn keyed_column<S>(children: impl IntoIterator<Item = (u64, El<S>)>) -> El<S> {
    element(Kind::Keyed(children.into_iter().collect()), Direction::Column)
}

/// One line of text, 16 pixels and black unless changed. The text is shared,
/// not copied, when it is already an `Rc<str>`.
pub fn text<S>(text: impl Into<Rc<str>>) -> El<S> {
    element(
        Kind::Text {
            text: text.into(),
            size: 16.0,
            color: Color::BLACK,
        },
        Direction::Column,
    )
}

/// A viewport onto `child`, which may be taller than it. The wheel scrolls
/// it; the scroll position is kept by the engine, not by the app.
pub fn scroll<S>(child: El<S>) -> El<S> {
    let mut el = element(Kind::Scroll(Box::new(child)), Direction::Column);
    el.style.layout.scroll = true;
    el
}

/// A candidate boundary around the element that `view` returns.
///
/// Whether the boundary is active is the engine's choice, not the caller's.
/// Merged, `view` simply runs as part of the scope around it. Split, the
/// boundary subscribes to the signals `view` reads and runs again by itself
/// when one changes; when the scope around it runs again, an existing split
/// boundary is left alone unless `deps` differs from last time.
///
/// So `view` must depend on nothing but `deps` and signals. It must return an
/// ordinary element, not another `scope`, and styling or handlers go on that
/// element: builder methods called on the result of `scope` have no effect.
pub fn scope<S: 'static, D: PartialEq + 'static>(deps: D, view: impl Fn(&mut Runtime, &D) -> El<S> + 'static) -> El<S> {
    element(Kind::Scope(Box::new(ScopeDef { deps, view })), Direction::Column)
}

impl<S> El<S> {
    pub fn width(mut self, pixels: f32) -> Self {
        self.style.layout.width = Dim::Px(pixels);
        self
    }

    pub fn height(mut self, pixels: f32) -> Self {
        self.style.layout.height = Dim::Px(pixels);
        self
    }

    /// Takes all the width and height the parent has left.
    pub fn fill(mut self) -> Self {
        self.style.layout.width = Dim::Fill;
        self.style.layout.height = Dim::Fill;
        self
    }

    pub fn padding(mut self, horizontal: f32, vertical: f32) -> Self {
        self.style.layout.padding = (horizontal, vertical);
        self
    }

    pub fn background(mut self, color: impl Into<Option<Color>>) -> Self {
        self.style.background = color.into();
        self
    }

    pub fn border(mut self, width: f32, color: Color) -> Self {
        self.style.border = Some(Border { width, color });
        self
    }

    pub fn radius(mut self, radius: f32) -> Self {
        self.style.radius = radius;
        self
    }

    /// Font size in pixels. Only affects text elements.
    pub fn size(mut self, pixels: f32) -> Self {
        if let Kind::Text { size, .. } = &mut self.kind {
            *size = pixels;
        }
        self
    }

    /// Text colour. Only affects text elements.
    pub fn color(mut self, value: Color) -> Self {
        if let Kind::Text { color, .. } = &mut self.kind {
            *color = value;
        }
        self
    }

    /// Runs when the left button goes down over this element or a descendant
    /// that does not handle presses itself.
    pub fn on_press(mut self, handler: impl Fn(&mut S) + 'static) -> Self {
        self.on_press = Some(Rc::new(handler));
        self
    }

    /// Runs when the cursor moves onto this element from outside it.
    pub fn on_enter(mut self, handler: impl Fn(&mut S) + 'static) -> Self {
        self.on_enter = Some(Rc::new(handler));
        self
    }

    /// Runs when the wheel turns over this element, with the number of lines;
    /// positive is toward later content.
    pub fn on_scroll(mut self, handler: impl Fn(&mut S, f32) + 'static) -> Self {
        self.on_scroll = Some(Rc::new(handler));
        self
    }
}
