//! The retained tree, and the diff that patches it to match new elements.

use std::collections::HashMap;
use std::rc::Rc;

use layout::{LayoutId, LayoutTree};
use render::{Color, Rect, Scene, TextLayout, TextSystem};

use crate::element::{El, Handler, Kind, ScrollHandler, Style};

/// Pixels one wheel line scrolls a [`crate::scroll`] element. The same as Iced.
const PIXELS_PER_LINE: f32 = 60.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct NodeId(u32);

enum NodeKind {
    Children,
    Text {
        text: String,
        size: f32,
        color: Color,
        shaped: Rc<TextLayout>,
    },
    Scroll {
        offset: f32,
    },
}

struct Node<S> {
    kind: NodeKind,
    /// Set for children of a keyed element.
    key: Option<u64>,
    style: Style,
    children: Vec<NodeId>,
    layout: LayoutId,
    on_press: Option<Handler<S>>,
    on_enter: Option<Handler<S>>,
    on_scroll: Option<ScrollHandler<S>>,
}

/// An input event, in pixels from the top-left corner of the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    CursorMoved {
        x: f32,
        y: f32,
    },
    /// Left button, at the last cursor position.
    MouseDown,
    MouseUp,
    /// Wheel lines; positive is toward later content.
    Scroll {
        lines: f32,
    },
}

/// A handler that an event selected, ready to run against the app state.
pub struct Action<S>(Box<dyn FnOnce(&mut S)>);

impl<S> Action<S> {
    pub fn run(self, state: &mut S) {
        (self.0)(state);
    }
}

/// What one [`Ui::build`] did to the retained tree, in nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BuildStats {
    pub created: usize,
    pub removed: usize,
    /// Nodes that already existed and were patched in place.
    pub kept: usize,
}

/// The retained UI tree for an app whose state is `S`.
pub struct Ui<S> {
    nodes: Vec<Option<Node<S>>>,
    free: Vec<u32>,
    root: Option<NodeId>,
    layout: LayoutTree,
    width: f32,
    height: f32,
    cursor: Option<(f32, f32)>,
    /// The node whose `on_enter` ran last and that the cursor is still over.
    entered: Option<NodeId>,
    /// A scroll element moved content under the cursor since hover was last
    /// worked out.
    hover_stale: bool,
    stats: BuildStats,
}

