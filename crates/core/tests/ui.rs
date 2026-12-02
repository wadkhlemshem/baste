use baste_core::{BuildStats, Color, El, Event, Mode, Runtime, Shadow, Ui, column, keyed_column, row, scroll, text};
use render::{Scene, TextSystem};

/// App state for these tests: a log of what handlers ran.
type Log = Vec<String>;

fn cell(label: &str) -> El<Log> {
    let name = label.to_owned();
    row([text(label).size(12.0)])
        .width(100.0)
        .height(20.0)
        .on_press(move |log: &mut Log| log.push(format!("press {name}")))
}

fn list(items: &[(u64, String)]) -> El<Log> {
    keyed_column(items.iter().map(|(key, label)| (*key, cell(label))))
}

fn items(keys: &[u64]) -> Vec<(u64, String)> {
    keys.iter().map(|k| (*k, format!("item {k}"))).collect()
}

struct Fixture {
    ui: Ui<Log>,
    rt: Runtime,
    text: TextSystem,
    log: Log,
}

impl Fixture {
    fn new() -> Self {
        Fixture {
            ui: Ui::new(400.0, 200.0, Mode::Coarse),
            rt: Runtime::new(),
            text: TextSystem::new(),
            log: Log::new(),
        }
    }

    fn build(&mut self, el: El<Log>) -> BuildStats {
        let stats = self.ui.build(el, &mut self.rt, &mut self.text);
        self.ui.layout(&mut self.text);
        stats
    }

    fn send(&mut self, event: Event) {
        if let Some(action) = self.ui.route(event) {
            action.run(&mut self.log);
        }
    }

    fn click(&mut self, x: f32, y: f32) {
        self.send(Event::CursorMoved { x, y });
        self.send(Event::MouseDown);
        self.send(Event::MouseUp);
    }

    fn commands(&self) -> usize {
        let mut scene = Scene::new(400.0, 200.0);
        self.ui.paint(&mut scene);
        scene.len()
    }
}

#[test]
fn rebuilding_the_same_elements_keeps_every_node() {
    let mut f = Fixture::new();
    let data = items(&[1, 2, 3]);
    // The list, and per item a cell and its text.
    assert_eq!(
        f.build(list(&data)),
        BuildStats {
            created: 7,
            removed: 0,
            kept: 0,
            scopes_run: 0
        }
    );
    assert_eq!(f.ui.len(), 7);
    assert_eq!(
        f.build(list(&data)),
        BuildStats {
            created: 0,
            removed: 0,
            kept: 7,
            scopes_run: 0
        }
    );
}

#[test]
fn unkeyed_children_are_matched_by_position() {
    let mut f = Fixture::new();
    let labels = |n: usize| (0..n).map(|i| i.to_string()).collect::<Vec<_>>();
    let build = |f: &mut Fixture, labels: &[String]| f.build(column(labels.iter().map(|l| cell(l))));
    build(&mut f, &labels(2));
    assert_eq!(
        build(&mut f, &labels(4)),
        BuildStats {
            created: 4,
            removed: 0,
            kept: 5,
            scopes_run: 0
        }
    );
    assert_eq!(
        build(&mut f, &labels(1)),
        BuildStats {
            created: 0,
            removed: 6,
            kept: 3,
            scopes_run: 0
        }
    );
    f.click(50.0, 10.0);
    f.click(50.0, 30.0);
    assert_eq!(f.log, ["press 0"]);
}

#[test]
fn keyed_children_keep_their_nodes_when_they_move() {
    let mut f = Fixture::new();
    f.build(list(&items(&[1, 2, 3])));
    assert_eq!(
        f.build(list(&items(&[3, 1, 2]))),
        BuildStats {
            created: 0,
            removed: 0,
            kept: 7,
            scopes_run: 0
        }
    );
    f.click(50.0, 10.0);
    f.click(50.0, 50.0);
    assert_eq!(f.log, ["press item 3", "press item 2"]);
}

#[test]
fn keyed_children_are_created_and_removed_one_at_a_time() {
    let mut f = Fixture::new();
    f.build(list(&items(&[1, 2, 3])));
    assert_eq!(
        f.build(list(&items(&[9, 1, 2, 3]))),
        BuildStats {
            created: 2,
            removed: 0,
            kept: 7,
            scopes_run: 0
        }
    );
    assert_eq!(
        f.build(list(&items(&[9, 2, 3]))),
        BuildStats {
            created: 0,
            removed: 2,
            kept: 7,
            scopes_run: 0
        }
    );
    assert_eq!(f.ui.len(), 7);
    f.click(50.0, 30.0);
    assert_eq!(f.log, ["press item 2"]);
}

