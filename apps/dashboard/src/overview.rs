//! The overview page: the metric cards, the chart, the filters and the
//! orders. Positions inside a card are the spec's, relative to the card.

use std::rc::Rc;

use baste_core::{Align, Runtime, column, keyed_column, row, scope, text};
use dash_spec::spec::{self, Status};

use crate::parts::{E, WHITE, avatar, block, button, c, card, label, pill, shadow, switch};
use crate::shell::rule;
use crate::{Dash, Store};

/// The left edge of the content cards in the window.
const CARDS_X: f32 = spec::SIDEBAR_WIDTH + spec::CONTENT_PADDING;
/// The top of the second row of cards in the window.
const ROW2_TOP: f32 = spec::TOPBAR_HEIGHT + spec::CONTENT_PADDING + spec::KPI_HEIGHT + spec::GAP;

pub(crate) fn view(store: &Rc<Store>) -> E {
    let kpis = row((0..spec::KPI_COUNT).map(|k| kpi(store, k)))
        .fill_width()
        .gap(spec::GAP);
    let second = row([chart(store), filters(store)])
        .fill_width()
        .height(spec::ROW2_HEIGHT)
        .gap(spec::GAP);
    column([kpis, second, orders(store)]).fill_width().gap(spec::GAP)
}

fn kpi(store: &Rc<Store>, k: usize) -> E {
    let store = store.clone();
    scope(k, move |rt: &mut Runtime, &k: &usize| {
        let kpi = &spec::KPIS[k];
        let (pill_bg, pill_text) = if kpi.up {
            (spec::UP_BG, spec::UP_TEXT)
        } else {
            (spec::DOWN_BG, spec::DOWN_TEXT)
        };
        let bars = row(kpi
            .spark
            .map(|height| block(spec::SPARK_BAR_WIDTH, height, spec::SPARK).radius(2.0)))
        .fill()
        .padding_each(0.0, 0.0, spec::CARD_PADDING, spec::KPI_HEIGHT - 92.0)
        .gap(spec::SPARK_STEP - spec::SPARK_BAR_WIDTH)
        .justify(Align::End)
        .align(Align::End)
        .absolute(0.0, 0.0);
        card(
            row([
                label(kpi.label, 13.0, spec::MUTED).absolute(20.0, 18.0),
                text(spec::kpi_value(k, store.tick.get(rt)))
                    .size(24.0)
                    .bold()
                    .color(c(spec::TEXT))
                    .absolute(20.0, 40.0),
                pill(kpi.delta, 22.0, 8.0, pill_bg, pill_text).absolute(20.0, 78.0),
                bars,
            ])
            .grow(1.0)
            .height(spec::KPI_HEIGHT),
        )
    })
}

fn chart(store: &Rc<Store>) -> E {
    let store = store.clone();
    scope((), move |rt: &mut Runtime, _: &()| {
        let (series, compare) = (store.segment.get(rt), store.compare.get(rt));

        let segments = row((0..spec::SEGMENTS.len()).map(|segment| {
            let selected = segment == series;
            let face = row([text(spec::SEGMENTS[segment])
                .size(13.0)
                .semibold()
                .color(c(if selected { spec::TEXT } else { spec::MUTED }))])
            .width(spec::SEGMENT_WIDTH)
            .height(spec::SEGMENT_HEIGHT)
            .center()
            .on_press(move |dash: &mut Dash| dash.model.select_segment(segment));
            if selected {
                face.background(WHITE).radius(6.0).shadow(shadow(spec::SHADOW_SMALL))
            } else {
                face
            }
        }))
        .padding(2.0, 2.0)
        .background(c(spec::SEGMENT_TRACK))
        .radius(8.0);
        let heading = row([
            column([text(spec::CHART_TITLE)
                .size(spec::TITLE_FONT)
                .semibold()
                .color(c(spec::TEXT))])
            .padding_each(0.0, 4.0, 0.0, 0.0),
            segments,
        ])
        .fill_width()
        .padding(spec::CARD_PADDING, 16.0)
        .justify(Align::SpaceBetween)
        .absolute(0.0, 0.0);

        let plot_height = spec::PLOT_BOTTOM - spec::PLOT_TOP;
        let grid = spec::GRID_LINES.map(|y| {
            block(spec::CHART_SLOT * spec::CHART_BARS as f32, 1.0, spec::GRID).absolute(0.0, y - spec::PLOT_TOP)
        });
        let bar = |width: f32, height: f32, color: u32| block(width, height, color).radii([4.0, 4.0, 0.0, 0.0]);
        let slots = row((0..spec::CHART_BARS).map(|i| {
            let current = spec::bar_height(series, i);
            if compare {
                row([
                    bar(8.0, spec::previous_height(series, i), spec::BAR_PREVIOUS),
                    bar(8.0, current, spec::BAR),
                ])
                .width(spec::CHART_SLOT)
                .height(plot_height)
                .padding_each(3.0, 0.0, 0.0, 0.0)
                .gap(2.0)
                .align(Align::End)
            } else {
                row([bar(17.0, current, spec::BAR)])
                    .width(spec::CHART_SLOT)
                    .height(plot_height)
                    .padding_each(4.0, 0.0, 0.0, 0.0)
                    .align(Align::End)
            }
        }))
        .absolute(0.0, 0.0);
        let plot = row(grid.into_iter().chain([slots]))
            .width(spec::CHART_SLOT * spec::CHART_BARS as f32)
            .height(plot_height)
            .absolute(spec::PLOT_X - CARDS_X, spec::PLOT_TOP - ROW2_TOP);

        card(row([heading, plot]).grow(1.0).height(spec::ROW2_HEIGHT))
    })
}

