//! Small pieces the pages are built from.

use std::rc::Rc;

use baste_core::{Align, Color, El, Shadow, row, text};
use dash_spec::spec;

use crate::Dash;

pub(crate) type E = El<Dash>;

pub(crate) const WHITE: Color = Color::WHITE;

/// A colour of the spec, `0xrrggbb`.
pub(crate) fn c(rgb: u32) -> Color {
    Color::rgb8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub(crate) fn shadow(shadow: spec::Shadow) -> Shadow {
    Shadow {
        x: shadow.x,
        y: shadow.y,
        blur: shadow.blur,
        color: Color {
            a: shadow.alpha,
            ..c(shadow.color)
        },
    }
}

/// One line of text in a colour of the spec.
pub(crate) fn label(content: impl Into<Rc<str>>, size: f32, color: u32) -> E {
    text(content).size(size).color(c(color))
}

/// An empty box of a size and colour.
pub(crate) fn block(width: f32, height: f32, color: u32) -> E {
    row([]).width(width).height(height).background(c(color))
}

/// Takes up the spare space of its row or column.
pub(crate) fn spacer() -> E {
    row([]).grow(1.0)
}

/// A circle with initials.
pub(crate) fn avatar(initials: Rc<str>, size: f32, text_size: f32, color: u32) -> E {
    row([text(initials).size(text_size).semibold().color(WHITE)])
        .width(size)
        .height(size)
        .center()
        .background(c(color))
        .radius(size / 2.0)
}

/// A pill: a line of semibold 12 px text on a rounded background.
pub(crate) fn pill(content: impl Into<Rc<str>>, height: f32, padding: f32, background: u32, color: u32) -> E {
    row([text(content).size(12.0).semibold().color(c(color))])
        .height(height)
        .padding(padding, 0.0)
        .align(Align::Center)
        .background(c(background))
        .radius(height / 2.0)
}

/// The look of every card: white, rounded, with the card shadow.
pub(crate) fn card(el: E) -> E {
    el.background(c(spec::CARD_BG))
        .radius(spec::CARD_RADIUS)
        .shadow(shadow(spec::SHADOW_CARD))
}

/// A switch, 40x22: a track and a knob at the left (off) or the right (on).
pub(crate) fn switch(on: bool) -> E {
    let knob = row([])
        .width(18.0)
        .height(18.0)
        .background(WHITE)
        .radius(9.0)
        .shadow(shadow(spec::SHADOW_SMALL));
    row([knob])
        .width(spec::SWITCH_WIDTH)
        .height(spec::SWITCH_HEIGHT)
        .padding(2.0, 0.0)
        .align(Align::Center)
        .justify(if on { Align::End } else { Align::Start })
        .background(c(if on { spec::PRIMARY } else { spec::SWITCH_OFF }))
        .radius(spec::SWITCH_HEIGHT / 2.0)
}

/// A button of `CONTROL_HEIGHT`: primary (filled) or secondary (outlined).
pub(crate) fn button(content: &'static str, width: f32, primary: bool) -> E {
    let face = row([text(content)
        .size(spec::FONT_SIZE)
        .semibold()
        .color(if primary { WHITE } else { c(spec::TEXT) })])
    .width(width)
    .height(spec::CONTROL_HEIGHT)
    .center()
    .radius(8.0);
    if primary {
        face.background(c(spec::PRIMARY)).shadow(shadow(spec::SHADOW_SMALL))
    } else {
        face.background(c(spec::SECONDARY_BG))
            .hover_background(c(spec::INPUT_BG))
            .border(1.0, c(spec::SECONDARY_BORDER))
    }
}
