//! The retained tree, and the diff that patches it to match new elements.

use std::collections::HashMap;
use std::rc::Rc;

use layout::{LayoutId, LayoutTree};
use render::{Color, Quad, Rect, Scene, TextLayout, TextStyle, TextSystem};

use crate::element::{El, Handler, Kind, ScopeEl, ScrollHandler, Style};
use crate::reactive::{Runtime, ScopeId};

/// Pixels one wheel line scrolls a [`crate::scroll`] element. The same as Iced.
const PIXELS_PER_LINE: f32 = 60.0;

/// Lists shorter than this are scanned whole when painting and hit-testing;
/// longer ones are searched for the part in view.
const LINEAR_SCAN_BELOW: usize = 32;

/// How candidate boundaries ([`crate::scope`]) are treated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Every candidate is merged: there is one scope, the root, and any
    /// change re-runs the whole view and diffs it.
    Coarse,
    /// Every candidate is split: each re-runs by itself when a signal it
    /// read changes.
    Fine,
    /// A fixed configuration in between, for measuring: candidates nested
    /// fewer than this many candidates deep are split, and the rest merged.
    /// `SplitToDepth(0)` behaves as `Coarse`.
    SplitToDepth(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct NodeId(u32);

enum NodeKind {
    Children,
    Text {
        text: Rc<str>,
        style: TextStyle,
        color: Color,
        /// Broken into lines at the width the node is given.
        wrap: bool,
        shaped: Rc<TextLayout>,
    },
    Scroll {
        offset: f32,
    },
}

/// A split boundary, kept on the node its view produced.
struct ScopeData<S> {
    id: ScopeId,
    /// How many candidates enclose this one.
    depth: u8,
    def: ScopeEl<S>,
}

struct Node<S> {
    kind: NodeKind,
    parent: Option<NodeId>,
    /// Set for children of a keyed element.
    key: Option<u64>,
    style: Style,
    children: Vec<NodeId>,
    layout: LayoutId,
    scope: Option<ScopeData<S>>,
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

/// What one [`Ui::update`] did to the retained tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BuildStats {
    /// Nodes created.
    pub created: usize,
    /// Nodes removed.
    pub removed: usize,
    /// Nodes that already existed and were patched in place.
    pub kept: usize,
    /// Scopes whose view ran, the root included.
    pub scopes_run: usize,
}

type RootView<S> = Rc<dyn Fn(&mut Runtime) -> El<S>>;

/// What building needs besides the tree itself.
struct Cx<'a> {
    rt: &'a mut Runtime,
    text: &'a mut TextSystem,
}

