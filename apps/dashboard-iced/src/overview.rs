//! The overview page: the metric cards, the chart, the filters and the
//! orders. Positions inside a card are the spec's, relative to the card.

use dash_spec::Model;
use dash_spec::spec::{self, Status};
use iced::widget::{column, container, keyed_column, pin, row, space, stack, text};
use iced::{Border, Bottom, Center, Color, Fill, Padding, Right, border};

use crate::parts::{
    BOLD, E, SEMIBOLD, across, avatar, block, c, card_style, filled, gap, hoverable, label, pill, pressable,
    primary_face, rule, secondary_button, shadow, spacer, switch,
};
use crate::{App, Msg};

/// The left edge of the content cards in the window.
const CARDS_X: f32 = spec::SIDEBAR_WIDTH + spec::CONTENT_PADDING;
/// The top of the second row of cards in the window.
const ROW2_TOP: f32 = spec::TOPBAR_HEIGHT + spec::CONTENT_PADDING + spec::KPI_HEIGHT + spec::GAP;

pub(crate) fn view(app: &App) -> E<'_> {
    let model = app.model();
    let kpis = row((0..spec::KPI_COUNT).map(|k| kpi(model, k)))
        .width(Fill)
        .spacing(spec::GAP);
    let second = row![chart(model), filters(model)]
        .width(Fill)
        .height(spec::ROW2_HEIGHT)
        .spacing(spec::GAP);
    column![kpis, second, orders(app)].width(Fill).spacing(spec::GAP).into()
}

fn kpi(model: &Model, k: usize) -> E<'_> {
    let kpi = &spec::KPIS[k];
    let (pill_bg, pill_text) = if kpi.up {
        (spec::UP_BG, spec::UP_TEXT)
    } else {
        (spec::DOWN_BG, spec::DOWN_TEXT)
    };
    let bars = container(
        row(kpi
            .spark
            .map(|height| block(spec::SPARK_BAR_WIDTH, height, spec::SPARK, 2).into()))
        .spacing(spec::SPARK_STEP - spec::SPARK_BAR_WIDTH)
        .align_y(Bottom),
    )
    .width(Fill)
    .height(Fill)
    .padding(Padding {
        right: spec::CARD_PADDING,
        bottom: spec::KPI_HEIGHT - 92.0,
        ..Padding::ZERO
    })
    .align_x(Right)
    .align_y(Bottom);
    let value = text(spec::kpi_value(k, model.tick()))
        .size(24)
        .font(BOLD)
        .color(c(spec::TEXT));
    container(stack![
        space().width(Fill).height(spec::KPI_HEIGHT),
        pin(label(kpi.label, 13.0, spec::MUTED)).x(20).y(18),
        pin(value).x(20).y(40),
        pin(pill(kpi.delta, 22.0, 8.0, pill_bg, pill_text)).x(20).y(78),
        bars,
    ])
    .width(Fill)
    .height(spec::KPI_HEIGHT)
    .style(|_| card_style())
    .into()
}