fn filters(store: &Rc<Store>) -> E {
    let store = store.clone();
    scope((), move |rt: &mut Runtime, _: &()| {
        let (shown, compare) = (store.shown.get(rt), store.compare.get(rt));
        // Window coordinates of the spec, relative to the card.
        let (left, top) = (CARDS_X + spec::CHART_WIDTH + spec::GAP, ROW2_TOP);

        let checks = Status::ALL.into_iter().enumerate().map(|(k, status)| {
            let checked = shown[k];
            let face = row([]).width(spec::CHECK_SIZE).height(spec::CHECK_SIZE).radius(4.0);
            let face = if checked {
                face.background(c(spec::PRIMARY))
            } else {
                face.background(WHITE).border(1.0, c(spec::INPUT_BORDER))
            };
            row([face, label(status.label(), spec::FONT_SIZE, spec::TEXT)])
                .height(spec::CHECK_STRIDE)
                .gap(968.0 - spec::CHECK_X - spec::CHECK_SIZE)
                .align(Align::Center)
                .on_press(move |dash: &mut Dash| dash.model.toggle_status(status))
                .absolute(
                    spec::CHECK_X - left,
                    spec::CHECK_TOP + spec::CHECK_STRIDE * k as f32 - top,
                )
        });

        let compare_label = row([label(spec::COMPARE_LABEL, spec::FONT_SIZE, spec::TEXT)])
            .height(28.0)
            .align(Align::Center)
            .absolute(spec::CHECK_X - left, spec::COMPARE_Y - top);
        let compare_switch = switch(compare)
            .on_press(|dash: &mut Dash| dash.model.toggle_compare())
            .absolute(spec::SWITCH_X - left, spec::SWITCH_Y - top);

        let reset = button(spec::RESET_LABEL, spec::BUTTON_WIDTH, false)
            .on_press(|dash: &mut Dash| dash.model.reset())
            .absolute(spec::RESET_X - left, spec::BUTTONS_Y - top);
        let apply =
            button(spec::APPLY_LABEL, spec::BUTTON_WIDTH, true).absolute(spec::APPLY_X - left, spec::BUTTONS_Y - top);

        let title = text(spec::FILTERS_TITLE)
            .size(spec::TITLE_FONT)
            .semibold()
            .color(c(spec::TEXT))
            .absolute(20.0, 20.0);
        card(
            row([title]
                .into_iter()
                .chain(checks)
                .chain([compare_label, compare_switch, reset, apply]))
            .width(spec::FILTERS_WIDTH)
            .height(spec::ROW2_HEIGHT),
        )
    })
}

