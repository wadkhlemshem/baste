//! Elements: the short-lived description of the screen that view code builds.

use std::any::Any;
use std::rc::Rc;

use layout::{Align, Dim, Direction, LayoutStyle, Padding};
use render::{Border, Color, Shadow, TextStyle};

use crate::reactive::Runtime;

pub(crate) type Handler<S> = Rc<dyn Fn(&mut S)>;
pub(crate) type ScrollHandler<S> = Rc<dyn Fn(&mut S, f32)>;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Style {
    pub layout: LayoutStyle,
    pub background: Option<Color>,
    /// The background while the cursor is over the element, if it differs.
    pub hover_background: Option<Color>,
    pub border: Option<Border>,
    /// Corner radii: top-left, top-right, bottom-right, bottom-left.
    pub radii: [f32; 4],
    pub shadow: Option<Shadow>,
    /// Turned about its centre by this many turns. Only the element's own
    /// box turns, not its children.
    pub rotation: f32,
}

pub(crate) enum Kind<S> {
    /// Children matched to the previous build by position.
    Children(Vec<El<S>>),
    /// Children matched to the previous build by key.
    Keyed(Vec<(u64, El<S>)>),
    Text {
        text: Rc<str>,
        style: TextStyle,
        color: Color,
        wrap: bool,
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
            style: TextStyle::new(16.0),
            color: Color::BLACK,
            wrap: false,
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

    /// Padding on the left and right, and on the top and bottom.
    pub fn padding(self, horizontal: f32, vertical: f32) -> Self {
        self.padding_each(horizontal, vertical, horizontal, vertical)
    }

    /// Padding on each side.
    pub fn padding_each(mut self, left: f32, top: f32, right: f32, bottom: f32) -> Self {
        self.style.layout.padding = Padding {
            left,
            top,
            right,
            bottom,
        };
        self
    }

    /// Space between neighbouring children.
    pub fn gap(mut self, pixels: f32) -> Self {
        self.style.layout.gap = pixels;
        self
    }

    /// Where children sit along the direction they are laid out in.
    pub fn justify(mut self, justify: Align) -> Self {
        self.style.layout.justify = justify;
        self
    }

    /// Where children sit across the direction they are laid out in.
    pub fn align(mut self, align: Align) -> Self {
        self.style.layout.align = align;
        self
    }

    /// Children in the middle, both along and across.
    pub fn center(self) -> Self {
        self.justify(Align::Center).align(Align::Center)
    }

    /// Takes a share of the parent's spare space along the parent's
    /// direction. Siblings that grow split it in proportion to their shares.
    pub fn grow(mut self, share: f32) -> Self {
        self.style.layout.grow = share;
        self
    }

    /// Takes all the width the parent has left, and the height of its content.
    pub fn fill_width(mut self) -> Self {
        self.style.layout.width = Dim::Fill;
        self
    }

    /// Takes the element out of the flow and places it at an offset from its
    /// parent's top-left corner. Later siblings are drawn over earlier ones.
    pub fn absolute(mut self, x: f32, y: f32) -> Self {
        self.style.layout.absolute = Some((x, y));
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

    /// The same radius at every corner. Half the size or more gives a
    /// circle or a pill.
    pub fn radius(mut self, radius: f32) -> Self {
        self.style.radii = [radius; 4];
        self
    }

    /// A radius per corner: top-left, top-right, bottom-right, bottom-left.
    pub fn radii(mut self, radii: [f32; 4]) -> Self {
        self.style.radii = radii;
        self
    }

    pub fn shadow(mut self, shadow: Shadow) -> Self {
        self.style.shadow = Some(shadow);
        self
    }

    /// Turns the element's own box about its centre, in turns.
    pub fn rotation(mut self, turns: f32) -> Self {
        self.style.rotation = turns;
        self
    }

    /// The background while the cursor is over the element. This is the
    /// engine's doing, with no handler and no rebuild: only the next paint
    /// differs.
    pub fn hover_background(mut self, color: Color) -> Self {
        self.style.hover_background = Some(color);
        self
    }

    /// Font size in pixels, with the default line height for that size.
    /// Only affects text elements.
    pub fn size(mut self, pixels: f32) -> Self {
        if let Kind::Text { style, .. } = &mut self.kind {
            *style = TextStyle {
                weight: style.weight,
                ..TextStyle::new(pixels)
            };
        }
        self
    }

    /// Font weight: 400 is regular, 600 semibold, 700 bold. Only affects
    /// text elements.
    pub fn weight(mut self, weight: u16) -> Self {
        if let Kind::Text { style, .. } = &mut self.kind {
            style.weight = weight;
        }
        self
    }

    pub fn semibold(self) -> Self {
        self.weight(600)
    }

    pub fn bold(self) -> Self {
        self.weight(700)
    }

    /// The height of a line in pixels. Call after [`El::size`], which sets
    /// the default for its size. Only affects text elements.
    pub fn line_height(mut self, pixels: f32) -> Self {
        if let Kind::Text { style, .. } = &mut self.kind {
            style.line_height = pixels;
        }
        self
    }

    /// Breaks the text into lines that fit the width it is given, instead of
    /// keeping it on one line. Only affects text elements.
    pub fn wrap(mut self) -> Self {
        if let Kind::Text { wrap, .. } = &mut self.kind {
            *wrap = true;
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