fn chart(model: &Model) -> E<'_> {
    let (series, compare) = (model.segment(), model.compare());

    let segments = container(row((0..spec::SEGMENTS.len()).map(|segment| {
        let selected = segment == series;
        let face = container(
            text(spec::SEGMENTS[segment])
                .size(13)
                .font(SEMIBOLD)
                .color(c(if selected { spec::TEXT } else { spec::MUTED })),
        )
        .width(spec::SEGMENT_WIDTH)
        .height(spec::SEGMENT_HEIGHT)
        .align_x(Center)
        .align_y(Center)
        .style(move |_| {
            if selected {
                container::Style {
                    shadow: shadow(spec::SHADOW_SMALL),
                    ..filled(0xffffff, 6)
                }
            } else {
                container::Style::default()
            }
        });
        pressable(face, Msg::Segment(segment)).into()
    })))
    .padding(2)
    .style(|_| filled(spec::SEGMENT_TRACK, 8));
    let title = container(
        text(spec::CHART_TITLE)
            .size(spec::TITLE_FONT)
            .font(SEMIBOLD)
            .color(c(spec::TEXT)),
    )
    .padding(Padding {
        top: 4.0,
        ..Padding::ZERO
    });
    let heading = container(row![title, spacer(), segments])
        .width(Fill)
        .padding([16.0, spec::CARD_PADDING]);

    let plot_width = spec::CHART_SLOT * spec::CHART_BARS as f32;
    let plot_height = spec::PLOT_BOTTOM - spec::PLOT_TOP;
    let bar = |width: f32, height: f32, color: u32| block(width, height, color, border::top(4));
    let slots = row((0..spec::CHART_BARS).map(|i| {
        let current = spec::bar_height(series, i);
        let (bars, left) = if compare {
            let previous = bar(8.0, spec::previous_height(series, i), spec::BAR_PREVIOUS);
            (row![previous, bar(8.0, current, spec::BAR)].spacing(2), 3.0)
        } else {
            (row![bar(17.0, current, spec::BAR)], 4.0)
        };
        container(bars.align_y(Bottom))
            .width(spec::CHART_SLOT)
            .height(plot_height)
            .padding(Padding { left, ..Padding::ZERO })
            .align_y(Bottom)
            .into()
    }));
    let mut plot = stack![gap(plot_width, plot_height)];
    for y in spec::GRID_LINES {
        plot = plot.push(pin(block(plot_width, 1.0, spec::GRID, 0)).y(y - spec::PLOT_TOP));
    }
    let plot = plot.push(slots);

    container(stack![
        space().width(Fill).height(spec::ROW2_HEIGHT),
        heading,
        pin(plot).x(spec::PLOT_X - CARDS_X).y(spec::PLOT_TOP - ROW2_TOP),
    ])
    .width(Fill)
    .height(spec::ROW2_HEIGHT)
    .style(|_| card_style())
    .into()
}

fn filters(model: &Model) -> E<'_> {
    // Window coordinates of the spec, relative to the card.
    let (left, top) = (CARDS_X + spec::CHART_WIDTH + spec::GAP, ROW2_TOP);

    let mut card = stack![
        gap(spec::FILTERS_WIDTH, spec::ROW2_HEIGHT),
        pin(text(spec::FILTERS_TITLE)
            .size(spec::TITLE_FONT)
            .font(SEMIBOLD)
            .color(c(spec::TEXT)))
        .x(20)
        .y(20),
    ];
    for (k, status) in Status::ALL.into_iter().enumerate() {
        let checked = model.status_shown(status);
        let face = container(space())
            .width(spec::CHECK_SIZE)
            .height(spec::CHECK_SIZE)
            .style(move |_| {
                if checked {
                    filled(spec::PRIMARY, 4)
                } else {
                    container::Style {
                        border: Border {
                            color: c(spec::INPUT_BORDER),
                            width: 1.0,
                            radius: 4.into(),
                        },
                        ..filled(0xffffff, 4)
                    }
                }
            });
        let check = row![face, label(status.label(), spec::FONT_SIZE, spec::TEXT)]
            .height(spec::CHECK_STRIDE)
            .spacing(968.0 - spec::CHECK_X - spec::CHECK_SIZE)
            .align_y(Center);
        card = card.push(
            pin(pressable(check, Msg::Status(status)))
                .x(spec::CHECK_X - left)
                .y(spec::CHECK_TOP + spec::CHECK_STRIDE * k as f32 - top),
        );
    }

    let compare_label = container(label(spec::COMPARE_LABEL, spec::FONT_SIZE, spec::TEXT))
        .height(28)
        .align_y(Center);
    let card = card
        .push(pin(compare_label).x(spec::CHECK_X - left).y(spec::COMPARE_Y - top))
        .push(
            pin(pressable(switch(model.compare()), Msg::Compare))
                .x(spec::SWITCH_X - left)
                .y(spec::SWITCH_Y - top),
        )
        .push(
            pin(secondary_button(spec::RESET_LABEL, spec::BUTTON_WIDTH, Msg::Reset))
                .x(spec::RESET_X - left)
                .y(spec::BUTTONS_Y - top),
        )
        .push(
            pin(primary_face(spec::APPLY_LABEL, spec::BUTTON_WIDTH))
                .x(spec::APPLY_X - left)
                .y(spec::BUTTONS_Y - top),
        );

    container(card)
        .width(spec::FILTERS_WIDTH)
        .height(spec::ROW2_HEIGHT)
        .style(|_| card_style())
        .into()
}

