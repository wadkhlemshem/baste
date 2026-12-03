//! Layout: a thin wrapper over Taffy's flexbox.
//!
//! The tree here mirrors the retained UI tree, one layout node per UI node.
//! Taffy does the flexbox arithmetic; [`LayoutTree`] decides how much of the
//! tree to hand it.

use taffy::prelude::*;
use taffy::{LayoutOutput, Overflow, Point, ScrollableOverflow};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Dim {
    /// As large as the content.
    #[default]
    Auto,
    /// A fixed number of pixels.
    Px(f32),
    /// All the space the parent has left.
    Fill,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Direction {
    Row,
    #[default]
    Column,
}

/// Where children sit in the space their parent has to spare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
    /// Along the direction of the parent only: the first child at the start,
    /// the last at the end, and the spare space shared out between them.
    SpaceBetween,
}

/// Padding on each side, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Padding {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LayoutStyle {
    pub width: Dim,
    pub height: Dim,
    /// The axis children are placed along.
    pub direction: Direction,
    pub padding: Padding,
    /// Space between neighbouring children.
    pub gap: f32,
    /// Where children sit along the direction.
    pub justify: Align,
    /// Where children sit across the direction. `SpaceBetween` acts as `Start`.
    pub align: Align,
    /// The share of the parent's spare space, along the parent's direction,
    /// that this node takes. Zero takes none. Nodes that grow start from
    /// nothing, so equal shares give equal sizes.
    pub grow: f32,
    /// Children may be larger than this node and are clipped to it, instead
    /// of this node growing to fit them.
    pub scroll: bool,
    /// Taken out of the flow and placed at this offset from the parent's
    /// top-left corner. Such a node does not affect its siblings.
    pub absolute: Option<(f32, f32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LayoutId(NodeId);

/// Position relative to the parent, and size, in whole pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Placement {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// What the wrapper keeps per node, stored as Taffy's node context.
#[derive(Debug, Clone, Copy, Default)]
struct Info {
    /// The size of a childless node's own content, such as its text.
    intrinsic: Option<(f32, f32)>,
    /// For a childless node whose content wraps: the key to ask the caller
    /// with for the content's size at a given width.
    wrapped: Option<u32>,
    /// Width and height, if both are fixed. Nothing inside such a node can
    /// change its size, so layout can start from it: a relayout boundary.
    fixed: Option<(f32, f32)>,
    /// The node's style as given. Part of what Taffy is told depends on the
    /// direction of the node's parent, so the style is kept to be converted
    /// again when the node is given to a parent.
    style: LayoutStyle,
    /// Where the node was last placed.
    placement: Placement,
    /// The node is in the list of fixed-size nodes to lay out again.
    queued: bool,
    /// The layout pass that last found no queued fixed-size node at or above
    /// this one. Many queued nodes share their ancestors, and this lets each
    /// ancestor be looked at once per pass.
    clear_in: u32,
    /// The node's unrounded position relative to the root. Rounding works on
    /// these, so that a node laid out by itself rounds as it would in a
    /// layout of the whole tree.
    absolute: (f32, f32),
}

fn fixed_size(style: &LayoutStyle) -> Option<(f32, f32)> {
    match (style.width, style.height) {
        // A node that grows takes its size from its parent, whatever it asks for.
        (Dim::Px(width), Dim::Px(height)) if style.grow == 0.0 => Some((width, height)),
        _ => None,
    }
}

/// A layout tree that recomputes only what a change can affect.
///
/// Taffy caches results per node but marks every ancestor of a change dirty
/// and re-lays out from the root, and its pixel rounding walks the whole tree
/// on every call. On a 75,000-node grid a compute with nothing changed took
/// 2.9 ms, and one with a single text changed took 4.3 ms. So this wrapper:
///
/// - does nothing when no layout input changed since the last compute;
/// - starts layout at the nearest fixed-size ancestor of each change, which
///   is as far as the change can reach;
/// - keeps its own rounded placements, updated only for nodes it laid out.
pub struct LayoutTree {
    taffy: TaffyTree<Info>,
    /// Fixed-size nodes with a change inside them since the last compute.
    dirty: Vec<NodeId>,
    /// A change since the last compute has no fixed-size node above it, so
    /// the whole tree must be laid out.
    dirty_root: bool,
    /// The root and space of the last compute.
    last: Option<(NodeId, f32, f32)>,
    /// Counts the computes that laid out queued nodes. Never zero once one
    /// has run, so a new node's `clear_in` matches no pass.
    pass: u32,
}

impl Default for LayoutTree {
    fn default() -> Self {
        Self::new()
    }
}

fn dimension(dim: Dim) -> Dimension {
    match dim {
        Dim::Auto => Dimension::auto(),
        Dim::Px(px) => Dimension::length(px),
        Dim::Fill => Dimension::percent(1.0),
    }
}

/// The Taffy style for a node, given the direction its parent lays children
/// out in (`None` for a node with no parent).
fn convert(style: &LayoutStyle, parent: Option<Direction>) -> Style {
    // A filling node asks for all of its parent. Across the parent's
    // direction that is all there is to it. Along it, the node is then
    // shrunk to what its siblings leave, which needs it to be shrinkable and
    // to have no minimum size. A node with no parent fills the window.
    let fills_along = match parent {
        Some(Direction::Row) => style.width == Dim::Fill,
        Some(Direction::Column) => style.height == Dim::Fill,
        None => style.width == Dim::Fill || style.height == Dim::Fill,
    };
    let grows = style.grow > 0.0;
    let shrinks = fills_along || grows;
    let overflow = if style.scroll {
        Overflow::Scroll
    } else {
        Overflow::Visible
    };
    let length = LengthPercentage::length;
    let across = match style.align {
        Align::Start | Align::SpaceBetween => AlignItems::START,
        Align::Center => AlignItems::CENTER,
        Align::End => AlignItems::END,
    };
    let along = match style.justify {
        Align::Start => JustifyContent::START,
        Align::Center => JustifyContent::CENTER,
        Align::End => JustifyContent::END,
        Align::SpaceBetween => JustifyContent::SPACE_BETWEEN,
    };
    Style {
        display: Display::Flex,
        flex_direction: match style.direction {
            Direction::Row => FlexDirection::Row,
            Direction::Column => FlexDirection::Column,
        },
        size: Size {
            width: dimension(style.width),
            height: dimension(style.height),
        },
        min_size: if shrinks || style.scroll {
            Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::length(0.0),
            }
        } else {
            Size::auto()
        },
        flex_grow: style.grow,
        flex_basis: if grows {
            Dimension::length(0.0)
        } else {
            Dimension::auto()
        },
        flex_shrink: if shrinks { 1.0 } else { 0.0 },
        align_items: across,
        justify_content: along,
        gap: Size {
            width: length(style.gap),
            height: length(style.gap),
        },
        overflow: Point {
            x: overflow,
            y: overflow,
        },
        scrollbar_width: 0.0,
        padding: Rect {
            left: length(style.padding.left),
            right: length(style.padding.right),
            top: length(style.padding.top),
            bottom: length(style.padding.bottom),
        },
        position: if style.absolute.is_some() {
            Position::Absolute
        } else {
            Position::Relative
        },
        inset: match style.absolute {
            Some((x, y)) => Rect {
                left: LengthPercentageAuto::length(x),
                top: LengthPercentageAuto::length(y),
                right: LengthPercentageAuto::auto(),
                bottom: LengthPercentageAuto::auto(),
            },
            None => Rect::auto(),
        },
        ..Style::default()
    }
}

