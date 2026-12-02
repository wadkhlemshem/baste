//! The dashboard test app on the engine: the `app` scenario of the gui-bench
//! project, drawn from its spec (`dash_spec::spec`).
//!
//! Behaviour is [`dash_spec::Model`]. This crate is the UI layer: a
//! [`Store`] of signals mirrored from the model, and a [`view`] with
//! candidate boundaries at every natural level: the sidebar and its items,
//! the parts of the top bar, the page, each card, each order row and its
//! cells, and each message card.

mod driver;
mod overview;
mod parts;
mod shell;

use std::rc::Rc;
use std::time::Duration;

use baste_core::{Runtime, Selector, Signal};
use dash_spec::Model;
use dash_spec::spec::{self, Page, Status};

pub use baste_core::Mode;
pub use driver::DashDriver;
pub use shell::view;

/// The app state that event handlers change: the model, and the time of the
/// frame being handled, which turning the live switch on needs.
pub struct Dash {
    pub model: Model,
    pub now: Duration,
}

/// The texts of one order, made once.
pub(crate) struct OrderText {
    pub number: Rc<str>,
    pub customer: Rc<str>,
    pub initials: Rc<str>,
    pub amount: Rc<str>,
    pub avatar: u32,
    pub status: Status,
    pub progress: u32,
}

/// The texts of one message, made once.
pub(crate) struct MessageText {
    pub author: Rc<str>,
    pub initials: Rc<str>,
    pub time: Rc<str>,
    pub body: Rc<str>,
    pub avatar: u32,
}

/// The signals the view reads: a mirror of what the model shows.
pub struct Store {
    pub(crate) orders: Vec<OrderText>,
    pub(crate) messages: Vec<MessageText>,
    /// The active nav item, asked about per item.
    pub(crate) nav: Selector<usize>,
    /// The active nav item again, for the title of the top bar.
    pub(crate) title: Signal<usize>,
    pub(crate) page: Signal<Page>,
    pub(crate) search: Signal<Rc<str>>,
    pub(crate) segment: Signal<usize>,
    pub(crate) compare: Signal<bool>,
    pub(crate) shown: Signal<[bool; 4]>,
    pub(crate) sorted: Signal<bool>,
    pub(crate) menu: Signal<bool>,
    pub(crate) live: Signal<bool>,
    pub(crate) tick: Signal<u64>,
    pub(crate) spin: Signal<f32>,
    /// The orders the table shows, top to bottom.
    pub(crate) shown_orders: Signal<Rc<[u32]>>,
}

impl Store {
    /// Creates the signals and fills them from the model.
    pub fn new(model: &Model, rt: &mut Runtime) -> Rc<Store> {
        let orders = (0..model.rows() as u32)
            .map(|i| {
                let order = model.order(i);
                OrderText {
                    number: order.number_text().into(),
                    customer: order.customer.as_str().into(),
                    initials: order.initials.as_str().into(),
                    amount: order.amount().into(),
                    avatar: order.avatar,
                    status: order.status,
                    progress: order.progress,
                }
            })
            .collect();
        let messages = model
            .messages()
            .iter()
            .map(|message| MessageText {
                author: message.author.as_str().into(),
                initials: message.initials.as_str().into(),
                time: message.time.as_str().into(),
                body: message.body.as_str().into(),
                avatar: message.avatar,
            })
            .collect();
        let store = Rc::new(Store {
            orders,
            messages,
            nav: rt.selector(Some(model.nav())),
            title: rt.signal(model.nav()),
            page: rt.signal(model.page()),
            search: rt.signal(Rc::from(model.search())),
            segment: rt.signal(model.segment()),
            compare: rt.signal(model.compare()),
            shown: rt.signal(Status::ALL.map(|status| model.status_shown(status))),
            sorted: rt.signal(model.sorted()),
            menu: rt.signal(model.menu_open()),
            live: rt.signal(model.live()),
            tick: rt.signal(model.tick()),
            spin: rt.signal(model.spin()),
            shown_orders: rt.signal(Rc::from(model.shown_orders())),
        });
        store.sync(model, rt);
        store
    }

    /// Copies into the signals whatever differs in the model. Writing an
    /// unchanged value to a signal does nothing.
    pub fn sync(&self, model: &Model, rt: &mut Runtime) {
        self.nav.set(rt, Some(model.nav()));
        self.title.set(rt, model.nav());
        self.page.set(rt, model.page());
        if self.search.peek_with(rt, |old| &**old != model.search()) {
            self.search.set(rt, Rc::from(model.search()));
        }
        self.segment.set(rt, model.segment());
        self.compare.set(rt, model.compare());
        self.shown.set(rt, Status::ALL.map(|status| model.status_shown(status)));
        self.sorted.set(rt, model.sorted());
        self.menu.set(rt, model.menu_open());
        self.live.set(rt, model.live());
        self.tick.set(rt, model.tick());
        self.spin.set(rt, model.spin());
        if self.shown_orders.peek_with(rt, |old| &**old != model.shown_orders()) {
            self.shown_orders.set(rt, Rc::from(model.shown_orders()));
        }
    }
}

/// The number of elements the spec counts in the app at this size.
pub fn spec_elements(rows: usize) -> usize {
    spec::elements(rows)
}