#[test]
fn an_element_of_another_kind_replaces_the_node() {
    let mut f = Fixture::new();
    f.build(column([text("a"), text("b")]));
    let stats = f.build(column([text("a"), row([text("b")])]));
    assert_eq!(
        stats,
        BuildStats {
            created: 2,
            removed: 1,
            kept: 2,
            scopes_run: 0
        }
    );
}

#[test]
fn changed_text_is_reshaped_and_laid_out_again() {
    let mut f = Fixture::new();
    // A row sizes to its text, so a press beyond the text misses it.
    let view =
        |label: &'static str| column([row([text(label).size(12.0)]).on_press(|log: &mut Log| log.push("hit".into()))]);
    f.build(view("1"));
    f.click(60.0, 5.0);
    assert!(f.log.is_empty(), "a one-character label should not reach x = 60");
    f.build(view("1234567890123"));
    f.click(60.0, 5.0);
    assert_eq!(f.log, ["hit"]);
}

#[test]
fn a_press_runs_the_deepest_handler_under_the_cursor() {
    let mut f = Fixture::new();
    let inner = row([text("x")])
        .width(50.0)
        .height(50.0)
        .on_press(|log: &mut Log| log.push("inner".into()));
    let outer = row([inner])
        .width(200.0)
        .height(100.0)
        .on_press(|log: &mut Log| log.push("outer".into()));
    f.build(column([outer]));
    f.click(10.0, 10.0);
    f.click(150.0, 10.0);
    f.click(300.0, 10.0);
    assert_eq!(f.log, ["inner", "outer"]);
}

#[test]
fn enter_runs_once_each_time_the_cursor_reaches_a_new_element() {
    let mut f = Fixture::new();
    let area = |name: &'static str| {
        row::<Log>([])
            .width(100.0)
            .height(20.0)
            .on_enter(move |log: &mut Log| log.push(name.into()))
    };
    f.build(column([area("a"), area("b")]));
    for (x, y) in [(10.0, 5.0), (20.0, 6.0), (10.0, 25.0), (300.0, 150.0), (10.0, 25.0)] {
        f.send(Event::CursorMoved { x, y });
    }
    assert_eq!(f.log, ["a", "b", "b"]);
}

#[test]
fn a_scroll_handler_gets_the_wheel_lines() {
    let mut f = Fixture::new();
    f.build(column([row::<Log>([])
        .width(100.0)
        .height(100.0)
        .on_scroll(|log: &mut Log, lines| log.push(format!("scroll {lines}")))]));
    f.send(Event::CursorMoved { x: 10.0, y: 10.0 });
    f.send(Event::Scroll { lines: -2.0 });
    assert_eq!(f.log, ["scroll -2"]);
}

#[test]
fn a_scroll_element_scrolls_clips_and_culls_its_content() {
    let mut f = Fixture::new();
    let data = items(&(0..100).collect::<Vec<_>>());
    let view = |data| {
        column([
            row::<Log>([]).width(400.0).height(40.0).background(Color::WHITE),
            scroll(list(data)).fill(),
        ])
    };
    f.build(view(&data));
    // The header's quad, and one text per row that reaches into the 160 px viewport.
    assert_eq!(f.commands(), 1 + 8);

    f.click(50.0, 45.0);
    f.send(Event::Scroll { lines: 1.0 });
    f.click(50.0, 45.0);
    // A press on the header is not a press on the row scrolled underneath it.
    f.click(50.0, 35.0);
    assert_eq!(f.log, ["press item 0", "press item 3"]);

    // Scrolling stops at the end of the content, and survives a rebuild.
    f.send(Event::CursorMoved { x: 50.0, y: 195.0 });
    f.send(Event::Scroll { lines: 1000.0 });
    f.build(view(&data));
    f.send(Event::MouseDown);
    assert_eq!(f.log.last().unwrap(), "press item 99");
    f.send(Event::Scroll { lines: -1000.0 });
    f.send(Event::MouseDown);
    assert_eq!(f.log.last().unwrap(), "press item 7");
}

#[test]
fn scrolling_content_under_a_still_cursor_enters_what_is_now_there() {
    let mut f = Fixture::new();
    let data = items(&(0..100).collect::<Vec<_>>());
    let rows = data.iter().map(|(key, label)| {
        let name = label.clone();
        (
            *key,
            cell(label).on_enter(move |log: &mut Log| log.push(format!("enter {name}"))),
        )
    });
    f.build(column([scroll(keyed_column(rows)).fill()]));
    f.send(Event::CursorMoved { x: 50.0, y: 10.0 });
    assert!(f.ui.settle_hover().is_none(), "nothing has scrolled yet");
    f.send(Event::Scroll { lines: 1.0 });
    assert_eq!(f.log, ["enter item 0"], "scrolling alone runs nothing");
    f.ui.settle_hover()
        .expect("the cursor is over another row now")
        .run(&mut f.log);
    assert_eq!(f.log, ["enter item 0", "enter item 3"]);
    assert!(f.ui.settle_hover().is_none());
}