/// Asked for the size of wrapping content: its key, and the width it has to
/// fit, or `None` for the width it would take on one line.
pub type MeasureWrapped<'a> = &'a mut dyn FnMut(u32, Option<f32>) -> (f32, f32);

fn measure(input: taffy::LayoutInput, info: Option<&mut Info>, wrapped: MeasureWrapped<'_>) -> LayoutOutput {
    let known = input.known_dimensions;
    let (width, height) = match info {
        Some(Info { wrapped: Some(key), .. }) => {
            let fit = known.width.or(match input.available_space.width {
                AvailableSpace::Definite(width) => Some(width),
                AvailableSpace::MinContent => Some(0.0),
                AvailableSpace::MaxContent => None,
            });
            wrapped(*key, fit)
        }
        Some(info) => info.intrinsic.unwrap_or((0.0, 0.0)),
        None => (0.0, 0.0),
    };
    let size = Size {
        width: known.width.unwrap_or(width),
        height: known.height.unwrap_or(height),
    };
    LayoutOutput::from_sizes(size, ScrollableOverflow::ZERO)
}

impl LayoutTree {
    pub fn new() -> Self {
        let mut taffy = TaffyTree::new();
        // Rounding is done here, for the nodes that were laid out.
        taffy.disable_rounding();
        LayoutTree {
            taffy,
            dirty: Vec::new(),
            dirty_root: true,
            last: None,
            pass: 0,
        }
    }

    fn info(&self, id: NodeId) -> &Info {
        self.taffy.get_node_context(id).expect("every node has its info")
    }

    fn info_mut(&mut self, id: NodeId) -> &mut Info {
        self.taffy.get_node_context_mut(id).expect("every node has its info")
    }

    /// Records that layout inside `from` must be redone: from the nearest
    /// fixed-size node at or above it, or from the root if there is none.
    fn invalidate(&mut self, from: Option<NodeId>) {
        let mut next = from;
        while let Some(node) = next {
            let info = self.info_mut(node);
            if info.fixed.is_some() {
                if !info.queued {
                    info.queued = true;
                    self.dirty.push(node);
                }
                return;
            }
            next = self.taffy.parent(node);
            // A subtree that is not attached to the root cannot affect the
            // layout until it is, and attaching it invalidates its parent.
            if next.is_none() && self.last.is_none_or(|(root, ..)| root == node) {
                self.dirty_root = true;
            }
        }
    }

    pub fn create(&mut self, style: &LayoutStyle) -> LayoutId {
        let info = Info {
            fixed: fixed_size(style),
            style: *style,
            ..Info::default()
        };
        LayoutId(
            self.taffy
                .new_leaf_with_context(convert(style, None), info)
                .expect("taffy node creation cannot fail"),
        )
    }

    /// Removes one node. Its children must be removed separately, and its
    /// parent given a new child list.
    pub fn remove(&mut self, id: LayoutId) {
        // If the node is queued for layout, the queue skips it once it is gone.
        if self.last.is_some_and(|(root, ..)| root == id.0) {
            self.last = None;
        }
        self.taffy.remove(id.0).expect("removed a layout node twice");
    }