/// The retained UI tree for an app whose state is `S`.
pub struct Ui<S> {
    mode: Mode,
    nodes: Vec<Option<Node<S>>>,
    free: Vec<u32>,
    root: Option<NodeId>,
    root_view: Option<RootView<S>>,
    root_scope: Option<ScopeId>,
    /// How many candidates enclose the element being created or patched.
    depth: u8,
    /// The node each split scope lives on.
    scope_nodes: HashMap<ScopeId, NodeId>,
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
    pub fn new(width: f32, height: f32, mode: Mode) -> Self {
        Ui {
            mode,
            nodes: Vec::new(),
            free: Vec::new(),
            root: None,
            root_view: None,
            root_scope: None,
            depth: 0,
            scope_nodes: HashMap::new(),
            layout: LayoutTree::new(),
            width,
            height,
            cursor: None,
            entered: None,
            hover_stale: false,
            stats: BuildStats::default(),
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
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

    /// Number of split scopes, the root not included.
    pub fn scopes(&self) -> usize {
        self.scope_nodes.len()
    }

    fn node(&self, id: NodeId) -> &Node<S> {
        self.nodes[id.0 as usize].as_ref().expect("node is alive")
    }

    fn node_mut(&mut self, id: NodeId) -> &mut Node<S> {
        self.nodes[id.0 as usize].as_mut().expect("node is alive")
    }

    /// Whether a candidate at the current nesting depth is split.
    fn splits(&self) -> bool {
        match self.mode {
            Mode::Coarse => false,
            Mode::Fine => true,
            Mode::SplitToDepth(depth) => self.depth < depth,
        }
    }

    // ---- Build: patch the retained tree to match new elements.

    /// Sets the function that describes the whole screen. It runs as the
    /// root scope: on the first [`Ui::update`], and again whenever a signal
    /// it read has changed.
    pub fn mount(&mut self, rt: &mut Runtime, view: impl Fn(&mut Runtime) -> El<S> + 'static) {
        self.root_view = Some(Rc::new(view));
        if self.root_scope.is_none() {
            self.root_scope = Some(rt.create_scope());
        }
    }

    /// Removes every node and split scope. The next [`Ui::update`] builds
    /// the tree again from the root view.
    pub fn clear(&mut self, rt: &mut Runtime) {
        if let Some(root) = self.root.take() {
            self.destroy(root, rt);
        }
    }

    /// Brings the retained tree up to date with the signals: runs the root
    /// view if it has never run, then every scope that is dirty.
    pub fn update(&mut self, rt: &mut Runtime, text: &mut TextSystem) -> BuildStats {
        self.stats = BuildStats::default();
        let (Some(view), Some(root_scope)) = (self.root_view.clone(), self.root_scope) else {
            return self.stats;
        };
        let dirty = rt.take_dirty();
        if self.root.is_none() || rt.is_dirty(root_scope) {
            // The diff runs inside the root scope, so that the views of
            // merged candidates, which run during the diff, subscribe the
            // root to what they read.
            rt.run(root_scope, |rt| {
                let el = view(rt);
                self.stats.scopes_run += 1;
                self.apply_root(el, &mut Cx { rt, text });
            });
        }
        for scope in dirty {
            // A scope may have been run or removed by an earlier one's run.
            if rt.is_dirty(scope)
                && let Some(&node) = self.scope_nodes.get(&scope)
            {
                self.rerun(node, &mut Cx { rt, text });
            }
        }
        self.stats
    }

    /// Makes the retained tree match `root` directly, without a root view.
    /// Signals read while building are not tracked. The root always fills
    /// the window.
    pub fn build(&mut self, root: El<S>, rt: &mut Runtime, text: &mut TextSystem) -> BuildStats {
        self.stats = BuildStats::default();
        self.apply_root(root, &mut Cx { rt, text });
        self.stats
    }

    fn apply_root(&mut self, root: El<S>, cx: &mut Cx<'_>) {
        let root = root.fill();
        self.root = Some(match self.root {
            Some(old) => self.patch(old, root, None, cx),
            None => self.create(root, None, cx),
        });
    }

    /// Runs the view of the split scope on `node` again and patches the
    /// subtree under it.
    fn rerun(&mut self, node: NodeId, cx: &mut Cx<'_>) {
        let data = self.node_mut(node).scope.take().expect("a scope lives on this node");
        let (key, parent) = (self.node(node).key, self.node(node).parent);
        self.stats.scopes_run += 1;
        self.depth = data.depth + 1;
        // The patch runs inside the scope, so that merged candidates below
        // it subscribe this scope to what they read.
        let text = &mut *cx.text;
        let now = cx.rt.run(data.id, |rt| {
            let el = data.def.view(rt);
            self.patch(node, el, key, &mut Cx { rt, text })
        });
        self.depth = 0;
        self.scope_nodes.insert(data.id, now);
        self.node_mut(now).scope = Some(data);
        if now == node {
            return;
        }
        // The view returned another kind of element, so the node was replaced.
        self.node_mut(now).parent = parent;
        match parent {
            Some(parent) => {
                let children = &mut self.node_mut(parent).children;
                let at = children
                    .iter()
                    .position(|&child| child == node)
                    .expect("a node is among its parent's children");
                children[at] = now;
                let (layout, children) = (self.node(parent).layout, self.node(parent).children.clone());
                self.set_layout_children(layout, &children);
            }
            None => self.root = Some(now),
        }
    }

    fn create(&mut self, el: El<S>, key: Option<u64>, cx: &mut Cx<'_>) -> NodeId {
        let (kind, children) = match el.kind {
            Kind::Scope(scope) => {
                let depth = self.depth;
                let node = if self.splits() {
                    let id = cx.rt.create_scope();
                    self.stats.scopes_run += 1;
                    self.depth = depth + 1;
                    let text = &mut *cx.text;
                    let node = cx.rt.run(id, |rt| {
                        let inner = scope.view(rt);
                        self.create(inner, key, &mut Cx { rt, text })
                    });
                    debug_assert!(self.node(node).scope.is_none(), "a scope's view returned another scope");
                    self.node_mut(node).scope = Some(ScopeData { id, depth, def: scope });
                    self.scope_nodes.insert(id, node);
                    node
                } else {
                    let inner = scope.view(cx.rt);
                    self.depth = depth + 1;
                    self.create(inner, key, cx)
                };
                self.depth = depth;
                return node;
            }
            Kind::Children(children) => (
                NodeKind::Children,
                children.into_iter().map(|child| self.create(child, None, cx)).collect(),
            ),
            Kind::Keyed(children) => (
                NodeKind::Children,
                children
                    .into_iter()
                    .map(|(key, child)| self.create(child, Some(key), cx))
                    .collect(),
            ),
            Kind::Text {
                text,
                style,
                color,
                wrap,
            } => {
                // Wrapped text is shaped again at its real width during layout.
                let shaped = cx.text.layout_styled(&text, style, None);
                (
                    NodeKind::Text {
                        text,
                        style,
                        color,
                        wrap,
                        shaped,
                    },
                    Vec::new(),
                )
            }
            Kind::Scroll(child) => (NodeKind::Scroll { offset: 0.0 }, vec![self.create(*child, None, cx)]),
        };
        self.stats.created += 1;
        let layout = self.layout.create(&el.style.layout);
        let wraps = match &kind {
            NodeKind::Text {
                wrap: false, shaped, ..
            } => {
                self.layout.set_intrinsic(layout, Some((shaped.width, shaped.height)));
                false
            }
            NodeKind::Text { wrap: true, .. } => true,
            _ => false,
        };
        self.set_layout_children(layout, &children);
        let node = Node {
            kind,
            parent: None,
            key,
            style: el.style,
            children,
            layout,
            scope: None,
            on_press: el.on_press,
            on_enter: el.on_enter,
            on_scroll: el.on_scroll,
        };
        let id = match self.free.pop() {
            Some(slot) => {
                self.nodes[slot as usize] = Some(node);
                NodeId(slot)
            }
            None => {
                self.nodes.push(Some(node));
                NodeId(self.nodes.len() as u32 - 1)
            }
        };
        if wraps {
            self.layout.set_wrapped(layout, Some(id.0));
        }
        self.adopt(id);
        id
    }

    /// Points the children of `id` back at it.
    fn adopt(&mut self, id: NodeId) {
        for at in 0..self.node(id).children.len() {
            let child = self.node(id).children[at];
            self.node_mut(child).parent = Some(id);
        }
    }

    fn destroy(&mut self, id: NodeId, rt: &mut Runtime) {
        let node = self.nodes[id.0 as usize].take().expect("node is alive");
        self.stats.removed += 1;
        for child in node.children {
            self.destroy(child, rt);
        }
        if let Some(scope) = node.scope {
            rt.dispose_scope(scope.id);
            self.scope_nodes.remove(&scope.id);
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

    /// Makes node `id` match `el`, or replaces it if they are of different
    /// kinds. Returns the node that now stands for `el`.
    fn patch(&mut self, id: NodeId, el: El<S>, key: Option<u64>, cx: &mut Cx<'_>) -> NodeId {
        let el = match el.kind {
            Kind::Scope(scope) if !self.splits() => {
                let inner = scope.view(cx.rt);
                self.depth += 1;
                let now = self.patch(id, inner, key, cx);
                self.depth -= 1;
                return now;
            }
            Kind::Scope(scope) => {
                let Some(mut data) = self.node_mut(id).scope.take() else {
                    // The node was not a scope before: start over.
                    self.destroy(id, cx.rt);
                    return self.create(
                        El {
                            kind: Kind::Scope(scope),
                            ..el
                        },
                        key,
                        cx,
                    );
                };
                if data.def.same_deps(&*scope) && !cx.rt.is_dirty(data.id) {
                    // Nothing this scope depends on changed: leave its whole
                    // subtree as it is.
                    let node = self.node_mut(id);
                    node.key = key;
                    node.scope = Some(data);
                    return id;
                }
                data.def = scope;
                self.stats.scopes_run += 1;
                self.depth += 1;
                let text = &mut *cx.text;
                let now = cx.rt.run(data.id, |rt| {
                    let inner = data.def.view(rt);
                    self.patch(id, inner, key, &mut Cx { rt, text })
                });
                self.depth -= 1;
                self.scope_nodes.insert(data.id, now);
                self.node_mut(now).scope = Some(data);
                return now;
            }
            _ => el,
        };

        // An ordinary element where a split scope used to be.
        if let Some(scope) = self.node_mut(id).scope.take() {
            cx.rt.dispose_scope(scope.id);
            self.scope_nodes.remove(&scope.id);
        }

        let node = self.node_mut(id);
        let same_kind = matches!(
            (&node.kind, &el.kind),
            (NodeKind::Children, Kind::Children(_) | Kind::Keyed(_))
                | (NodeKind::Text { .. }, Kind::Text { .. })
                | (NodeKind::Scroll { .. }, Kind::Scroll(_))
        );
        if !same_kind {
            self.destroy(id, cx.rt);
            return self.create(el, key, cx);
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
            Kind::Scope(_) => unreachable!("scopes were handled above"),
            Kind::Text {
                text: string,
                style: new_style,
                color: new_color,
                wrap: new_wrap,
            } => {
                let NodeKind::Text {
                    text: old,
                    style,
                    color,
                    wrap,
                    shaped,
                } = &mut self.node_mut(id).kind
                else {
                    unreachable!("kinds were checked to match")
                };
                *color = new_color;
                if *old != string || *style != new_style || *wrap != new_wrap {
                    *shaped = cx.text.layout_styled(&string, new_style, None);
                    *old = string;
                    *style = new_style;
                    *wrap = new_wrap;
                    let intrinsic = (shaped.width, shaped.height);
                    if new_wrap {
                        self.layout.set_intrinsic(layout, None);
                        self.layout.set_wrapped(layout, Some(id.0));
                    } else {
                        self.layout.set_wrapped(layout, None);
                        self.layout.set_intrinsic(layout, Some(intrinsic));
                    }
                }
            }
            Kind::Scroll(child) => {
                let old = self.node(id).children[0];
                let new = self.patch(old, *child, None, cx);
                if new != old {
                    self.finish_children(id, vec![new], true);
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
                            let now = self.patch(previous, child, None, cx);
                            changed |= now != previous;
                            now
                        }
                        None => self.create(child, None, cx),
                    });
                }
                for surplus in old {
                    self.destroy(surplus, cx.rt);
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
                        let now = self.patch(previous, child, Some(key), cx);
                        changed |= now != previous;
                        new.push(now);
                    }
                } else {
                    let mut by_key: HashMap<u64, NodeId> = HashMap::with_capacity(old.len());
                    for node in old {
                        match self.node(node).key {
                            Some(key) => drop(by_key.insert(key, node)),
                            None => self.destroy(node, cx.rt),
                        }
                    }
                    for (key, child) in children {
                        new.push(match by_key.remove(&key) {
                            Some(previous) => self.patch(previous, child, Some(key), cx),
                            None => self.create(child, Some(key), cx),
                        });
                    }
                    for (_, gone) in by_key {
                        self.destroy(gone, cx.rt);
                    }
                }
                self.finish_children(id, new, changed);
            }
        }
        id
    }

