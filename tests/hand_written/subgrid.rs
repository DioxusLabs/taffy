//! Subgrid behavior that isn't covered by the tests generated from Chrome, because Chrome doesn't implement it or
//! because the tests change the tree after it has been laid out
use taffy::prelude::*;
use taffy::{Contain, GridTemplate, GridTemplateArea, GridTemplateAreas, ParsedGridTemplate};
use taffy_test_helpers::new_test_tree;

type Tree = TaffyTree<taffy_test_helpers::TestNodeContext>;

fn template(css: &str) -> GridTemplate {
    if css == "none" { GridTemplate::NONE } else { css.parse::<ParsedGridTemplate<_>>().unwrap().template }
}

fn grid(columns: &str, rows: &str) -> Style {
    Style {
        display: Display::Grid,
        grid_template_columns: template(columns),
        grid_template_rows: template(rows),
        ..Default::default()
    }
}

fn sized(width: f32, height: f32) -> Style {
    Style { size: Size { width: length(width), height: length(height) }, ..Default::default() }
}

/// An item whose width is `auto`
fn with_height(height: f32) -> Style {
    Style { size: Size { width: auto(), height: length(height) }, ..Default::default() }
}

fn layout(tree: &mut Tree, root: NodeId) {
    tree.compute_layout(root, Size::MAX_CONTENT).unwrap();
}

/// The x, y, width and height of a node
fn rect(tree: &Tree, node: NodeId) -> [f32; 4] {
    let layout = tree.layout(node).unwrap();
    [layout.location.x, layout.location.y, layout.size.width, layout.size.height]
}

fn rects(tree: &Tree, nodes: &[NodeId]) -> Vec<[f32; 4]> {
    nodes.iter().map(|node| rect(tree, *node)).collect()
}

/// Lays out `root`, and checks that every node has the same layout as when it's laid out again from scratch
fn assert_incremental_layout_is_correct(tree: &mut Tree, root: NodeId, nodes: &[NodeId]) {
    layout(tree, root);
    let incremental = rects(tree, nodes);
    for node in nodes {
        tree.mark_dirty(*node).unwrap();
    }
    layout(tree, root);
    assert_eq!(incremental, rects(tree, nodes));
}

/// The number of columns depends on the subgrid's width, which is only known after its parent's columns are sized.
/// WebKit gives the same result, but Chrome only repeats the column once.
#[test]
fn auto_fill_columns_of_row_subgrid() {
    let mut tree = new_test_tree();
    let items = [10.0, 80.0, 20.0, 30.0, 40.0].map(|height| tree.new_leaf(with_height(height)).unwrap());
    let style = Style { grid_row: span(2), ..grid("repeat(auto-fill, 100px)", "subgrid") };
    let subgrid = tree.new_with_children(style, &items).unwrap();
    let root_style = Style { size: Size { width: length(300.0), height: auto() }, ..grid("none", "auto auto") };
    let root = tree.new_with_children(root_style, &[subgrid]).unwrap();
    layout(&mut tree, root);

    assert_eq!(rect(&tree, root), [0.0, 0.0, 300.0, 120.0]);
    assert_eq!(
        rects(&tree, &items),
        [
            [0.0, 0.0, 100.0, 10.0],
            [100.0, 0.0, 100.0, 80.0],
            [200.0, 0.0, 100.0, 20.0],
            [0.0, 80.0, 100.0, 30.0],
            [100.0, 80.0, 100.0, 40.0],
        ]
    );
}

/// The number of tracks that an inner subgrid spans depends on the width of the subgrid that it's nested in.
/// WebKit gives the same result.
#[test]
fn auto_fill_columns_containing_column_subgrid() {
    let mut tree = new_test_tree();
    let items = [(50.0, 10.0), (60.0, 30.0), (20.0, 20.0)].map(|(w, h)| tree.new_leaf(sized(w, h)).unwrap());
    let inner_style = Style { grid_column: Line { start: line(1), end: line(-1) }, ..grid("subgrid", "subgrid") };
    let inner = tree.new_with_children(inner_style, &items).unwrap();
    let sibling_style = Style { grid_column: Line { start: line(2), end: line(-1) }, ..with_height(20.0) };
    let sibling = tree.new_leaf(sibling_style).unwrap();
    let outer_style = Style { grid_row: span(2), ..grid("repeat(auto-fill, minmax(100px, 1fr))", "subgrid") };
    let outer = tree.new_with_children(outer_style, &[inner, sibling]).unwrap();
    let root_style = Style { size: Size { width: length(330.0), height: auto() }, ..grid("none", "auto auto") };
    let root = tree.new_with_children(root_style, &[outer]).unwrap();
    layout(&mut tree, root);

    assert_eq!(rect(&tree, root), [0.0, 0.0, 330.0, 50.0]);
    assert_eq!(rect(&tree, inner), [0.0, 0.0, 330.0, 30.0]);
    assert_eq!(rect(&tree, sibling), [110.0, 30.0, 220.0, 20.0]);
    assert_eq!(rects(&tree, &items), [[0.0, 0.0, 50.0, 10.0], [110.0, 0.0, 60.0, 30.0], [220.0, 0.0, 20.0, 20.0]]);
}