    pub fn set_style(&mut self, id: LayoutId, style: &LayoutStyle) {
        let parent = self.taffy.parent(id.0).map(|parent| self.info(parent).style.direction);
        self.taffy
            .set_style(id.0, convert(style, parent))
            .expect("layout node exists");
        let old_direction = self.info(id.0).style.direction;
        let info = self.info_mut(id.0);
        info.fixed = fixed_size(style);
        info.style = *style;
        if old_direction != style.direction {
            // The children were converted for the old direction.
            self.reconvert_children(id.0);
        }
        // The node's own size may have changed, which is its parent's business.
        match self.taffy.parent(id.0) {
            Some(parent) => self.invalidate(Some(parent)),
            None => self.dirty_root = true,
        }
    }

    /// Sets the size of a childless node's own content, such as its text.
    pub fn set_intrinsic(&mut self, id: LayoutId, size: Option<(f32, f32)>) {
        self.info_mut(id.0).intrinsic = size;
        self.taffy.mark_dirty(id.0).expect("layout node exists");
        // A fixed-size node's content cannot change its size, and a node
        // with content of its own has no children to lay out.
        if self.info(id.0).fixed.is_none() || self.taffy.child_count(id.0) > 0 {
            self.invalidate(Some(id.0));
        }
    }

    /// Marks a childless node's content as wrapping (or not): its size is
    /// then asked for by `key` during [`LayoutTree::compute_with`], at the
    /// width the node has. Call again when the content changes.
    pub fn set_wrapped(&mut self, id: LayoutId, key: Option<u32>) {
        self.info_mut(id.0).wrapped = key;
        self.taffy.mark_dirty(id.0).expect("layout node exists");
        self.invalidate(Some(id.0));
    }

    /// Converts the style of each child of `parent` again, for the direction
    /// `parent` has now. Only children that fill are affected.
    fn reconvert_children(&mut self, parent: NodeId) {
        let direction = self.info(parent).style.direction;
        for at in 0..self.taffy.child_count(parent) {
            let child = self
                .taffy
                .child_at_index(parent, at)
                .expect("index is below the child count");
            let style = self.info(child).style;
            if style.width == Dim::Fill || style.height == Dim::Fill {
                self.taffy
                    .set_style(child, convert(&style, Some(direction)))
                    .expect("layout node exists");
            }
        }
    }

    pub fn set_children(&mut self, id: LayoutId, children: &[LayoutId]) {
        let children: Vec<NodeId> = children.iter().map(|c| c.0).collect();
        self.taffy.set_children(id.0, &children).expect("layout nodes exist");
        self.reconvert_children(id.0);
        self.invalidate(Some(id.0));
    }

    /// Whether a queued fixed-size node lies above `node`.
    fn is_inside_a_queued_node(&mut self, node: NodeId) -> bool {
        let pass = self.pass;
        let mut above = self.taffy.parent(node);
        let mut inside = false;
        while let Some(ancestor) = above {
            let info = self.info(ancestor);
            if info.clear_in == pass {
                break;
            }
            if info.queued && info.fixed.is_some() {
                inside = true;
                break;
            }
            above = self.taffy.parent(ancestor);
        }
        if !inside {
            // Everything from here up to where the walk stopped is clear.
            let mut next = self.taffy.parent(node);
            while next != above {
                let ancestor = next.expect("the walk above passed this node");
                self.info_mut(ancestor).clear_in = pass;
                next = self.taffy.parent(ancestor);
            }
        }
        inside
    }

    /// Lays out what changed since the last call, in a space of the given
    /// size under `root`. Returns whether any node was laid out.
    pub fn compute(&mut self, root: LayoutId, width: f32, height: f32) -> bool {
        self.compute_with(root, width, height, &mut |_, _| (0.0, 0.0))
    }

    /// As [`LayoutTree::compute`], with a function that sizes wrapping
    /// content (see [`LayoutTree::set_wrapped`]).
    pub fn compute_with(&mut self, root: LayoutId, width: f32, height: f32, wrapped: MeasureWrapped<'_>) -> bool {
        if self.dirty_root || self.last != Some((root.0, width, height)) {
            let space = Size {
                width: AvailableSpace::Definite(width),
                height: AvailableSpace::Definite(height),
            };
            self.taffy
                .compute_layout_with_measure(root.0, space, |input, _node, info, _style| {
                    measure(input, info, &mut *wrapped)
                })
                .expect("layout cannot fail");
            self.store(root.0, (0.0, 0.0), true);
            for node in std::mem::take(&mut self.dirty) {
                if let Some(info) = self.taffy.get_node_context_mut(node) {
                    info.queued = false;
                }
            }
            self.dirty_root = false;
            self.last = Some((root.0, width, height));
            return true;
        }
        // A queued node inside another queued node is left to the outer one,
        // whose layout covers it. Laying a node out as a root makes Taffy
        // forget where its parent put it; that is only safe while the parent
        // is still due to be laid out again, which an outer node laid out
        // earlier in this pass no longer is.
        let queued = std::mem::take(&mut self.dirty);
        self.pass = self.pass.wrapping_add(1).max(1);
        let mut outermost = Vec::with_capacity(queued.len());
        for &node in &queued {
            if self.taffy.get_node_context(node).is_some() && !self.is_inside_a_queued_node(node) {
                outermost.push(node);
            }
        }
        for node in queued {
            if let Some(info) = self.taffy.get_node_context_mut(node) {
                info.queued = false;
            }
        }
        let mut any = false;
        for node in outermost {
            // Removed since it was queued, or no longer of fixed size (in
            // which case the restyle queued something above it).
            let Some(info) = self.taffy.get_node_context_mut(node) else {
                continue;
            };
            let Some((width, height)) = info.fixed else { continue };
            let space = Size {
                width: AvailableSpace::Definite(width),
                height: AvailableSpace::Definite(height),
            };
            self.taffy
                .compute_layout_with_measure(node, space, |input, _node, info, _style| {
                    measure(input, info, &mut *wrapped)
                })
                .expect("layout cannot fail");
            // Laid out as a root, the node was put at the origin. Its place
            // in its parent has not changed, so keep the one on record.
            self.store(node, (0.0, 0.0), false);
            any = true;
        }
        any
    }

