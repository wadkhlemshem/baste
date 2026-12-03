//! Small pieces the pages are built from.

use dash_spec::spec;
use iced::border::Radius;
use iced::font::Weight;
use iced::widget::text::IntoFragment;
use iced::widget::{Button, Container, Space, Text, button, container, space, text};
use iced::{Border, Center, Color, Element, Fill, Font, Left, Right, Shadow, Vector};

use crate::Msg;

pub(crate) type E<'a> = Element<'a, Msg>;

pub(crate) const SEMIBOLD: Font = Font {
    weight: Weight::Semibold,
    ..Font::DEFAULT
};
pub(crate) const BOLD: Font = Font {
    weight: Weight::Bold,
    ..Font::DEFAULT
};

/// A colour of the spec, `0xrrggbb`.
pub(crate) fn c(rgb: u32) -> Color {
    Color::from_rgb8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub(crate) fn shadow(shadow: spec::Shadow) -> Shadow {
    Shadow {
        color: Color {
            a: shadow.alpha,
            ..c(shadow.color)
        },
        offset: Vector::new(shadow.x, shadow.y),
        blur_radius: shadow.blur,
    }
}

/// A background colour with rounded corners.
pub(crate) fn filled(color: u32, radius: impl Into<Radius>) -> container::Style {
    container::Style {
        background: Some(c(color).into()),
        border: Border {
            radius: radius.into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

/// The look of every card: white, rounded, with the card shadow.
pub(crate) fn card_style() -> container::Style {
    container::Style {
        shadow: shadow(spec::SHADOW_CARD),
        ..filled(spec::CARD_BG, spec::CARD_RADIUS)
    }
}

/// One line of text in a colour of the spec.
pub(crate) fn label<'a>(content: impl IntoFragment<'a>, size: f32, color: u32) -> Text<'a> {
    text(content).size(size).color(c(color))
}

/// Empty space of a fixed size.
pub(crate) fn gap(width: f32, height: f32) -> Space {
    space().width(width).height(height)
}

/// Empty space of a fixed width in a row. It has no height of its own: Iced
/// drops a widget whose width or height is fixed at zero.
pub(crate) fn across(width: f32) -> Space {
    space().width(width)
}

/// Takes up the spare width of its row.
pub(crate) fn spacer() -> Space {
    space().width(Fill)
}

/// An empty box of a size and colour.
pub(crate) fn block<'a>(width: f32, height: f32, color: u32, radius: impl Into<Radius>) -> Container<'a, Msg> {
    let radius = radius.into();
    container(space())
        .width(width)
        .height(height)
        .style(move |_| filled(color, radius))
}

/// A rule: 1 px across the full width.
pub(crate) fn rule<'a>(color: u32) -> Container<'a, Msg> {
    container(space())
        .width(Fill)
        .height(1)
        .style(move |_| filled(color, 0))
}

/// A circle with initials.
pub(crate) fn avatar(initials: &str, size: f32, text_size: f32, color: u32) -> Container<'_, Msg> {
    container(text(initials).size(text_size).font(SEMIBOLD).color(Color::WHITE))
        .width(size)
        .height(size)
        .align_x(Center)
        .align_y(Center)
        .style(move |_| filled(color, size / 2.0))
}

/// A pill: a line of semibold 12 px text on a rounded background.
pub(crate) fn pill<'a>(
    content: impl IntoFragment<'a>,
    height: f32,
    padding: f32,
    background: u32,
    color: u32,
) -> Container<'a, Msg> {
    container(text(content).size(12).font(SEMIBOLD).color(c(color)))
        .height(height)
        .padding([0.0, padding])
        .align_y(Center)
        .style(move |_| filled(background, height / 2.0))
}

/// A switch, 40x22: a track and a knob at the left (off) or the right (on).
pub(crate) fn switch<'a>(on: bool) -> Container<'a, Msg> {
    let knob = container(space()).width(18).height(18).style(|_| container::Style {
        shadow: shadow(spec::SHADOW_SMALL),
        ..filled(0xffffff, 9)
    });
    let track = container(knob)
        .width(spec::SWITCH_WIDTH)
        .height(spec::SWITCH_HEIGHT)
        .padding([0, 2])
        .align_y(Center);
    let track = if on { track.align_x(Right) } else { track.align_x(Left) };
    track.style(move |_| {
        filled(
            if on { spec::PRIMARY } else { spec::SWITCH_OFF },
            spec::SWITCH_HEIGHT / 2.0,
        )
    })
}

/// Something that sends `msg` when pressed and has no look of its own.
pub(crate) fn pressable<'a>(content: impl Into<E<'a>>, msg: Msg) -> Button<'a, Msg> {
    button(content)
        .padding(0)
        .on_press(msg)
        .style(|_, _| button::Style::default())
}

/// Like [`pressable`], with a background while the pointer is over it. A
/// `resting` background shows otherwise.
pub(crate) fn hoverable<'a>(
    content: impl Into<E<'a>>,
    msg: Msg,
    resting: Option<u32>,
    hover: u32,
    radius: f32,
) -> Button<'a, Msg> {
    button(content).padding(0).on_press(msg).style(move |_, status| {
        let background = match status {
            button::Status::Hovered | button::Status::Pressed => Some(hover),
            _ => resting,
        };
        button::Style {
            background: background.map(|color| c(color).into()),
            border: Border {
                radius: radius.into(),
                ..Border::default()
            },
            ..button::Style::default()
        }
    })
}

/// The face of a primary button of `CONTROL_HEIGHT`: filled, with a shadow.
pub(crate) fn primary_face(content: &str, width: f32) -> Container<'_, Msg> {
    container(text(content).size(spec::FONT_SIZE).font(SEMIBOLD).color(Color::WHITE))
        .width(width)
        .height(spec::CONTROL_HEIGHT)
        .align_x(Center)
        .align_y(Center)
        .style(|_| container::Style {
            shadow: shadow(spec::SHADOW_SMALL),
            ..filled(spec::PRIMARY, 8)
        })
}

/// A secondary button of `CONTROL_HEIGHT`: outlined, lighter under the pointer.
pub(crate) fn secondary_button(content: &str, width: f32, msg: Msg) -> Button<'_, Msg> {
    let face = container(text(content).size(spec::FONT_SIZE).font(SEMIBOLD).color(c(spec::TEXT)))
        .width(width)
        .height(spec::CONTROL_HEIGHT)
        .align_x(Center)
        .align_y(Center);
    button(face).padding(0).on_press(msg).style(|_, status| {
        let background = match status {
            button::Status::Hovered | button::Status::Pressed => spec::INPUT_BG,
            _ => spec::SECONDARY_BG,
        };
        button::Style {
            background: Some(c(background).into()),
            border: Border {
                color: c(spec::SECONDARY_BORDER),
                width: 1.0,
                radius: 8.into(),
            },
            ..button::Style::default()
        }
    })
}
