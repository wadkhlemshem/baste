//! The window: the sidebar, the top bar, the scrolling content with the
//! active page, and the export menu over it.

use std::rc::Rc;

use baste_core::{Align, El, Runtime, column, row, scope, scroll, text};
use dash_spec::spec::{self, Page};

use crate::parts::{E, WHITE, avatar, block, button, c, label, pill, shadow, spacer, switch};
use crate::{Dash, Store, overview};

/// The function that describes the whole window from a store's signals.
pub fn view(store: Rc<Store>) -> impl Fn(&mut Runtime) -> El<Dash> {
    move |_| {
        let content = scroll(
            column([page(&store)])
                .fill_width()
                .padding(spec::CONTENT_PADDING, spec::CONTENT_PADDING),
        )
        .fill()
        .background(c(spec::PAGE_BG));
        let main = column([topbar(&store), content]).fill();
        row([sidebar(&store), main, menu(&store)]).background(c(spec::PAGE_BG))
    }
}

fn sidebar(store: &Rc<Store>) -> E {
    let store = store.clone();
    scope((), move |_: &mut Runtime, _: &()| {
        let brand = row([
            row([])
                .width(spec::LOGO_SIZE)
                .height(spec::LOGO_SIZE)
                .background(c(spec::LOGO))
                .radius(spec::LOGO_RADIUS),
            text(spec::APP_NAME).size(spec::TITLE_FONT).semibold().color(WHITE),
        ])
        .height(spec::TOPBAR_HEIGHT)
        .padding(20.0, 0.0)
        .gap(12.0)
        .align(Align::Center);

        let items = column((0..spec::NAV_ITEMS.len()).map(|item| nav_item(&store, item)))
            .fill_width()
            .gap(spec::NAV_STRIDE - spec::NAV_HEIGHT)
            .padding(spec::NAV_X, 0.0);

        let user = row([
            avatar(spec::USER_INITIALS.into(), spec::USER_AVATAR, 13.0, spec::USER_COLOR),
            column([
                label(spec::USER_NAME, spec::FONT_SIZE, 0xffffff),
                label(spec::USER_ROLE, 12.0, spec::SIDEBAR_MUTED),
            ]),
        ])
        .height(spec::WINDOW.1 - spec::USER_RULE_Y - 1.0)
        .padding_each(20.0, 19.0, 20.0, 0.0)
        .gap(12.0);

        column([
            brand,
            row([]).height(spec::NAV_TOP - spec::TOPBAR_HEIGHT),
            items,
            spacer(),
            row([]).fill_width().height(1.0).background(c(spec::SIDEBAR_RULE)),
            user,
        ])
        .width(spec::SIDEBAR_WIDTH)
        .height(spec::WINDOW.1)
        .background(c(spec::SIDEBAR_BG))
    })
}

fn nav_item(store: &Rc<Store>, item: usize) -> E {
    let store = store.clone();
    scope(item, move |rt: &mut Runtime, &item: &usize| {
        let active = store.nav.is(rt, item);
        let icon = if active {
            spec::NAV_ICON_ACTIVE
        } else {
            spec::NAV_ICON_COLOR
        };
        let mut content = vec![
            row([])
                .width(spec::NAV_ICON)
                .height(spec::NAV_ICON)
                .background(c(icon))
                .radius(4.0),
            text(spec::NAV_ITEMS[item])
                .size(spec::FONT_SIZE)
                .color(if active { WHITE } else { c(spec::SIDEBAR_TEXT) }),
        ];
        if item == spec::BADGE_ITEM {
            content.push(spacer());
            content.push(pill(spec::BADGE_COUNT.to_string(), 20.0, 7.0, spec::BADGE_BG, 0xffffff));
        }
        let face = row(content)
            .fill_width()
            .height(spec::NAV_HEIGHT)
            .padding_each(16.0, 0.0, 12.0, 0.0)
            .gap(12.0)
            .align(Align::Center)
            .radius(spec::NAV_RADIUS)
            .on_press(move |dash: &mut Dash| dash.model.click_nav(item));
        if active {
            face.background(c(spec::NAV_ACTIVE))
        } else {
            face.hover_background(c(spec::NAV_HOVER))
        }
    })
}