#[test]
fn a_long_list_is_painted_and_hit_tested_by_searching_for_what_is_in_view() {
    let mut f = Fixture::new();
    let data = items(&(0..5000).collect::<Vec<_>>());
    f.build(column([scroll(list(&data)).fill()]));
    // Ten 20-pixel rows fill the 200-pixel window: one text each.
    assert_eq!(f.commands(), 10);
    f.click(50.0, 5.0);
    f.click(50.0, 199.0);

    // Far down the list, and at its very end.
    f.send(Event::Scroll { lines: 1000.0 });
    assert_eq!(f.commands(), 10);
    f.click(50.0, 5.0);
    f.send(Event::Scroll { lines: 100_000.0 });
    assert_eq!(f.commands(), 10);
    f.click(50.0, 199.0);
    assert_eq!(
        f.log,
        ["press item 0", "press item 9", "press item 3000", "press item 4999"]
    );

    // A row boundary belongs to the row below it, as in a short list.
    f.send(Event::Scroll { lines: -100_000.0 });
    f.click(50.0, 20.0);
    assert_eq!(f.log.last().unwrap(), "press item 1");
}

#[test]
fn layout_runs_only_when_something_that_affects_it_changed() {
    let mut f = Fixture::new();
    let view = |label: &str, colour: Color| {
        column([row([text(label).size(12.0)])
            .width(100.0)
            .height(20.0)
            .background(colour)])
    };
    f.ui.build(view("a", Color::WHITE), &mut f.rt, &mut f.text);
    assert!(f.ui.layout(&mut f.text));
    assert!(!f.ui.layout(&mut f.text), "nothing changed");
    f.ui.build(view("a", Color::BLACK), &mut f.rt, &mut f.text);
    assert!(!f.ui.layout(&mut f.text), "a colour does not affect layout");
    f.ui.build(view("abc", Color::BLACK), &mut f.rt, &mut f.text);
    assert!(f.ui.layout(&mut f.text), "longer text does");
    f.ui.resize(300.0, 300.0);
    assert!(f.ui.layout(&mut f.text), "so does a new window size");
}

#[test]
fn wrapping_text_takes_the_lines_its_width_needs() {
    let mut f = Fixture::new();
    let sentence = "Conversion went down after the redesign of the checkout, so we are testing the old layout again.";
    let view = |width: f32| {
        column([
            column([text(sentence).size(14.0).line_height(20.0).wrap()])
                .width(width)
                .padding(10.0, 10.0),
            row::<Log>([])
                .width(50.0)
                .height(10.0)
                .on_press(|log: &mut Log| log.push("below".into())),
        ])
    };
    // The element below sits under however many lines the text takes.
    let lines_at = |f: &mut Fixture, width: f32| {
        f.build(view(width));
        (0..20)
            .find(|&lines| {
                f.log.clear();
                f.click(5.0, 20.0 + 20.0 * lines as f32 + 5.0);
                !f.log.is_empty()
            })
            .expect("the element below the text is somewhere")
    };
    let narrow = lines_at(&mut f, 220.0);
    let wide = lines_at(&mut f, 390.0);
    assert!(narrow > wide && wide >= 2, "narrow {narrow} wide {wide}");
    assert_eq!(lines_at(&mut f, 2000.0), 1);
    // Painting uses the wrapped shape: one command, as for any text.
    assert_eq!(f.commands(), 1);
}

#[test]
fn a_shadow_adds_a_draw_command_under_its_element() {
    let mut f = Fixture::new();
    let shadow = Shadow {
        x: 0.0,
        y: 4.0,
        blur: 12.0,
        color: Color::BLACK,
    };
    f.build(column([row::<Log>([])
        .width(100.0)
        .height(50.0)
        .background(Color::WHITE)
        .radius(12.0)
        .shadow(shadow)]));
    assert_eq!(f.commands(), 2);
}

#[test]
fn an_absolute_element_lies_over_the_others_and_takes_their_presses() {
    let mut f = Fixture::new();
    let under = row::<Log>([])
        .width(300.0)
        .height(100.0)
        .on_press(|log: &mut Log| log.push("under".into()));
    let over = row::<Log>([])
        .width(100.0)
        .height(40.0)
        .absolute(150.0, 30.0)
        .on_press(|log: &mut Log| log.push("over".into()));
    let below = row::<Log>([])
        .width(300.0)
        .height(50.0)
        .on_press(|log: &mut Log| log.push("below".into()));
    f.build(column([under, over, below]));
    f.click(160.0, 40.0);
    f.click(20.0, 40.0);
    // The absolute element takes no room: the next one follows the first.
    f.click(20.0, 120.0);
    assert_eq!(f.log, ["over", "under", "below"]);
}
