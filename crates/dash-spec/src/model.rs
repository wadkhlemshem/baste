//! The dashboard's state and what each interaction does to it. A UI layer
//! shows a [`Model`] and calls its methods from event handlers.
//!
//! Hover highlights are not state here. The spec gives hovered rows, nav
//! items and menu items another colour "at once", which a framework does with
//! its own hover styling.

use std::time::Duration;

use harness::Key;

use crate::spec::{self, Order, Page, Status};

pub struct Model {
    /// Every order, by its index in the data.
    orders: Vec<Order>,
    messages: Vec<spec::Message>,
    /// The orders the table shows, as indices into the data, top to bottom.
    shown_orders: Vec<u32>,
    nav: usize,
    search: String,
    search_focused: bool,
    segment: usize,
    compare: bool,
    /// The status checkboxes, in the order of `Status::ALL`.
    shown: [bool; 4],
    sorted: bool,
    menu: bool,
    /// When the live switch was turned on, if it is on.
    live_since: Option<Duration>,
    /// The live tick: 0 until the first interval has passed, and while off.
    tick: u64,
    /// How far the spinner has turned, in turns, 0..1.
    spin: f32,
}

/// Everything a user could see of a [`Model`], for comparing implementations.
#[derive(Debug, Clone, PartialEq)]
pub struct Observable {
    pub nav: usize,
    pub search: String,
    pub segment: usize,
    pub compare: bool,
    pub shown: [bool; 4],
    pub sorted: bool,
    pub menu: bool,
    pub live: bool,
    pub tick: u64,
    pub shown_orders: Vec<u32>,
}

impl Model {
    /// A dashboard with `rows` orders and `rows` messages.
    pub fn new(rows: usize) -> Self {
        let mut model = Model {
            orders: spec::orders(rows),
            messages: spec::messages(rows),
            shown_orders: Vec::new(),
            nav: 0,
            search: String::new(),
            search_focused: false,
            segment: 0,
            compare: false,
            shown: [true; 4],
            sorted: false,
            menu: false,
            live_since: None,
            tick: 0,
            spin: 0.0,
        };
        model.arrange();
        model
    }

    /// Works out which orders the table shows, and in what order.
    fn arrange(&mut self) {
        let mut indices: Vec<u32> = (0..self.orders.len() as u32)
            .filter(|&i| spec::visible(&self.orders[i as usize], &self.shown, &self.search))
            .collect();
        if self.sorted {
            // Largest amount first; orders with equal amounts keep their order.
            indices.sort_by_key(|&i| std::cmp::Reverse(self.orders[i as usize].cents));
        }
        self.shown_orders = indices;
    }

    // ---- What a UI shows.

    pub fn rows(&self) -> usize {
        self.orders.len()
    }

    pub fn order(&self, index: u32) -> &Order {
        &self.orders[index as usize]
    }

    /// The orders the table shows, as indices for [`Model::order`], top to bottom.
    pub fn shown_orders(&self) -> &[u32] {
        &self.shown_orders
    }

    pub fn messages(&self) -> &[spec::Message] {
        &self.messages
    }

    /// The active nav item.
    pub fn nav(&self) -> usize {
        self.nav
    }

    pub fn page(&self) -> Page {
        spec::page(self.nav)
    }

    pub fn search(&self) -> &str {
        &self.search
    }

    pub fn search_focused(&self) -> bool {
        self.search_focused
    }

    /// The selected segment of the chart.
    pub fn segment(&self) -> usize {
        self.segment
    }

    pub fn compare(&self) -> bool {
        self.compare
    }

    /// Whether orders of `status` are shown.
    pub fn status_shown(&self, status: Status) -> bool {
        self.shown[status.filter_row()]
    }

    pub fn sorted(&self) -> bool {
        self.sorted
    }

    pub fn menu_open(&self) -> bool {
        self.menu
    }

    pub fn live(&self) -> bool {
        self.live_since.is_some()
    }

    /// The live tick that the metric cards show.
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// How far the spinner has turned, in turns, 0..1.
    pub fn spin(&self) -> f32 {
        self.spin
    }

    pub fn observable(&self) -> Observable {
        Observable {
            nav: self.nav,
            search: self.search.clone(),
            segment: self.segment,
            compare: self.compare,
            shown: self.shown,
            sorted: self.sorted,
            menu: self.menu,
            live: self.live(),
            tick: self.tick,
            shown_orders: self.shown_orders.clone(),
        }
    }

    // ---- What event handlers call.

    /// A click on a nav item: it becomes active and its page shows.
    pub fn click_nav(&mut self, item: usize) {
        self.nav = item;
    }

    /// A click on the search input: keys now go to it.
    pub fn click_search(&mut self) {
        self.search_focused = true;
    }

    /// A key press. Only the search input takes keys, once it is focused.
    pub fn key(&mut self, key: Key) {
        if !self.search_focused {
            return;
        }
        match key {
            Key::Char(c) => self.search.push(c),
            Key::Backspace => {
                self.search.pop();
            }
            Key::Escape => self.search_focused = false,
            Key::Enter => return,
        }
        self.arrange();
    }

    /// A click on the export button.
    pub fn toggle_menu(&mut self) {
        self.menu = !self.menu;
    }

    /// A click on an item of the export menu, which only closes it.
    pub fn click_menu_item(&mut self) {
        self.menu = false;
    }

    pub fn select_segment(&mut self, segment: usize) {
        self.segment = segment;
    }

    /// A click on a status checkbox.
    pub fn toggle_status(&mut self, status: Status) {
        let shown = &mut self.shown[status.filter_row()];
        *shown = !*shown;
        self.arrange();
    }