/// Firefox and WebKit give the same result, but Chrome doesn't add the percentage padding to the rows
#[test]
fn percentage_margin_and_padding() {
    let mut tree = new_test_tree();
    let items = [(); 4].map(|_| tree.new_leaf(sized(20.0, 10.0)).unwrap());
    let style = Style {
        grid_row: span(2),
        grid_column: span(2),
        padding: percent(0.1),
        margin: percent(0.05),
        ..grid("subgrid", "subgrid")
    };
    let subgrid = tree.new_with_children(style, &items).unwrap();
    let root_style = Style { size: Size { width: length(300.0), height: auto() }, ..grid("1fr 2fr", "auto auto") };
    let root = tree.new_with_children(root_style, &[subgrid]).unwrap();
    layout(&mut tree, root);

    assert_eq!(rect(&tree, root), [0.0, 0.0, 300.0, 110.0]);
    assert_eq!(rect(&tree, subgrid), [15.0, 15.0, 270.0, 80.0]);
    assert_eq!(
        rects(&tree, &items),
        [[30.0, 30.0, 20.0, 10.0], [85.0, 30.0, 20.0, 10.0], [30.0, 40.0, 20.0, 10.0], [85.0, 40.0, 20.0, 10.0],]
    );
}

/// The spec and WebKit give the subgrid a span of 2. Chrome and Firefox give it a span of 1.
#[test]
fn automatic_span_comes_from_line_name_list() {
    let mut tree = new_test_tree();
    let item = tree.new_leaf(with_height(10.0)).unwrap();
    let subgrid = tree.new_with_children(grid("subgrid [x] [y] [z]", "none"), &[item]).unwrap();
    let root = tree.new_with_children(grid("20px 30px 40px", "none"), &[subgrid]).unwrap();
    layout(&mut tree, root);
    assert_eq!(rect(&tree, subgrid), [0.0, 0.0, 50.0, 10.0]);
}

/// Areas are clamped to the subgrid. All browsers give the same result.
#[test]
fn inherits_template_areas() {
    let mut tree = new_test_tree();
    let items = ["a", "b", "c", "d"].map(|name| {
        let line = Line { start: GridPlacement::NamedLine(name.into(), 0), end: GridPlacement::Auto };
        let named = Line { start: line.start.clone(), end: line.start };
        tree.new_leaf(Style { grid_row: named.clone(), grid_column: named, ..Default::default() }).unwrap()
    });
    let style = Style {
        grid_column: Line { start: line(2), end: line(-1) },
        grid_row: Line { start: line(1), end: line(3) },
        ..grid("subgrid", "subgrid")
    };
    let subgrid = tree.new_with_children(style, &items).unwrap();
    let area = |name: &str, row_start, row_end, column_start, column_end| GridTemplateArea {
        name: name.into(),
        row_start,
        row_end,
        column_start,
        column_end,
    };
    let areas = vec![area("a", 1, 3, 1, 3), area("b", 1, 3, 3, 4), area("c", 1, 2, 4, 5), area("d", 2, 3, 4, 5)];
    let root_style = Style {
        grid_template_areas: Some(GridTemplateAreas { areas, row_count: 2, column_count: 4 }),
        ..grid("20px 30px 40px 50px", "10px 20px")
    };
    let root = tree.new_with_children(root_style, &[subgrid]).unwrap();
    layout(&mut tree, root);

    assert_eq!(
        rects(&tree, &items),
        [[0.0, 0.0, 30.0, 30.0], [30.0, 0.0, 40.0, 30.0], [70.0, 0.0, 50.0, 10.0], [70.0, 10.0, 50.0, 20.0],]
    );
}