    /// Stores a node's new children. `changed` says whether the list differs
    /// from before in any way.
    fn finish_children(&mut self, id: NodeId, children: Vec<NodeId>, changed: bool) {
        if changed {
            let layout = self.node(id).layout;
            self.set_layout_children(layout, &children);
        }
        self.node_mut(id).children = children;
        if changed {
            self.adopt(id);
        }
    }

    /// The text of every text node, in tree order. For tests.
    pub fn texts(&self) -> Vec<String> {
        fn walk<S: 'static>(ui: &Ui<S>, id: NodeId, out: &mut Vec<String>) {
            let node = ui.node(id);
            if let NodeKind::Text { text, .. } = &node.kind {
                out.push(text.to_string());
            }
            for &child in &node.children {
                walk(ui, child, out);
            }
        }
        let mut out = Vec::new();
        if let Some(root) = self.root {
            walk(self, root, &mut out);
        }
        out
    }

    // ---- Layout and paint.

    /// Computes sizes and positions for whatever changed since the last
    /// call: nothing, the inside of some fixed-size elements, or the whole
    /// tree. Returns whether anything was laid out.
    pub fn layout(&mut self, text: &mut TextSystem) -> bool {
        let Some(root) = self.root else { return false };
        let root = self.node(root).layout;
        // Wrapping text is shaped at the widths layout tries for it.
        let mut asked: Vec<u32> = Vec::new();
        let nodes = &self.nodes;
        let any = self
            .layout
            .compute_with(root, self.width, self.height, &mut |key, fit| {
                let Some(NodeKind::Text {
                    text: string, style, ..
                }) = nodes[key as usize].as_ref().map(|n| &n.kind)
                else {
                    return (0.0, 0.0);
                };
                asked.push(key);
                let shaped = text.layout_styled(string, *style, fit);
                (shaped.width, shaped.height)
            });
        // Keep, for painting, the shape at the width each one ended up with.
        asked.sort_unstable();
        asked.dedup();
        for key in asked {
            let Some(node) = self.nodes[key as usize].as_mut() else {
                continue;
            };
            // A pixel to spare, so that rounding the width down cannot push
            // the last word of a line onto the next.
            let width = self.layout.placement(node.layout).width + 1.0;
            if let NodeKind::Text {
                text: string,
                style,
                shaped,
                ..
            } = &mut node.kind
            {
                *shaped = text.layout_styled(string, *style, Some(width));
            }
        }
        any
    }

    /// The children of `node` that can overlap the span `from..to` along the
    /// direction the node lays its children out in, given where its content
    /// starts. Children are placed in order along that direction, so in a
    /// long list the first candidate is found by binary search.
    fn children_between<'n>(
        &self,
        node: &'n Node<S>,
        origin: (f32, f32),
        from: (f32, f32),
        to: (f32, f32),
    ) -> &'n [NodeId] {
        let children = &node.children[..];
        if children.len() < LINEAR_SCAN_BELOW {
            return children;
        }
        let column = node.style.layout.direction == layout::Direction::Column;
        let (from, to) = if column {
            (from.1 - origin.1, to.1 - origin.1)
        } else {
            (from.0 - origin.0, to.0 - origin.0)
        };
        let span = |child: &NodeId| {
            let placed = self.layout.placement(self.node(*child).layout);
            if column {
                (placed.y, placed.y + placed.height)
            } else {
                (placed.x, placed.x + placed.width)
            }
        };
        let start = children.partition_point(|child| span(child).1 <= from);
        let len = children[start..].partition_point(|child| span(child).0 < to);
        &children[start..start + len]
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
            // What the cursor is over, for hover styling. Worked out here and
            // not when the cursor moves, so it is right after a rebuild or a
            // scroll as well.
            let hovered = self.cursor.map(|(x, y)| self.hit(x, y)).unwrap_or_default();
            self.paint_node(root, (0.0, 0.0), &hovered, scene);
        }
    }

    fn paint_node(&self, id: NodeId, origin: (f32, f32), hovered: &[NodeId], scene: &mut Scene) {
        let node = self.node(id);
        let rect = self.rect(node, origin);
        if !scene.is_visible(&rect) {
            return;
        }
        let style = &node.style;
        if let Some(shadow) = style.shadow {
            scene.shadow(rect, style.radii, shadow);
        }
        let background = match style.hover_background {
            Some(hover) if hovered.contains(&id) => Some(hover),
            _ => style.background,
        };
        if background.is_some() || style.border.is_some() {
            scene.draw(Quad {
                rect,
                fill: background.unwrap_or(Color::TRANSPARENT),
                border: style.border,
                radii: style.radii,
                rotation: style.rotation,
            });
        }
        if let NodeKind::Text { color, shaped, .. } = &node.kind {
            scene.text(shaped, rect.x, rect.y, *color);
        }
        let clips = matches!(node.kind, NodeKind::Scroll { .. });
        if clips {
            scene.push_clip(rect);
        }
        let origin = self.child_origin(node, &rect);
        let clip = scene.clip();
        for &child in self.children_between(node, origin, (clip.x, clip.y), (clip.right(), clip.bottom())) {
            self.paint_node(child, origin, hovered, scene);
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
            // The point as the smallest span that contains it.
            let near = self.children_between(node, origin, (x, y), (x.next_up(), y.next_up()));
            // Later children are drawn over earlier ones, so they are hit first.
            next = near
                .iter()
                .rev()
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
