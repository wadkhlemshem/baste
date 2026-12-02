//! Layout: a thin wrapper over Taffy's flexbox.
//!
//! The tree here mirrors the retained UI tree, one layout node per UI node.
//! Taffy caches results per node and recomputes only below nodes marked
//! dirty, which this wrapper does when a style, intrinsic size or child list
//! changes. Whether that is fine-grained enough is a question for M3.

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

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LayoutStyle {
    pub width: Dim,
    pub height: Dim,
    /// The axis children are placed along.
    pub direction: Direction,
    /// Horizontal and vertical padding.
    pub padding: (f32, f32),
    /// Children may be larger than this node and are clipped to it, instead
    /// of this node growing to fit them.
    pub scroll: bool,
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

/// The context Taffy keeps per leaf: its intrinsic size (text, here).
type Intrinsic = (f32, f32);

pub struct LayoutTree {
    taffy: TaffyTree<Intrinsic>,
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

fn convert(style: &LayoutStyle) -> Style {
    // A filling node asks for all of its parent and is then shrunk to what is
    // left, which works on either axis without knowing the parent's direction.
    // Everything else keeps its size.
    let fills = style.width == Dim::Fill || style.height == Dim::Fill;
    let overflow = if style.scroll {
        Overflow::Scroll
    } else {
        Overflow::Visible
    };
    let (horizontal, vertical) = (
        LengthPercentage::length(style.padding.0),
        LengthPercentage::length(style.padding.1),
    );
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
        min_size: if fills || style.scroll {
            Size::zero().map(|_: f32| LengthPercentageAuto::length(0.0))
        } else {
            Size::auto()
        },
        flex_shrink: if fills { 1.0 } else { 0.0 },
        align_items: AlignItems::START,
        overflow: Point {
            x: overflow,
            y: overflow,
        },
        scrollbar_width: 0.0,
        padding: Rect {
            left: horizontal,
            right: horizontal,
            top: vertical,
            bottom: vertical,
        },
        ..Style::default()
    }
}

impl LayoutTree {
    pub fn new() -> Self {
        LayoutTree {
            taffy: TaffyTree::new(),
        }
    }

    pub fn create(&mut self, style: &LayoutStyle) -> LayoutId {
        LayoutId(
            self.taffy
                .new_leaf(convert(style))
                .expect("taffy node creation cannot fail"),
        )
    }

    /// Removes one node. Its children must be removed separately.
    pub fn remove(&mut self, id: LayoutId) {
        self.taffy.remove(id.0).expect("removed a layout node twice");
    }

    pub fn set_style(&mut self, id: LayoutId, style: &LayoutStyle) {
        self.taffy.set_style(id.0, convert(style)).expect("layout node exists");
    }

    /// Sets the size of a childless node's own content, such as its text.
    pub fn set_intrinsic(&mut self, id: LayoutId, size: Option<(f32, f32)>) {
        self.taffy.set_node_context(id.0, size).expect("layout node exists");
    }

    pub fn set_children(&mut self, id: LayoutId, children: &[LayoutId]) {
        // `LayoutId` is a transparent newtype in spirit, but stay safe and copy.
        let children: Vec<NodeId> = children.iter().map(|c| c.0).collect();
        self.taffy.set_children(id.0, &children).expect("layout nodes exist");
    }

    /// Lays out the tree under `root` in a space of the given size.
    pub fn compute(&mut self, root: LayoutId, width: f32, height: f32) {
        let space = Size {
            width: AvailableSpace::Definite(width),
            height: AvailableSpace::Definite(height),
        };
        self.taffy
            .compute_layout_with_measure(root.0, space, |input, _node, intrinsic, _style| {
                let (width, height) = intrinsic.map_or((0.0, 0.0), |size| *size);
                let known = input.known_dimensions;
                let size = Size {
                    width: known.width.unwrap_or(width),
                    height: known.height.unwrap_or(height),
                };
                LayoutOutput::from_sizes(size, ScrollableOverflow::ZERO)
            })
            .expect("layout cannot fail");
    }

    /// Where the last [`LayoutTree::compute`] placed a node.
    pub fn placement(&self, id: LayoutId) -> Placement {
        let layout = self.taffy.layout(id.0).expect("layout node exists");
        Placement {
            x: layout.location.x,
            y: layout.location.y,
            width: layout.size.width,
            height: layout.size.height,
        }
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
            padding: (4.0, 2.0),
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
}