/// A subgrid can't be the root of an independent formatting context
#[test]
fn contained_grids_are_not_subgrids() {
    let mut tree = new_test_tree();
    let items = [10.0, 20.0].map(|height| tree.new_leaf(with_height(height)).unwrap());
    let style = Style { grid_row: span(2), contain: Contain::LAYOUT, ..grid("none", "subgrid") };
    let contained = tree.new_with_children(style, &items).unwrap();
    let root = tree.new_with_children(grid("none", "50px 50px"), &[contained]).unwrap();
    layout(&mut tree, root);
    // `align-content: normal` stretches the implicit rows
    assert_eq!(rects(&tree, &items), [[0.0, 0.0, 0.0, 10.0], [0.0, 45.0, 0.0, 20.0]]);
}

/// Subgrids don't cache their layout, but changes inside of them must still invalidate their ancestors
#[test]
fn change_inside_nested_subgrids_invalidates_ancestors() {
    let mut tree = new_test_tree();
    let item = tree.new_leaf(sized(10.0, 10.0)).unwrap();
    let inner = tree.new_with_children(grid("subgrid", "none"), &[item]).unwrap();
    let outer = tree.new_with_children(grid("subgrid", "none"), &[inner]).unwrap();
    let sibling = tree.new_leaf(with_height(5.0)).unwrap();
    let root = tree.new_with_children(grid("auto", "none"), &[outer, sibling]).unwrap();
    layout(&mut tree, root);
    assert_eq!(rect(&tree, sibling), [0.0, 10.0, 10.0, 5.0]);

    for size in [50.0, 20.0, 70.0] {
        tree.set_style(item, sized(size, size)).unwrap();
        layout(&mut tree, root);
        assert_eq!(rect(&tree, root), [0.0, 0.0, size, size + 5.0]);
        assert_eq!(rect(&tree, sibling), [0.0, size, size, 5.0]);
    }
}

/// Changing the grid around a subgrid doesn't dirty the subgrid itself
#[test]
fn change_to_parent_updates_subgrid() {
    let mut tree = new_test_tree();
    let items = [10.0, 20.0].map(|height| tree.new_leaf(with_height(height)).unwrap());
    let subgrid_style = Style { grid_row: span(2), ..grid("none", "subgrid") };
    let subgrid = tree.new_with_children(subgrid_style, &items).unwrap();
    let sibling = tree.new_leaf(sized(10.0, 30.0)).unwrap();
    let grid_style = grid("100px 100px", "auto auto");
    let root = tree.new_with_children(grid_style.clone(), &[subgrid, sibling]).unwrap();
    let nodes = [root, subgrid, sibling, items[0], items[1]];
    layout(&mut tree, root);
    assert_eq!(rect(&tree, items[1]), [0.0, 30.0, 100.0, 20.0]);

    let flex_style = Style { display: Display::Flex, ..Default::default() };
    let gap_style = Style { gap: length(7.0), ..grid_style.clone() };
    let tall_rows_style = grid("100px 100px", "80px 90px");
    for style in [&flex_style, &grid_style, &flex_style, &gap_style, &tall_rows_style, &grid_style] {
        tree.set_style(root, style.clone()).unwrap();
        assert_incremental_layout_is_correct(&mut tree, root, &nodes);
    }
    assert_eq!(rect(&tree, items[1]), [0.0, 30.0, 100.0, 20.0]);
}

/// The gutters are wider than the parent's tracks, but the subgrid's lines are still aligned with the parent's
#[test]
fn gap_wider_than_tracks() {
    let mut tree = new_test_tree();
    let full = tree.new_leaf(with_height(10.0)).unwrap();
    tree.set_style(full, Style { grid_column: Line { start: line(1), end: line(-1) }, ..with_height(10.0) }).unwrap();
    let last = tree.new_leaf(Style { grid_column: Line { start: line(4), end: auto() }, ..with_height(10.0) }).unwrap();
    let style =
        Style { grid_column: span(4), gap: Size { width: length(60.0), height: zero() }, ..grid("subgrid", "none") };
    let subgrid = tree.new_with_children(style, &[full, last]).unwrap();
    let root = tree.new_with_children(grid("repeat(4, 40px)", "none"), &[subgrid]).unwrap();
    layout(&mut tree, root);

    assert_eq!(rects(&tree, &[full, last]), [[0.0, 0.0, 160.0, 10.0], [150.0, 10.0, 10.0, 10.0]]);
}