fn topbar(store: &Rc<Store>) -> E {
    let title = scope((), {
        let store = store.clone();
        move |rt: &mut Runtime, _: &()| {
            text(spec::NAV_ITEMS[store.title.get(rt)])
                .size(spec::TITLE_FONT + 4.0)
                .semibold()
                .color(c(spec::TEXT))
        }
    });

    let search = scope((), {
        let store = store.clone();
        move |rt: &mut Runtime, _: &()| {
            let typed = store.search.get(rt);
            let content = if typed.is_empty() {
                label(spec::SEARCH_PLACEHOLDER, spec::FONT_SIZE, spec::SIDEBAR_MUTED)
            } else {
                text(typed).size(spec::FONT_SIZE).color(c(spec::TEXT))
            };
            row([content])
                .width(spec::SEARCH_WIDTH)
                .height(spec::CONTROL_HEIGHT)
                .padding(12.0, 0.0)
                .align(Align::Center)
                .background(c(spec::INPUT_BG))
                .border(1.0, c(spec::INPUT_BORDER))
                .radius(8.0)
                .on_press(|dash: &mut Dash| dash.model.click_search())
        }
    });

    let live = scope((), {
        let store = store.clone();
        move |rt: &mut Runtime, _: &()| {
            switch(store.live.get(rt)).on_press(|dash: &mut Dash| {
                let now = dash.now;
                dash.model.toggle_live(now);
            })
        }
    });

    // The spinner keeps its place in the bar whether it shows or not.
    let spinner = scope((), {
        let store = store.clone();
        move |rt: &mut Runtime, _: &()| {
            let slot = row([]).width(spec::SPINNER_SIZE).height(spec::SPINNER_SIZE);
            if store.live.get(rt) {
                slot.background(c(spec::PRIMARY))
                    .radius(spec::SPINNER_RADIUS)
                    .rotation(store.spin.get(rt))
            } else {
                slot
            }
        }
    });

    let export =
        button(spec::EXPORT_LABEL, spec::EXPORT_WIDTH, true).on_press(|dash: &mut Dash| dash.model.toggle_menu());

    let bar = row([
        title,
        spacer(),
        search,
        row([]).width(spec::LIVE_X - spec::SEARCH_X - spec::SEARCH_WIDTH),
        live,
        row([]).width(spec::SPINNER_X - spec::LIVE_X - spec::SWITCH_WIDTH),
        spinner,
        row([]).width(spec::EXPORT_X - spec::SPINNER_X - spec::SPINNER_SIZE),
        export,
        row([]).width(spec::TOPBAR_AVATAR_X - spec::EXPORT_X - spec::EXPORT_WIDTH),
        avatar(spec::USER_INITIALS.into(), 36.0, 13.0, spec::USER_COLOR),
    ])
    .fill_width()
    .height(spec::TOPBAR_HEIGHT - 1.0)
    .padding_each(
        spec::TOPBAR_TITLE_X - spec::SIDEBAR_WIDTH,
        0.0,
        spec::WINDOW.0 - spec::TOPBAR_AVATAR_X - 36.0,
        0.0,
    )
    .align(Align::Center)
    .background(c(spec::TOPBAR_BG));
    column([bar, row([]).fill_width().height(1.0).background(c(spec::RULE))]).fill_width()
}

/// The page of the active nav item.
fn page(store: &Rc<Store>) -> E {
    let store = store.clone();
    scope((), move |rt: &mut Runtime, _: &()| match store.page.get(rt) {
        Page::Overview => overview::view(&store),
        Page::Messages => messages(&store),
        Page::Empty => column([label(spec::EMPTY_LABEL, spec::FONT_SIZE, spec::MUTED)])
            .fill_width()
            .align(Align::Center)
            .padding_each(0.0, spec::EMPTY_TOP - spec::CONTENT_PADDING, 0.0, 0.0),
    })
}

fn messages(store: &Rc<Store>) -> E {
    let cards = (0..store.messages.len()).map(|index| {
        let store = store.clone();
        scope(index, move |_: &mut Runtime, &index: &usize| {
            let message = &store.messages[index];
            let heading = row([
                text(message.author.clone())
                    .size(spec::FONT_SIZE)
                    .semibold()
                    .line_height(spec::MESSAGE_LINE)
                    .color(c(spec::TEXT)),
                text(message.time.clone())
                    .size(13.0)
                    .line_height(spec::MESSAGE_LINE)
                    .color(c(spec::MUTED)),
            ])
            .gap(8.0);
            let body = text(message.body.clone())
                .size(spec::FONT_SIZE)
                .line_height(spec::MESSAGE_LINE)
                .color(c(spec::TEXT))
                .wrap();
            let avatar = avatar(message.initials.clone(), spec::MESSAGE_AVATAR, 13.0, message.avatar);
            crate::parts::card(
                row([avatar, column([heading, body]).grow(1.0)])
                    .fill_width()
                    .padding(spec::MESSAGE_PADDING.1, spec::MESSAGE_PADDING.0)
                    .gap(spec::MESSAGE_TEXT_X - spec::MESSAGE_PADDING.1 - spec::MESSAGE_AVATAR),
            )
        })
    });
    column(cards).fill_width().gap(spec::MESSAGE_GAP)
}

/// The export menu, over everything else while it is open.
fn menu(store: &Rc<Store>) -> E {
    let store = store.clone();
    scope((), move |rt: &mut Runtime, _: &()| {
        if !store.menu.get(rt) {
            return row([]).absolute(spec::MENU_X, spec::MENU_Y);
        }
        let items = spec::MENU_ITEMS.map(|item| {
            row([label(item, spec::FONT_SIZE, spec::TEXT)])
                .fill_width()
                .height(spec::MENU_ITEM_HEIGHT)
                .padding(12.0, 0.0)
                .align(Align::Center)
                .radius(6.0)
                .hover_background(c(spec::MENU_HOVER))
                .on_press(|dash: &mut Dash| dash.model.click_menu_item())
        });
        column(items)
            .width(spec::MENU_WIDTH)
            .padding(spec::MENU_PADDING, spec::MENU_PADDING)
            .background(c(spec::CARD_BG))
            .border(1.0, c(spec::RULE))
            .radius(8.0)
            .shadow(shadow(spec::SHADOW_CARD))
            .absolute(spec::MENU_X, spec::MENU_Y)
    })
}

/// A rule under a row: 1 px across its full width.
pub(crate) fn rule(color: u32) -> E {
    block(0.0, 1.0, color).fill_width().height(1.0)
}