    /// Copies Taffy's results for `node` and everything below it into the
    /// placements on record, rounded to whole pixels. `origin` is the
    /// unrounded position of the node's parent relative to the root; rounding
    /// absolute edges keeps neighbours flush. With `with_position` unset, the
    /// node itself keeps the position on record and only its size is copied.
    fn store(&mut self, node: NodeId, origin: (f32, f32), with_position: bool) {
        let layout = self.taffy.unrounded_layout(node);
        let (location, mut size) = (layout.location, layout.size);
        let info = self.info_mut(node);
        if !with_position && let Some((width, height)) = info.fixed {
            // Taffy sizes a childless root by its content. The node's real
            // size is the fixed one it has inside its parent.
            size = Size { width, height };
        }
        if with_position {
            info.absolute = (origin.0 + location.x, origin.1 + location.y);
            info.placement.x = info.absolute.0.round() - origin.0.round();
            info.placement.y = info.absolute.1.round() - origin.1.round();
        }
        let (x, y) = info.absolute;
        info.placement.width = (x + size.width).round() - x.round();
        info.placement.height = (y + size.height).round() - y.round();
        for at in 0..self.taffy.child_count(node) {
            let child = self
                .taffy
                .child_at_index(node, at)
                .expect("index is below the child count");
            self.store(child, (x, y), true);
        }
    }

    /// Where the last [`LayoutTree::compute`] that reached this node placed it.
    pub fn placement(&self, id: LayoutId) -> Placement {
        self.info(id.0).placement
    }

