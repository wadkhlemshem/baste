//! Elements: the short-lived description of the screen that view code builds.

use std::rc::Rc;

use layout::{Dim, Direction, LayoutStyle};
use render::{Border, Color};

pub(crate) type Handler<S> = Rc<dyn Fn(&mut S)>;
pub(crate) type ScrollHandler<S> = Rc<dyn Fn(&mut S, f32)>;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Style {
    pub layout: LayoutStyle,
    pub background: Option<Color>,
    pub border: Option<Border>,
    pub radius: f32,
}

pub(crate) enum Kind<'a, S> {
    /// Children matched to the previous build by position.
    Children(Vec<El<'a, S>>),
    /// Children matched to the previous build by key.
    Keyed(Vec<(u64, El<'a, S>)>),
    Text {
        text: &'a str,
        size: f32,
        color: Color,
    },
    /// One child that may be taller than this element, scrolled by the wheel.
    Scroll(Box<El<'a, S>>),
}

/// One element. It may borrow from app state for `'a`, which lasts only until
/// the element has been applied to the retained tree.
pub struct El<'a, S> {
    pub(crate) kind: Kind<'a, S>,
    pub(crate) style: Style,
    pub(crate) on_press: Option<Handler<S>>,
    pub(crate) on_enter: Option<Handler<S>>,
    pub(crate) on_scroll: Option<ScrollHandler<S>>,
}

fn element<'a, S>(kind: Kind<'a, S>, direction: Direction) -> El<'a, S> {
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
pub fn row<'a, S>(children: impl IntoIterator<Item = El<'a, S>>) -> El<'a, S> {
    element(Kind::Children(children.into_iter().collect()), Direction::Row)
}

/// Children stacked top to bottom.
pub fn column<'a, S>(children: impl IntoIterator<Item = El<'a, S>>) -> El<'a, S> {
    element(Kind::Children(children.into_iter().collect()), Direction::Column)
}

/// Children stacked top to bottom, each with a key that is unique among them.
/// A child keeps its retained node when its key appears again in the next
/// build, wherever it has moved to. Lists whose items move must use this.
pub fn keyed_column<'a, S>(children: impl IntoIterator<Item = (u64, El<'a, S>)>) -> El<'a, S> {
    element(Kind::Keyed(children.into_iter().collect()), Direction::Column)
}

/// One line of text, 16 pixels and black unless changed.
pub fn text<S>(text: &str) -> El<'_, S> {
    element(
        Kind::Text {
            text,
            size: 16.0,
            color: Color::BLACK,
        },
        Direction::Column,
    )
}

/// A viewport onto `child`, which may be taller than it. The wheel scrolls
/// it; the scroll position is kept by the engine, not by the app.
pub fn scroll<'a, S>(child: El<'a, S>) -> El<'a, S> {
    let mut el = element(Kind::Scroll(Box::new(child)), Direction::Column);
    el.style.layout.scroll = true;
    el
}

impl<'a, S> El<'a, S> {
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