    pub fn toggle_compare(&mut self) {
        self.compare = !self.compare;
    }

    /// A click on the amount title of the orders.
    pub fn toggle_sort(&mut self) {
        self.sorted = !self.sorted;
        self.arrange();
    }

    /// The reset button: every status shown, compare off, the first segment,
    /// no search, the order of the data.
    pub fn reset(&mut self) {
        self.shown = [true; 4];
        self.compare = false;
        self.segment = 0;
        self.search.clear();
        self.sorted = false;
        self.arrange();
    }

    /// A click on the live switch at time `now`.
    pub fn toggle_live(&mut self, now: Duration) {
        self.live_since = match self.live_since {
            Some(_) => None,
            None => Some(now),
        };
        self.tick = 0;
        self.spin = 0.0;
    }

    /// Time has advanced to `now`: moves the live tick and the spinner on.
    pub fn advance(&mut self, now: Duration) {
        let Some(since) = self.live_since else { return };
        let elapsed = now.saturating_sub(since).as_millis() as u64;
        self.tick = elapsed / spec::LIVE_INTERVAL_MS;
        self.spin = (elapsed % spec::SPINNER_PERIOD_MS) as f32 / spec::SPINNER_PERIOD_MS as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn it_starts_on_the_overview_with_every_order_in_data_order() {
        let m = Model::new(30);
        assert_eq!((m.nav(), m.page()), (0, Page::Overview));
        assert_eq!(m.shown_orders(), (0..30).collect::<Vec<u32>>());
        assert_eq!(m.messages().len(), 30);
        assert!(!m.compare() && !m.sorted() && !m.menu_open() && !m.live());
    }

    #[test]
    fn nav_items_pick_the_page() {
        let mut m = Model::new(30);
        m.click_nav(spec::MESSAGES_ITEM);
        assert_eq!(m.page(), Page::Messages);
        m.click_nav(3);
        assert_eq!(m.page(), Page::Empty);
        m.click_nav(0);
        assert_eq!(m.page(), Page::Overview);
    }

    #[test]
    fn unchecking_a_status_hides_its_orders_and_checking_brings_them_back() {
        let mut m = Model::new(40);
        m.toggle_status(Status::Refunded);
        assert_eq!(m.shown_orders().len(), 30);
        // Order 1 is refunded, so the rows move up from row 1 on.
        assert_eq!(&m.shown_orders()[..3], [0, 2, 3]);
        assert!(!m.status_shown(Status::Refunded));
        m.toggle_status(Status::Refunded);
        assert_eq!(m.shown_orders().len(), 40);
    }

    #[test]
    fn sorting_puts_the_largest_amount_first_and_a_second_click_undoes_it() {
        let mut m = Model::new(50);
        m.toggle_sort();
        let cents: Vec<u64> = m.shown_orders().iter().map(|&i| m.order(i).cents).collect();
        assert!(cents.windows(2).all(|w| w[0] >= w[1]));
        let expected: Vec<u32> = spec::list_order(50, true);
        assert_eq!(m.shown_orders(), expected);
        m.toggle_sort();
        assert_eq!(m.shown_orders(), (0..50).collect::<Vec<u32>>());
    }

    #[test]
    fn keys_reach_the_search_only_once_it_is_focused() {
        let mut m = Model::new(30);
        m.key(Key::Char('z'));
        assert_eq!((m.search(), m.shown_orders().len()), ("", 30));
        m.click_search();
        m.key(Key::Char('z'));
        // No customer name contains a z, so every order is hidden.
        assert_eq!((m.search(), m.shown_orders().len()), ("z", 0));
        m.key(Key::Backspace);
        assert_eq!((m.search(), m.shown_orders().len()), ("", 30));
        // The search ignores case.
        for c in "SCHM".chars() {
            m.key(Key::Char(c));
        }
        assert!(!m.shown_orders().is_empty());
        assert!(m.shown_orders().iter().all(|&i| m.order(i).customer.contains("Schm")));
    }

    #[test]
    fn the_menu_opens_and_closes_and_an_item_closes_it() {
        let mut m = Model::new(30);
        m.toggle_menu();
        assert!(m.menu_open());
        m.click_menu_item();
        assert!(!m.menu_open());
        m.toggle_menu();
        m.toggle_menu();
        assert!(!m.menu_open());
    }

    #[test]
    fn reset_restores_the_filter_card_and_the_search() {
        let mut m = Model::new(30);
        m.toggle_status(Status::Paid);
        m.toggle_compare();
        m.select_segment(2);
        m.toggle_sort();
        m.click_search();
        m.key(Key::Char('a'));
        m.reset();
        assert_eq!(m.observable(), Model::new(30).observable());
    }

    #[test]
    fn the_live_switch_ticks_ten_times_a_second_and_turns_the_spinner_once_a_second() {
        let mut m = Model::new(30);
        m.advance(ms(500));
        assert_eq!(m.tick(), 0, "off: nothing moves");
        m.toggle_live(ms(1000));
        assert!(m.live());
        m.advance(ms(1099));
        assert_eq!(m.tick(), 0);
        m.advance(ms(1100));
        assert_eq!(m.tick(), 1);
        m.advance(ms(1750));
        assert_eq!((m.tick(), m.spin()), (7, 0.75));
        m.advance(ms(2250));
        assert_eq!((m.tick(), m.spin()), (12, 0.25));
        m.toggle_live(ms(2300));
        assert_eq!((m.live(), m.tick(), m.spin()), (false, 0, 0.0));
    }
}
