//! The window: the sidebar, the top bar, the scrolling content with the
//! active page, and the export menu over it.

use dash_spec::Model;
use dash_spec::spec::{self, Page};
use iced::widget::text::LineHeight;
use iced::widget::{column, container, pin, row, scrollable, space, stack, text};
use iced::{Border, Center, Color, Fill, Padding};

use crate::parts::{
    E, SEMIBOLD, across, avatar, block, c, card_style, filled, gap, hoverable, label, pill, pressable, primary_face,
    rule, shadow, spacer, switch,
};
use crate::{App, Msg, overview};

pub(crate) fn view(app: &App) -> E<'_> {
    let model = app.model();
    let content = scrollable(container(page(app)).width(Fill).padding(spec::CONTENT_PADDING))
        .width(Fill)
        .height(Fill);
    let main = column![topbar(model), content].width(Fill).height(Fill);
    let window = container(row![sidebar(model), main])
        .width(Fill)
        .height(Fill)
        .style(|_| filled(spec::PAGE_BG, 0));
    stack![window, menu(model)].into()
}

fn sidebar(model: &Model) -> E<'_> {
    let brand = container(
        row![
            block(spec::LOGO_SIZE, spec::LOGO_SIZE, spec::LOGO, spec::LOGO_RADIUS),
            text(spec::APP_NAME)
                .size(spec::TITLE_FONT)
                .font(SEMIBOLD)
                .color(Color::WHITE),
        ]
        .spacing(12)
        .align_y(Center),
    )
    .height(spec::TOPBAR_HEIGHT)
    .padding([0, 20])
    .align_y(Center);

    let items = column((0..spec::NAV_ITEMS.len()).map(|item| nav_item(model, item)))
        .width(Fill)
        .spacing(spec::NAV_STRIDE - spec::NAV_HEIGHT)
        .padding([0.0, spec::NAV_X]);

    let user = container(
        row![
            avatar(spec::USER_INITIALS, spec::USER_AVATAR, 13.0, spec::USER_COLOR),
            column![
                label(spec::USER_NAME, spec::FONT_SIZE, 0xffffff),
                label(spec::USER_ROLE, 12.0, spec::SIDEBAR_MUTED),
            ],
        ]
        .spacing(12),
    )
    .height(spec::WINDOW.1 - spec::USER_RULE_Y - 1.0)
    .padding(Padding {
        top: 19.0,
        right: 20.0,
        bottom: 0.0,
        left: 20.0,
    });

    container(column![
        brand,
        space().height(spec::NAV_TOP - spec::TOPBAR_HEIGHT),
        items,
        space().height(Fill),
        rule(spec::SIDEBAR_RULE),
        user,
    ])
    .width(spec::SIDEBAR_WIDTH)
    .height(Fill)
    .style(|_| filled(spec::SIDEBAR_BG, 0))
    .into()
}

fn nav_item(model: &Model, item: usize) -> E<'_> {
    let active = model.nav() == item;
    let icon = if active {
        spec::NAV_ICON_ACTIVE
    } else {
        spec::NAV_ICON_COLOR
    };
    let mut content = row![
        block(spec::NAV_ICON, spec::NAV_ICON, icon, 4),
        text(spec::NAV_ITEMS[item]).size(spec::FONT_SIZE).color(if active {
            Color::WHITE
        } else {
            c(spec::SIDEBAR_TEXT)
        }),
    ]
    .spacing(12)
    .align_y(Center);
    if item == spec::BADGE_ITEM {
        content = content
            .push(spacer())
            .push(pill(spec::BADGE_COUNT.to_string(), 20.0, 7.0, spec::BADGE_BG, 0xffffff));
    }
    let face = container(content)
        .width(Fill)
        .height(spec::NAV_HEIGHT)
        .padding(Padding {
            top: 0.0,
            right: 12.0,
            bottom: 0.0,
            left: 16.0,
        })
        .align_y(Center);
    let (resting, hover) = if active {
        (Some(spec::NAV_ACTIVE), spec::NAV_ACTIVE)
    } else {
        (None, spec::NAV_HOVER)
    };
    hoverable(face, Msg::Nav(item), resting, hover, spec::NAV_RADIUS)
        .width(Fill)
        .into()
}