/// Areas are clamped to the subgrid, so `a-end` is its last line and the items are placed in its last column
#[test]
fn own_template_areas_wider_than_subgrid() {
    let mut tree = new_test_tree();
    let items = [0, 1, -1].map(|index| {
        let grid_column = Line { start: GridPlacement::NamedLine("a-end".into(), index), end: auto() };
        tree.new_leaf(Style { grid_column, ..with_height(10.0) }).unwrap()
    });
    let area = GridTemplateArea { name: "a".into(), row_start: 1, row_end: 2, column_start: 2, column_end: 6 };
    let style = Style {
        grid_column: span(2),
        grid_template_areas: Some(GridTemplateAreas { areas: vec![area], row_count: 1, column_count: 5 }),
        ..grid("subgrid", "none")
    };
    let subgrid = tree.new_with_children(style, &items).unwrap();
    let root = tree.new_with_children(grid("repeat(4, 40px)", "none"), &[subgrid]).unwrap();
    layout(&mut tree, root);

    assert_eq!(rects(&tree, &items), [[40.0, 0.0, 40.0, 10.0], [40.0, 10.0, 40.0, 10.0], [40.0, 20.0, 40.0, 10.0]]);
}

/// The subgrid's own columns are sized by its `max-content` width, which is limited by its `max-width`
#[test]
fn max_width_of_row_subgrid() {
    let mut tree = new_test_tree();
    let boxes = [(); 2].map(|_| tree.new_leaf(sized(100.0, 50.0)).unwrap());
    let wrapper = Style { display: Display::Flex, flex_wrap: FlexWrap::Wrap, ..Default::default() };
    let item = tree.new_with_children(wrapper, &boxes).unwrap();
    let style = Style {
        size: Size { width: Dimension::max_content(), height: auto() },
        max_size: Size { width: length(100.0), height: auto() },
        ..grid("none", "subgrid")
    };
    let subgrid = tree.new_with_children(style, &[item]).unwrap();
    let root = tree.new_with_children(grid("none", "none"), &[subgrid]).unwrap();
    layout(&mut tree, root);

    assert_eq!(rect(&tree, subgrid), [0.0, 0.0, 100.0, 100.0]);
}

#[test]
fn normal_gap_differs_from_zero() {
    let layout_with_gap = |gap: Option<LengthPercentage>| {
        let mut tree = new_test_tree();
        let items = [tree.new_leaf(with_height(10.0)).unwrap(), tree.new_leaf(with_height(10.0)).unwrap()];
        let style = Style { grid_column: span(2), gap: Size { width: gap, height: None }, ..grid("subgrid", "none") };
        let subgrid = tree.new_with_children(style, &items).unwrap();
        let root_style = Style { gap: length(20.0), ..grid("100px 100px", "none") };
        let root = tree.new_with_children(root_style, &[subgrid]).unwrap();
        layout(&mut tree, root);
        rects(&tree, &items)
    };

    assert_eq!(layout_with_gap(None), [[0.0, 0.0, 100.0, 10.0], [120.0, 0.0, 100.0, 10.0]]);
    assert_eq!(layout_with_gap(zero()), [[0.0, 0.0, 110.0, 10.0], [110.0, 0.0, 110.0, 10.0]]);
    assert_eq!(layout_with_gap(length(4.0)), [[0.0, 0.0, 108.0, 10.0], [112.0, 0.0, 108.0, 10.0]]);
}

/// The width that a row subgrid's aspect ratio gives it contributes to its parent's columns.
/// Chrome only counts the width of its contents here, but does size the subgrid itself in the same way.
#[test]
fn aspect_ratio_of_row_subgrid_contributes_to_columns() {
    let mut tree = new_test_tree();
    let item = tree.new_leaf(sized(10.0, 10.0)).unwrap();
    let style = Style {
        grid_row: span(2),
        aspect_ratio: Some(0.5),
        justify_self: Some(AlignSelf::START),
        ..grid("none", "subgrid")
    };
    let subgrid = tree.new_with_children(style, &[item]).unwrap();
    let root = tree.new_with_children(grid("auto 50px", "100px 100px"), &[subgrid]).unwrap();
    layout(&mut tree, root);

    assert_eq!(rect(&tree, subgrid), [0.0, 0.0, 100.0, 200.0]);
    assert_eq!(rect(&tree, root), [0.0, 0.0, 150.0, 200.0]);
}