impl<S: 'static> Ui<S> {
    pub fn new(width: f32, height: f32) -> Self {
        Ui {
            nodes: Vec::new(),
            free: Vec::new(),
            root: None,
            layout: LayoutTree::new(),
            width,
            height,
            cursor: None,
            entered: None,
            hover_stale: false,
            stats: BuildStats::default(),
        }
    }

    pub fn resize(&mut self, width: f32, height: f32) {
        self.width = width;
        self.height = height;
    }

    /// Number of retained nodes.
    pub fn len(&self) -> usize {
        self.nodes.len() - self.free.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn node(&self, id: NodeId) -> &Node<S> {
        self.nodes[id.0 as usize].as_ref().expect("node is alive")
    }

    fn node_mut(&mut self, id: NodeId) -> &mut Node<S> {
        self.nodes[id.0 as usize].as_mut().expect("node is alive")
    }

    // ---- Build: patch the retained tree to match new elements.

    /// Makes the retained tree match `root`, reusing existing nodes where the
    /// new elements line up with them. The root always fills the window.
    pub fn build(&mut self, root: El<'_, S>, text: &mut TextSystem) -> BuildStats {
        let root = root.fill();
        self.stats = BuildStats::default();
        self.root = Some(match self.root {
            Some(old) => self.update(old, root, None, text),
            None => self.create(root, None, text),
        });
        self.stats
    }

    fn create(&mut self, el: El<'_, S>, key: Option<u64>, text: &mut TextSystem) -> NodeId {
        self.stats.created += 1;
        let layout = self.layout.create(&el.style.layout);
        let (kind, children) = match el.kind {
            Kind::Children(children) => (
                NodeKind::Children,
                children
                    .into_iter()
                    .map(|child| self.create(child, None, text))
                    .collect(),
            ),
            Kind::Keyed(children) => (
                NodeKind::Children,
                children
                    .into_iter()
                    .map(|(key, child)| self.create(child, Some(key), text))
                    .collect(),
            ),
            Kind::Text {
                text: string,
                size,
                color,
            } => {
                let shaped = text.layout(string, size);
                self.layout.set_intrinsic(layout, Some((shaped.width, shaped.height)));
                (
                    NodeKind::Text {
                        text: string.to_owned(),
                        size,
                        color,
                        shaped,
                    },
                    Vec::new(),
                )
            }
            Kind::Scroll(child) => (NodeKind::Scroll { offset: 0.0 }, vec![self.create(*child, None, text)]),
        };
        self.set_layout_children(layout, &children);
        let node = Node {
            kind,
            key,
            style: el.style,
            children,
            layout,
            on_press: el.on_press,
            on_enter: el.on_enter,
            on_scroll: el.on_scroll,
        };
        match self.free.pop() {
            Some(slot) => {
                self.nodes[slot as usize] = Some(node);
                NodeId(slot)
            }
            None => {
                self.nodes.push(Some(node));
                NodeId(self.nodes.len() as u32 - 1)
            }
        }
    }

    fn destroy(&mut self, id: NodeId) {
        let node = self.nodes[id.0 as usize].take().expect("node is alive");
        self.stats.removed += 1;
        for child in node.children {
            self.destroy(child);
        }
        self.layout.remove(node.layout);
        self.free.push(id.0);
        if self.entered == Some(id) {
            self.entered = None;
        }
    }

    fn set_layout_children(&mut self, parent: LayoutId, children: &[NodeId]) {
        let ids: Vec<LayoutId> = children.iter().map(|&child| self.node(child).layout).collect();
        self.layout.set_children(parent, &ids);
    }

    /// Patches node `id` to match `el`, or replaces it if they are of
    /// different kinds. Returns the node that now stands for `el`.
    fn update(&mut self, id: NodeId, el: El<'_, S>, key: Option<u64>, text: &mut TextSystem) -> NodeId {
        let node = self.node_mut(id);
        let same_kind = matches!(
            (&node.kind, &el.kind),
            (NodeKind::Children, Kind::Children(_) | Kind::Keyed(_))
                | (NodeKind::Text { .. }, Kind::Text { .. })
                | (NodeKind::Scroll { .. }, Kind::Scroll(_))
        );
        if !same_kind {
            self.destroy(id);
            return self.create(el, key, text);
        }

        let layout = node.layout;
        node.key = key;
        node.on_press = el.on_press;
        node.on_enter = el.on_enter;
        node.on_scroll = el.on_scroll;
        let restyle = node.style.layout != el.style.layout;
        node.style = el.style;
        if restyle {
            self.layout.set_style(layout, &el.style.layout);
        }
        self.stats.kept += 1;

        match el.kind {
            Kind::Text {
                text: string,
                size: new_size,
                color: new_color,
            } => {
                let NodeKind::Text {
                    text: old,
                    size,
                    color,
                    shaped,
                } = &mut self.node_mut(id).kind
                else {
                    unreachable!("kinds were checked to match")
                };
                *color = new_color;
                if old != string || *size != new_size {
                    old.clear();
                    old.push_str(string);
                    *size = new_size;
                    *shaped = text.layout(string, new_size);
                    let intrinsic = (shaped.width, shaped.height);
                    self.layout.set_intrinsic(layout, Some(intrinsic));
                }
            }
            Kind::Scroll(child) => {
                let old = self.node(id).children[0];
                let new = self.update(old, *child, None, text);
                if new != old {
                    self.node_mut(id).children[0] = new;
                    self.set_layout_children(layout, &[new]);
                }
            }
            Kind::Children(children) => {
                let old = std::mem::take(&mut self.node_mut(id).children);
                let mut changed = old.len() != children.len();
                let mut new = Vec::with_capacity(children.len());
                let mut old = old.into_iter();
                for child in children {
                    new.push(match old.next() {
                        Some(previous) => {
                            let now = self.update(previous, child, None, text);
                            changed |= now != previous;
                            now
                        }
                        None => self.create(child, None, text),
                    });
                }
                for surplus in old {
                    self.destroy(surplus);
                }
                self.finish_children(id, new, changed);
            }
            Kind::Keyed(children) => {
                let old = std::mem::take(&mut self.node_mut(id).children);
                let in_place = old.len() == children.len()
                    && old
                        .iter()
                        .zip(&children)
                        .all(|(&node, (key, _))| self.node(node).key == Some(*key));
                let mut new = Vec::with_capacity(children.len());
                let mut changed = !in_place;
                if in_place {
                    // Nothing was inserted, removed or moved: the common case.
                    for (previous, (key, child)) in old.into_iter().zip(children) {
                        let now = self.update(previous, child, Some(key), text);
                        changed |= now != previous;
                        new.push(now);
                    }
                } else {
                    let mut by_key: HashMap<u64, NodeId> = HashMap::with_capacity(old.len());
                    for node in old {
                        match self.node(node).key {
                            Some(key) => drop(by_key.insert(key, node)),
                            None => self.destroy(node),
                        }
                    }
                    for (key, child) in children {
                        new.push(match by_key.remove(&key) {
                            Some(previous) => self.update(previous, child, Some(key), text),
                            None => self.create(child, Some(key), text),
                        });
                    }
                    for (_, gone) in by_key {
                        self.destroy(gone);
                    }
                }
                self.finish_children(id, new, changed);
            }
        }
        id
    }

    fn finish_children(&mut self, id: NodeId, children: Vec<NodeId>, changed: bool) {
        if changed {
            let layout = self.node(id).layout;
            self.set_layout_children(layout, &children);
        }
        self.node_mut(id).children = children;
    }

    // ---- Layout and paint.

    /// Computes sizes and positions for the whole tree.
    pub fn layout(&mut self) {
        if let Some(root) = self.root {
            let layout = self.node(root).layout;
            self.layout.compute(layout, self.width, self.height);
        }
    }

    /// A node's rectangle, given the top-left corner of its parent's content.
    fn rect(&self, node: &Node<S>, origin: (f32, f32)) -> Rect {
        let placed = self.layout.placement(node.layout);
        Rect::new(origin.0 + placed.x, origin.1 + placed.y, placed.width, placed.height)
    }

    /// Where children of `node` start, which for a scroll node is shifted up
    /// by its scroll position.
    fn child_origin(&self, node: &Node<S>, rect: &Rect) -> (f32, f32) {
        match node.kind {
            NodeKind::Scroll { offset } => (rect.x, rect.y - offset.min(self.max_scroll(node)).max(0.0)),
            _ => (rect.x, rect.y),
        }
    }

    /// How far a scroll node can scroll: its content's height beyond its own.
    fn max_scroll(&self, node: &Node<S>) -> f32 {
        let content = self.layout.placement(self.node(node.children[0]).layout);
        (content.height - self.layout.placement(node.layout).height).max(0.0)
    }

    /// Adds draw commands for everything visible to `scene`.
    pub fn paint(&self, scene: &mut Scene) {
        if let Some(root) = self.root {
            self.paint_node(root, (0.0, 0.0), scene);
        }
    }

    fn paint_node(&self, id: NodeId, origin: (f32, f32), scene: &mut Scene) {
        let node = self.node(id);
        let rect = self.rect(node, origin);
        if !scene.is_visible(&rect) {
            return;
        }
        if node.style.background.is_some() || node.style.border.is_some() {
            let fill = node.style.background.unwrap_or(Color::TRANSPARENT);
            scene.quad(rect, fill, node.style.border, node.style.radius);
        }
        if let NodeKind::Text { color, shaped, .. } = &node.kind {
            scene.text(shaped, rect.x, rect.y, *color);
        }
        let clips = matches!(node.kind, NodeKind::Scroll { .. });
        if clips {
            scene.push_clip(rect);
        }
        let origin = self.child_origin(node, &rect);
        for &child in &node.children {
            self.paint_node(child, origin, scene);
        }
        if clips {
            scene.pop_clip();
        }
    }

    // ---- Events.

    /// The nodes under a point, outermost first.
    fn hit(&self, x: f32, y: f32) -> Vec<NodeId> {
        let mut path = Vec::new();
        let mut next = self.root;
        let mut origin = (0.0, 0.0);
        while let Some(id) = next.take() {
            let node = self.node(id);
            let rect = self.rect(node, origin);
            if !rect.contains(x, y) {
                break;
            }
            path.push(id);
            origin = self.child_origin(node, &rect);
            next = node
                .children
                .iter()
                .copied()
                .find(|&child| self.rect(self.node(child), origin).contains(x, y));
        }
        path
    }

    /// After a scroll element has scrolled, the cursor may be over something
    /// else without having moved. This works that out, as if the cursor had
    /// just arrived where it is, and returns the `on_enter` handler to run.
    ///
    /// Only scroll elements trigger this. Content that an app moves under the
    /// cursor by rebuilding does not, which matches Iced.
    pub fn settle_hover(&mut self) -> Option<Action<S>> {
        if !std::mem::take(&mut self.hover_stale) {
            return None;
        }
        let (x, y) = self.cursor?;
        self.route(Event::CursorMoved { x, y })
    }

    /// Finds what an event means: scrolls a scroll element, or returns the
    /// app's handler to run. Uses the positions from the last layout.
    pub fn route(&mut self, event: Event) -> Option<Action<S>> {
        if let Event::CursorMoved { x, y } = event {
            self.cursor = Some((x, y));
        }
        let (x, y) = self.cursor?;
        let path = self.hit(x, y);
        match event {
            Event::CursorMoved { .. } => {
                let target = path.iter().rev().copied().find(|&id| self.node(id).on_enter.is_some());
                if target == self.entered {
                    return None;
                }
                self.entered = target;
                let handler = self.node(target?).on_enter.clone()?;
                Some(Action(Box::new(move |state| handler(state))))
            }
            Event::MouseDown => {
                let handler = path.iter().rev().find_map(|&id| self.node(id).on_press.clone())?;
                Some(Action(Box::new(move |state| handler(state))))
            }
            Event::MouseUp => None,
            Event::Scroll { lines } => {
                for &id in path.iter().rev() {
                    if let Some(handler) = self.node(id).on_scroll.clone() {
                        return Some(Action(Box::new(move |state| handler(state, lines))));
                    }
                    let max = match self.node(id).kind {
                        NodeKind::Scroll { .. } => self.max_scroll(self.node(id)),
                        _ => continue,
                    };
                    if let NodeKind::Scroll { offset } = &mut self.node_mut(id).kind {
                        *offset = (*offset + lines * PIXELS_PER_LINE).clamp(0.0, max);
                    }
                    self.hover_stale = true;
                    return None;
                }
                None
            }
        }
    }
}