fn topbar(model: &Model) -> E<'_> {
    let title = text(spec::NAV_ITEMS[model.nav()])
        .size(spec::TITLE_FONT + 4.0)
        .font(SEMIBOLD)
        .color(c(spec::TEXT));

    let typed = if model.search().is_empty() {
        label(spec::SEARCH_PLACEHOLDER, spec::FONT_SIZE, spec::SIDEBAR_MUTED)
    } else {
        label(model.search(), spec::FONT_SIZE, spec::TEXT)
    };
    let search = pressable(
        container(typed)
            .width(spec::SEARCH_WIDTH)
            .height(spec::CONTROL_HEIGHT)
            .padding([0, 12])
            .align_y(Center)
            .style(|_| container::Style {
                border: Border {
                    color: c(spec::INPUT_BORDER),
                    width: 1.0,
                    radius: 8.into(),
                },
                ..filled(spec::INPUT_BG, 8)
            }),
        Msg::Search,
    );

    let live = pressable(switch(model.live()), Msg::Live);

    // The spinner keeps its place in the bar whether it shows or not. It
    // does not turn: Iced's quads cannot be rotated.
    let spinner: E<'_> = if model.live() {
        block(
            spec::SPINNER_SIZE,
            spec::SPINNER_SIZE,
            spec::PRIMARY,
            spec::SPINNER_RADIUS,
        )
        .into()
    } else {
        gap(spec::SPINNER_SIZE, spec::SPINNER_SIZE).into()
    };

    let export = pressable(primary_face(spec::EXPORT_LABEL, spec::EXPORT_WIDTH), Msg::Menu);

    let bar = container(
        row![
            title,
            spacer(),
            search,
            across(spec::LIVE_X - spec::SEARCH_X - spec::SEARCH_WIDTH),
            live,
            across(spec::SPINNER_X - spec::LIVE_X - spec::SWITCH_WIDTH),
            spinner,
            across(spec::EXPORT_X - spec::SPINNER_X - spec::SPINNER_SIZE),
            export,
            across(spec::TOPBAR_AVATAR_X - spec::EXPORT_X - spec::EXPORT_WIDTH),
            avatar(spec::USER_INITIALS, 36.0, 13.0, spec::USER_COLOR),
        ]
        .align_y(Center),
    )
    .width(Fill)
    .height(spec::TOPBAR_HEIGHT - 1.0)
    .padding(Padding {
        top: 0.0,
        right: spec::WINDOW.0 - spec::TOPBAR_AVATAR_X - 36.0,
        bottom: 0.0,
        left: spec::TOPBAR_TITLE_X - spec::SIDEBAR_WIDTH,
    })
    .align_y(Center)
    .style(|_| filled(spec::TOPBAR_BG, 0));
    column![bar, rule(spec::RULE)].width(Fill).into()
}

/// The page of the active nav item.
fn page(app: &App) -> E<'_> {
    match app.model().page() {
        Page::Overview => overview::view(app),
        Page::Messages => messages(app.model()),
        Page::Empty => container(label(spec::EMPTY_LABEL, spec::FONT_SIZE, spec::MUTED))
            .width(Fill)
            .align_x(Center)
            .padding(Padding {
                top: spec::EMPTY_TOP - spec::CONTENT_PADDING,
                ..Padding::ZERO
            })
            .into(),
    }
}

fn messages(model: &Model) -> E<'_> {
    let line = LineHeight::Absolute(spec::MESSAGE_LINE.into());
    let cards = model.messages().iter().map(move |message| {
        let heading = row![
            text(message.author.as_str())
                .size(spec::FONT_SIZE)
                .font(SEMIBOLD)
                .line_height(line)
                .color(c(spec::TEXT)),
            text(message.time.as_str())
                .size(13)
                .line_height(line)
                .color(c(spec::MUTED)),
        ]
        .spacing(8);
        let body = text(message.body.as_str())
            .size(spec::FONT_SIZE)
            .line_height(line)
            .color(c(spec::TEXT));
        let avatar = avatar(&message.initials, spec::MESSAGE_AVATAR, 13.0, message.avatar);
        container(
            row![avatar, column![heading, body].width(Fill)]
                .spacing(spec::MESSAGE_TEXT_X - spec::MESSAGE_PADDING.1 - spec::MESSAGE_AVATAR),
        )
        .width(Fill)
        .padding([spec::MESSAGE_PADDING.0, spec::MESSAGE_PADDING.1])
        .style(|_| card_style())
        .into()
    });
    column(cards).width(Fill).spacing(spec::MESSAGE_GAP).into()
}

/// The export menu, over everything else while it is open.
fn menu(model: &Model) -> E<'_> {
    if !model.menu_open() {
        return space().into();
    }
    let items = spec::MENU_ITEMS.map(|item| {
        let face = container(label(item, spec::FONT_SIZE, spec::TEXT))
            .width(Fill)
            .height(spec::MENU_ITEM_HEIGHT)
            .padding([0, 12])
            .align_y(Center);
        hoverable(face, Msg::MenuItem, None, spec::MENU_HOVER, 6.0)
            .width(Fill)
            .into()
    });
    let panel = container(column(items))
        .width(spec::MENU_WIDTH)
        .padding(spec::MENU_PADDING)
        .style(|_| container::Style {
            border: Border {
                color: c(spec::RULE),
                width: 1.0,
                radius: 8.into(),
            },
            shadow: shadow(spec::SHADOW_CARD),
            ..filled(spec::CARD_BG, 8)
        });
    pin(panel).x(spec::MENU_X).y(spec::MENU_Y).into()
}