/// A cell of the orders table: its content, centred down the row, starting
/// `x` from the left of the card.
fn cell(x: f32, height: f32, content: impl IntoIterator<Item = E>) -> E {
    row(content).height(height).align(Align::Center).absolute(x, 0.0)
}

fn orders(store: &Rc<Store>) -> E {
    let store = store.clone();
    scope((), move |rt: &mut Runtime, _: &()| {
        let sorted = store.sorted.get(rt);
        let shown = store.shown_orders.get(rt);

        let title = |column: usize, color: u32| text(spec::COLUMNS[column]).size(12.0).semibold().color(c(color));
        let header_height = spec::TABLE_HEADER_HEIGHT - 1.0;
        let amount_title = row([title(
            spec::SORT_COLUMN,
            if sorted { spec::PRIMARY } else { spec::MUTED },
        )])
        .width(spec::SORT_WIDTH)
        .height(header_height)
        .justify(Align::End)
        .align(Align::Center)
        .on_press(|dash: &mut Dash| dash.model.toggle_sort())
        .absolute(spec::SORT_X, 0.0);
        let header = row([
            cell(spec::COL_ORDER, header_height, [title(0, spec::MUTED)]),
            cell(spec::COL_CUSTOMER, header_height, [title(1, spec::MUTED)]),
            cell(spec::COL_STATUS, header_height, [title(2, spec::MUTED)]),
            cell(spec::COL_PROGRESS, header_height, [title(3, spec::MUTED)]),
            amount_title,
        ])
        .fill_width()
        .height(header_height)
        .background(c(spec::TABLE_HEADER_BG))
        .radii([spec::CARD_RADIUS, spec::CARD_RADIUS, 0.0, 0.0]);

        let rows = shown.iter().map(|&index| (index as u64, order_row(&store, index)));
        card(column([header, rule(spec::RULE), keyed_column(rows).fill_width()]).fill_width())
    })
}

fn order_row(store: &Rc<Store>, index: u32) -> E {
    let store = store.clone();
    scope(index, move |_: &mut Runtime, &index: &u32| {
        let height = spec::ORDER_ROW_HEIGHT - 1.0;
        // Each cell is a candidate of its own, the smallest unit the table has.
        let cells = (0..5usize).map(|column| {
            let store = store.clone();
            scope(
                (index, column),
                move |_: &mut Runtime, &(index, column): &(u32, usize)| {
                    let order = &store.orders[index as usize];
                    match column {
                        0 => cell(
                            spec::COL_ORDER,
                            height,
                            [text(order.number.clone()).size(spec::FONT_SIZE).color(c(spec::MUTED))],
                        ),
                        1 => row([
                            avatar(order.initials.clone(), spec::AVATAR, 11.0, order.avatar),
                            text(order.customer.clone()).size(spec::FONT_SIZE).color(c(spec::TEXT)),
                        ])
                        .height(height)
                        .gap(40.0 - spec::AVATAR)
                        .align(Align::Center)
                        .absolute(spec::COL_CUSTOMER, 0.0),
                        2 => {
                            let (background, color) = order.status.colors();
                            cell(
                                spec::COL_STATUS,
                                height,
                                [pill(order.status.label(), 22.0, 10.0, background, color)],
                            )
                        }
                        3 => {
                            let fill = block(
                                spec::PROGRESS_WIDTH * order.progress as f32 / 100.0,
                                spec::PROGRESS_HEIGHT,
                                spec::PRIMARY,
                            )
                            .radius(3.0);
                            let track = row([fill])
                                .width(spec::PROGRESS_WIDTH)
                                .height(spec::PROGRESS_HEIGHT)
                                .background(c(spec::TRACK))
                                .radius(3.0);
                            cell(spec::COL_PROGRESS, height, [track])
                        }
                        _ => row([text(order.amount.clone())
                            .size(spec::FONT_SIZE)
                            .semibold()
                            .color(c(spec::TEXT))])
                        .width(spec::COL_AMOUNT_END)
                        .height(height)
                        .justify(Align::End)
                        .align(Align::Center)
                        .absolute(0.0, 0.0),
                    }
                },
            )
        });
        let face = row(cells)
            .fill_width()
            .height(height)
            .hover_background(c(spec::ROW_HOVER));
        column([face, rule(spec::ROW_RULE)]).fill_width()
    })
}