    pub fn len(&self) -> usize {
        self.taffy.total_node_count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(width: f32, height: f32) -> LayoutStyle {
        LayoutStyle {
            width: Dim::Px(width),
            height: Dim::Px(height),
            ..LayoutStyle::default()
        }
    }

    fn at(tree: &LayoutTree, id: LayoutId) -> (f32, f32, f32, f32) {
        let p = tree.placement(id);
        (p.x, p.y, p.width, p.height)
    }

    #[test]
    fn a_column_stacks_fixed_children_and_a_filling_child_takes_the_rest() {
        let mut tree = LayoutTree::new();
        let root = tree.create(&LayoutStyle {
            width: Dim::Fill,
            height: Dim::Fill,
            ..LayoutStyle::default()
        });
        let bar = tree.create(&px(300.0, 32.0));
        let header = tree.create(&px(300.0, 24.0));
        let body = tree.create(&LayoutStyle {
            width: Dim::Fill,
            height: Dim::Fill,
            ..LayoutStyle::default()
        });
        tree.set_children(root, &[bar, header, body]);
        tree.compute(root, 400.0, 200.0);
        assert_eq!(at(&tree, root), (0.0, 0.0, 400.0, 200.0));
        assert_eq!(at(&tree, bar), (0.0, 0.0, 300.0, 32.0));
        assert_eq!(at(&tree, header), (0.0, 32.0, 300.0, 24.0));
        assert_eq!(at(&tree, body), (0.0, 56.0, 400.0, 144.0));
    }

    #[test]
    fn a_row_places_children_side_by_side_and_sizes_to_them() {
        let mut tree = LayoutTree::new();
        let root = tree.create(&LayoutStyle {
            width: Dim::Fill,
            height: Dim::Fill,
            ..LayoutStyle::default()
        });
        let row = tree.create(&LayoutStyle {
            direction: Direction::Row,
            ..LayoutStyle::default()
        });
        let cells: Vec<LayoutId> = (0..3).map(|_| tree.create(&px(100.0, 20.0))).collect();
        tree.set_children(row, &cells);
        tree.set_children(root, &[row]);
        tree.compute(root, 250.0, 100.0);
        // Children keep their size even where the row is wider than the root.
        assert_eq!(at(&tree, row), (0.0, 0.0, 300.0, 20.0));
        assert_eq!(at(&tree, cells[2]), (200.0, 0.0, 100.0, 20.0));
    }

    #[test]
    fn padding_offsets_content_and_intrinsic_size_sizes_a_leaf() {
        let mut tree = LayoutTree::new();
        let cell = tree.create(&LayoutStyle {
            padding: Padding {
                left: 4.0,
                right: 4.0,
                top: 2.0,
                bottom: 2.0,
            },
            ..px(100.0, 20.0)
        });
        let text = tree.create(&LayoutStyle::default());
        tree.set_intrinsic(text, Some((30.0, 16.0)));
        tree.set_children(cell, &[text]);
        tree.compute(cell, 500.0, 500.0);
        assert_eq!(at(&tree, text), (4.0, 2.0, 30.0, 16.0));

        tree.set_intrinsic(text, Some((45.0, 16.0)));
        tree.compute(cell, 500.0, 500.0);
        assert_eq!(at(&tree, text), (4.0, 2.0, 45.0, 16.0));
        assert_eq!(at(&tree, cell), (0.0, 0.0, 100.0, 20.0));
    }

    #[test]
    fn a_scrolling_node_keeps_its_size_and_reports_its_content() {
        let mut tree = LayoutTree::new();
        let root = tree.create(&LayoutStyle {
            width: Dim::Fill,
            height: Dim::Fill,
            ..LayoutStyle::default()
        });
        let scroll = tree.create(&LayoutStyle {
            width: Dim::Fill,
            height: Dim::Fill,
            scroll: true,
            ..LayoutStyle::default()
        });
        let content = tree.create(&LayoutStyle::default());
        let rows: Vec<LayoutId> = (0..50).map(|_| tree.create(&px(100.0, 20.0))).collect();
        tree.set_children(content, &rows);
        tree.set_children(scroll, &[content]);
        tree.set_children(root, &[scroll]);
        tree.compute(root, 300.0, 200.0);
        assert_eq!(at(&tree, scroll), (0.0, 0.0, 300.0, 200.0));
        assert_eq!(at(&tree, content), (0.0, 0.0, 100.0, 1000.0));
        assert_eq!(at(&tree, rows[49]), (0.0, 980.0, 100.0, 20.0));
    }

    #[test]
    fn removing_and_reordering_children_relays_them_out() {
        let mut tree = LayoutTree::new();
        let root = tree.create(&LayoutStyle::default());
        let a = tree.create(&px(10.0, 10.0));
        let b = tree.create(&px(10.0, 30.0));
        tree.set_children(root, &[a, b]);
        tree.compute(root, 100.0, 100.0);
        assert_eq!(tree.placement(b).y, 10.0);
        tree.set_children(root, &[b, a]);
        tree.compute(root, 100.0, 100.0);
        assert_eq!((tree.placement(b).y, tree.placement(a).y), (0.0, 30.0));
        tree.set_children(root, &[a]);
        tree.remove(b);
        tree.compute(root, 100.0, 100.0);
        assert_eq!((tree.placement(a).y, tree.len()), (0.0, 2));
    }

    // ---- Incremental layout must agree with laying everything out afresh.

    #[derive(Clone)]
    struct Model {
        style: LayoutStyle,
        intrinsic: Option<(f32, f32)>,
        children: Vec<usize>,
    }

    struct Rng(u64);

    impl Rng {
        fn below(&mut self, n: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 33) as usize) % n
        }
    }

    fn random_style(rng: &mut Rng) -> LayoutStyle {
        let dim = |rng: &mut Rng| match rng.below(3) {
            0 => Dim::Auto,
            _ => Dim::Px(10.0 + rng.below(8) as f32 * 7.5),
        };
        LayoutStyle {
            width: dim(rng),
            height: dim(rng),
            direction: if rng.below(2) == 0 {
                Direction::Row
            } else {
                Direction::Column
            },
            padding: Padding {
                left: rng.below(3) as f32,
                top: rng.below(3) as f32,
                right: rng.below(2) as f32,
                bottom: rng.below(2) as f32,
            },
            gap: rng.below(3) as f32,
            justify: [Align::Start, Align::Center, Align::End, Align::SpaceBetween][rng.below(4)],
            align: [Align::Start, Align::Center, Align::End][rng.below(3)],
            grow: [0.0, 0.0, 1.0][rng.below(3)],
            scroll: false,
            absolute: None,
        }
    }

    fn random_intrinsic(rng: &mut Rng) -> Option<(f32, f32)> {
        Some((5.0 + rng.below(40) as f32 * 1.3, 15.6))
    }

    /// Builds a layout tree for the model from nothing; returns each model
    /// node's layout id.
    fn build(models: &[Model], node: usize, tree: &mut LayoutTree, ids: &mut Vec<Option<LayoutId>>) -> LayoutId {
        let id = tree.create(&models[node].style);
        if models[node].children.is_empty() {
            tree.set_intrinsic(id, models[node].intrinsic);
        }
        let children: Vec<LayoutId> = models[node]
            .children
            .iter()
            .map(|&c| build(models, c, tree, ids))
            .collect();
        tree.set_children(id, &children);
        ids[node] = Some(id);
        id
    }

    fn reachable(models: &[Model], node: usize, out: &mut Vec<usize>) {
        out.push(node);
        for &child in &models[node].children {
            reachable(models, child, out);
        }
    }

    #[test]
    fn random_edits_give_the_same_placements_as_a_fresh_layout() {
        for seed in 0..30 {
            let mut rng = Rng(seed);
            // Node 0 is the root; it fills the window.
            let mut models = vec![Model {
                style: LayoutStyle {
                    width: Dim::Fill,
                    height: Dim::Fill,
                    ..LayoutStyle::default()
                },
                intrinsic: None,
                children: Vec::new(),
            }];
            for _ in 0..40 {
                let mut live = Vec::new();
                reachable(&models, 0, &mut live);
                let parent = live[rng.below(live.len())];
                models.push(Model {
                    style: random_style(&mut rng),
                    intrinsic: random_intrinsic(&mut rng),
                    children: Vec::new(),
                });
                let child = models.len() - 1;
                models[parent].children.push(child);
            }

            let mut tree = LayoutTree::new();
            let mut ids = vec![None; models.len()];
            let root = build(&models, 0, &mut tree, &mut ids);
            tree.compute(root, 300.0, 200.0);

            for step in 0..200 {
                let mut live = Vec::new();
                reachable(&models, 0, &mut live);
                let node = live[rng.below(live.len())];
                let id = ids[node].unwrap();
                match rng.below(6) {
                    // A leaf's content changes size.
                    0 | 1 if models[node].children.is_empty() => {
                        models[node].intrinsic = random_intrinsic(&mut rng);
                        tree.set_intrinsic(id, models[node].intrinsic);
                    }
                    // A node is restyled.
                    2 if node != 0 => {
                        models[node].style = random_style(&mut rng);
                        tree.set_style(id, &models[node].style);
                    }
                    // Children change order.
                    3 if models[node].children.len() > 1 => {
                        models[node].children.rotate_left(1);
                        let children: Vec<LayoutId> = models[node].children.iter().map(|&c| ids[c].unwrap()).collect();
                        tree.set_children(id, &children);
                    }
                    // A new leaf is added.
                    4 => {
                        models.push(Model {
                            style: random_style(&mut rng),
                            intrinsic: random_intrinsic(&mut rng),
                            children: Vec::new(),
                        });
                        let child = models.len() - 1;
                        let child_id = tree.create(&models[child].style);
                        tree.set_intrinsic(child_id, models[child].intrinsic);
                        ids.push(Some(child_id));
                        models[node].children.push(child);
                        // A node with children has no content of its own.
                        tree.set_intrinsic(id, None);
                        let children: Vec<LayoutId> = models[node].children.iter().map(|&c| ids[c].unwrap()).collect();
                        tree.set_children(id, &children);
                    }
                    // A leaf is removed.
                    5 if node != 0 && models[node].children.is_empty() => {
                        let parent = (0..models.len()).find(|&p| models[p].children.contains(&node)).unwrap();
                        models[parent].children.retain(|&c| c != node);
                        let children: Vec<LayoutId> =
                            models[parent].children.iter().map(|&c| ids[c].unwrap()).collect();
                        tree.set_children(ids[parent].unwrap(), &children);
                        tree.remove(id);
                        ids[node] = None;
                        if models[parent].children.is_empty() {
                            tree.set_intrinsic(ids[parent].unwrap(), models[parent].intrinsic);
                        }
                    }
                    _ => {}
                }
                // Sometimes the window changes size too.
                let (width, height) = if rng.below(10) == 0 {
                    (260.0, 180.0)
                } else {
                    (300.0, 200.0)
                };
                tree.compute(root, width, height);

                let mut fresh = LayoutTree::new();
                let mut fresh_ids = vec![None; models.len()];
                let fresh_root = build(&models, 0, &mut fresh, &mut fresh_ids);
                fresh.compute(fresh_root, width, height);
                let mut live = Vec::new();
                reachable(&models, 0, &mut live);
                for node in live {
                    assert_eq!(
                        tree.placement(ids[node].unwrap()),
                        fresh.placement(fresh_ids[node].unwrap()),
                        "seed {seed} step {step} node {node}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_change_inside_a_fixed_size_node_is_laid_out_without_the_rest() {
        let mut tree = LayoutTree::new();
        let root = tree.create(&LayoutStyle {
            width: Dim::Fill,
            height: Dim::Fill,
            ..LayoutStyle::default()
        });
        let mut texts = Vec::new();
        let rows: Vec<LayoutId> = (0..50)
            .map(|_| {
                let cell = tree.create(&LayoutStyle {
                    padding: Padding {
                        left: 4.0,
                        right: 4.0,
                        ..Padding::default()
                    },
                    ..px(100.0, 20.0)
                });
                let text = tree.create(&LayoutStyle::default());
                tree.set_intrinsic(text, Some((30.0, 16.0)));
                tree.set_children(cell, &[text]);
                texts.push(text);
                cell
            })
            .collect();
        tree.set_children(root, &rows);
        assert!(tree.compute(root, 400.0, 2000.0));
        assert!(
            !tree.compute(root, 400.0, 2000.0),
            "nothing changed, so nothing is laid out"
        );

        tree.set_intrinsic(texts[20], Some((55.0, 16.0)));
        assert!(!tree.dirty_root, "the change stops at the fixed-size cell");
        assert_eq!(tree.dirty, [rows[20].0]);
        tree.set_intrinsic(texts[20], Some((56.0, 16.0)));
        assert_eq!(tree.dirty.len(), 1, "a node is queued once");
        tree.set_intrinsic(texts[20], Some((55.0, 16.0)));
        assert!(tree.compute(root, 400.0, 2000.0));
        assert_eq!(at(&tree, texts[20]), (4.0, 0.0, 55.0, 16.0));
        assert_eq!(
            at(&tree, rows[20]),
            (0.0, 400.0, 100.0, 20.0),
            "the cell stays where it was"
        );

        // A change with no fixed-size node above it reaches the root.
        tree.set_style(rows[3], &px(100.0, 30.0));
        assert!(tree.dirty_root);
        tree.compute(root, 400.0, 2000.0);
        assert_eq!(at(&tree, rows[20]), (0.0, 410.0, 100.0, 20.0));
    }

    fn fill() -> LayoutStyle {
        LayoutStyle {
            width: Dim::Fill,
            height: Dim::Fill,
            ..LayoutStyle::default()
        }
    }

    #[test]
    fn gaps_separate_children_and_growing_children_share_what_is_left() {
        let mut tree = LayoutTree::new();
        let root = tree.create(&LayoutStyle {
            direction: Direction::Row,
            gap: 16.0,
            ..fill()
        });
        let fixed = tree.create(&px(100.0, 50.0));
        let cards: Vec<LayoutId> = (0..3)
            .map(|_| {
                tree.create(&LayoutStyle {
                    grow: 1.0,
                    height: Dim::Px(50.0),
                    ..LayoutStyle::default()
                })
            })
            .collect();
        tree.set_children(root, &[fixed, cards[0], cards[1], cards[2]]);
        tree.compute(root, 448.0, 100.0);
        // 448 - 100 - 3 gaps of 16 leaves 300 for three equal cards.
        assert_eq!(at(&tree, cards[0]), (116.0, 0.0, 100.0, 50.0));
        assert_eq!(at(&tree, cards[2]), (348.0, 0.0, 100.0, 50.0));
    }

    #[test]
    fn children_are_justified_along_and_aligned_across_the_direction() {
        let mut tree = LayoutTree::new();
        let style = |justify, align| LayoutStyle {
            direction: Direction::Row,
            justify,
            align,
            ..px(200.0, 100.0)
        };
        let root = tree.create(&fill());
        let boxes: Vec<LayoutId> = [
            (Align::Center, Align::Center),
            (Align::End, Align::End),
            (Align::SpaceBetween, Align::Start),
        ]
        .into_iter()
        .map(|(justify, align)| tree.create(&style(justify, align)))
        .collect();
        let children: Vec<Vec<LayoutId>> = boxes
            .iter()
            .map(|_| (0..2).map(|_| tree.create(&px(40.0, 20.0))).collect())
            .collect();
        for (parent, kids) in boxes.iter().zip(&children) {
            tree.set_children(*parent, kids);
        }
        tree.set_children(root, &boxes);
        tree.compute(root, 400.0, 400.0);
        assert_eq!(
            (at(&tree, children[0][0]), at(&tree, children[0][1])),
            ((60.0, 40.0, 40.0, 20.0), (100.0, 40.0, 40.0, 20.0))
        );
        assert_eq!(at(&tree, children[1][1]), (160.0, 80.0, 40.0, 20.0));
        assert_eq!(
            (at(&tree, children[2][0]), at(&tree, children[2][1])),
            ((0.0, 0.0, 40.0, 20.0), (160.0, 0.0, 40.0, 20.0))
        );
    }

    #[test]
    fn padding_differs_per_side_and_an_absolute_child_leaves_the_flow() {
        let mut tree = LayoutTree::new();
        let root = tree.create(&LayoutStyle {
            padding: Padding {
                left: 10.0,
                top: 20.0,
                right: 30.0,
                bottom: 40.0,
            },
            ..LayoutStyle::default()
        });
        let first = tree.create(&px(50.0, 50.0));
        let floating = tree.create(&LayoutStyle {
            absolute: Some((7.0, 9.0)),
            ..px(300.0, 300.0)
        });
        let second = tree.create(&px(50.0, 50.0));
        tree.set_children(root, &[first, floating, second]);
        tree.compute(root, 500.0, 500.0);
        assert_eq!(at(&tree, first), (10.0, 20.0, 50.0, 50.0));
        assert_eq!(at(&tree, second), (10.0, 70.0, 50.0, 50.0));
        assert_eq!(at(&tree, floating), (7.0, 9.0, 300.0, 300.0));
        assert_eq!(
            at(&tree, root),
            (0.0, 0.0, 90.0, 160.0),
            "sized by its flow children and padding"
        );
    }

    #[test]
    fn wrapping_content_is_sized_for_the_width_it_gets() {
        let mut tree = LayoutTree::new();
        let root = tree.create(&fill());
        let card = tree.create(&LayoutStyle {
            width: Dim::Fill,
            padding: Padding {
                left: 20.0,
                top: 16.0,
                right: 20.0,
                bottom: 16.0,
            },
            ..LayoutStyle::default()
        });
        let body = tree.create(&LayoutStyle::default());
        tree.set_wrapped(body, Some(7));
        tree.set_children(card, &[body]);
        tree.set_children(root, &[card]);
        // 1,000 px of text on 20 px lines: as many lines as the width needs.
        let mut text = |key: u32, fit: Option<f32>| {
            assert_eq!(key, 7);
            match fit {
                Some(width) if width < 1000.0 => (width, (1000.0 / width.max(1.0)).ceil() * 20.0),
                _ => (1000.0, 20.0),
            }
        };
        tree.compute_with(root, 540.0, 400.0, &mut text);
        assert_eq!(at(&tree, body), (20.0, 16.0, 500.0, 40.0));
        assert_eq!(at(&tree, card), (0.0, 0.0, 540.0, 72.0));
        // A narrower window makes the card taller.
        tree.compute_with(root, 290.0, 400.0, &mut text);
        assert_eq!(at(&tree, body), (20.0, 16.0, 250.0, 80.0));
        assert_eq!(at(&tree, card), (0.0, 0.0, 290.0, 112.0));
    }

    #[test]
    fn filling_across_the_parent_s_direction_does_not_squeeze_along_it() {
        let mut tree = LayoutTree::new();
        let root = tree.create(&fill());
        let scroll = tree.create(&LayoutStyle { scroll: true, ..fill() });
        let content = tree.create(&LayoutStyle {
            width: Dim::Fill,
            ..LayoutStyle::default()
        });
        // Rows as wide as the list, 52 px tall: far more than the window holds.
        let rows: Vec<LayoutId> = (0..100)
            .map(|_| {
                tree.create(&LayoutStyle {
                    width: Dim::Fill,
                    height: Dim::Px(52.0),
                    ..LayoutStyle::default()
                })
            })
            .collect();
        tree.set_children(content, &rows);
        tree.set_children(scroll, &[content]);
        tree.set_children(root, &[scroll]);
        tree.compute(root, 400.0, 300.0);
        assert_eq!(at(&tree, rows[1]), (0.0, 52.0, 400.0, 52.0));
        assert_eq!(at(&tree, content), (0.0, 0.0, 400.0, 5200.0));
        assert_eq!(at(&tree, scroll), (0.0, 0.0, 400.0, 300.0));
    }

    #[test]
    fn replacing_the_children_of_several_fixed_size_nodes_places_them_all() {
        // A row of fixed-size slots, each holding bars standing on its floor,
        // as in a bar chart.
        let slot_style = LayoutStyle {
            direction: Direction::Row,
            align: Align::End,
            gap: 2.0,
            ..px(25.0, 100.0)
        };
        let build = |tree: &mut LayoutTree, bars: usize| {
            let root = tree.create(&fill());
            let chart = tree.create(&LayoutStyle {
                direction: Direction::Row,
                ..LayoutStyle::default()
            });
            let slots: Vec<LayoutId> = (0..4).map(|_| tree.create(&slot_style)).collect();
            for &slot in &slots {
                let children: Vec<LayoutId> = (0..bars).map(|_| tree.create(&px(8.0, 40.0))).collect();
                tree.set_children(slot, &children);
            }
            tree.set_children(chart, &slots);
            tree.set_children(root, &[chart]);
            (root, slots)
        };
        let mut tree = LayoutTree::new();
        let (root, slots) = build(&mut tree, 1);
        tree.compute(root, 400.0, 300.0);

        // Every slot gets two new bars in place of its one.
        let mut bars = Vec::new();
        for &slot in &slots {
            let children: Vec<LayoutId> = (0..2).map(|_| tree.create(&px(8.0, 40.0))).collect();
            tree.set_children(slot, &children);
            bars.push(children);
        }
        tree.compute(root, 400.0, 300.0);
        for (i, &slot) in slots.iter().enumerate() {
            assert_eq!(at(&tree, slot), (25.0 * i as f32, 0.0, 25.0, 100.0), "slot {i}");
            assert_eq!(at(&tree, bars[i][0]), (0.0, 60.0, 8.0, 40.0), "first bar of slot {i}");
            assert_eq!(at(&tree, bars[i][1]), (10.0, 60.0, 8.0, 40.0), "second bar of slot {i}");
        }
    }

    #[test]
    fn a_fixed_size_node_queued_inside_another_keeps_its_place_through_a_later_full_layout() {
        let slot_style = |padding: f32| LayoutStyle {
            direction: Direction::Row,
            align: Align::End,
            padding: Padding {
                left: padding,
                ..Padding::default()
            },
            ..px(25.0, 100.0)
        };
        let mut tree = LayoutTree::new();
        let root = tree.create(&fill());
        let label = tree.create(&LayoutStyle::default());
        tree.set_intrinsic(label, Some((30.0, 10.0)));
        // A fixed-size plot holding a row of fixed-size slots.
        let plot = tree.create(&px(100.0, 100.0));
        let slots_row = tree.create(&LayoutStyle {
            direction: Direction::Row,
            ..LayoutStyle::default()
        });
        let slots: Vec<LayoutId> = (0..4).map(|_| tree.create(&slot_style(4.0))).collect();
        for &slot in &slots {
            let bar = tree.create(&px(17.0, 40.0));
            tree.set_children(slot, &[bar]);
        }
        tree.set_children(slots_row, &slots);
        tree.set_children(plot, &[slots_row]);
        tree.set_children(root, &[label, plot]);
        tree.compute(root, 400.0, 300.0);

        // Each slot is restyled, which queues the plot above it, and gets new
        // children, which queues the slot itself.
        for &slot in &slots {
            tree.set_style(slot, &slot_style(3.0));
            let bars = [tree.create(&px(8.0, 30.0)), tree.create(&px(8.0, 40.0))];
            tree.set_children(slot, &bars);
        }
        tree.compute(root, 400.0, 300.0);
        // Then something outside any fixed-size node changes: a full layout.
        tree.set_intrinsic(label, Some((45.0, 10.0)));
        tree.compute(root, 400.0, 300.0);
        for (i, &slot) in slots.iter().enumerate() {
            assert_eq!(at(&tree, slot), (25.0 * i as f32, 0.0, 25.0, 100.0), "slot {i}");
        }
    }
}