fn orders(app: &App) -> E<'_> {
    let model = app.model();
    let title = |column: usize, color: u32| text(spec::COLUMNS[column]).size(12).font(SEMIBOLD).color(c(color));
    let header_height = spec::TABLE_HEADER_HEIGHT - 1.0;
    let sort_color = if model.sorted() { spec::PRIMARY } else { spec::MUTED };
    let amount_title = pressable(
        container(title(spec::SORT_COLUMN, sort_color))
            .width(spec::SORT_WIDTH)
            .height(header_height)
            .align_x(Right)
            .align_y(Center),
        Msg::Sort,
    );
    let header = container(
        row![
            across(spec::COL_ORDER),
            container(title(0, spec::MUTED)).width(spec::COL_CUSTOMER - spec::COL_ORDER),
            container(title(1, spec::MUTED)).width(spec::COL_STATUS - spec::COL_CUSTOMER),
            container(title(2, spec::MUTED)).width(spec::COL_PROGRESS - spec::COL_STATUS),
            container(title(3, spec::MUTED)).width(spec::SORT_X - spec::COL_PROGRESS),
            amount_title,
        ]
        .align_y(Center),
    )
    .width(Fill)
    .height(header_height)
    .align_y(Center)
    .style(|_| filled(spec::TABLE_HEADER_BG, border::top(spec::CARD_RADIUS)));

    let rows = model.shown_orders().iter().map(|&index| (index, order_row(app, index)));
    container(column![header, rule(spec::RULE), keyed_column(rows).width(Fill)].width(Fill))
        .width(Fill)
        .style(|_| card_style())
        .into()
}

fn order_row(app: &App, index: u32) -> E<'_> {
    let order = app.model().order(index);
    let (pill_bg, pill_text) = order.status.colors();
    let track = container(block(
        spec::PROGRESS_WIDTH * order.progress as f32 / 100.0,
        spec::PROGRESS_HEIGHT,
        spec::PRIMARY,
        3,
    ))
    .width(spec::PROGRESS_WIDTH)
    .height(spec::PROGRESS_HEIGHT)
    .style(|_| filled(spec::TRACK, 3));
    let customer = row![
        avatar(&order.initials, spec::AVATAR, 11.0, order.avatar),
        label(order.customer.as_str(), spec::FONT_SIZE, spec::TEXT),
    ]
    .spacing(40.0 - spec::AVATAR)
    .align_y(Center);
    let cells = row![
        across(spec::COL_ORDER),
        container(label(
            app.numbers[index as usize].as_str(),
            spec::FONT_SIZE,
            spec::MUTED
        ))
        .width(spec::COL_CUSTOMER - spec::COL_ORDER),
        container(customer).width(spec::COL_STATUS - spec::COL_CUSTOMER),
        container(pill(order.status.label(), 22.0, 10.0, pill_bg, pill_text))
            .width(spec::COL_PROGRESS - spec::COL_STATUS),
        track,
        spacer(),
        text(app.amounts[index as usize].as_str())
            .size(spec::FONT_SIZE)
            .font(SEMIBOLD)
            .color(c(spec::TEXT)),
    ]
    .width(spec::COL_AMOUNT_END)
    .height(spec::ORDER_ROW_HEIGHT - 1.0)
    .align_y(Center);
    // A button, for its hover status. Pressing a row does nothing.
    let face = hoverable(cells, Msg::Nothing, None, spec::ROW_HOVER, 0.0).width(Fill);
    column![face, rule(spec::ROW_RULE)].width(Fill).into()
}
