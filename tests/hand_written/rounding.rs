use taffy::prelude::*;
use taffy_test_helpers::new_test_tree;

#[test]
fn rounding_doesnt_leave_gaps() {
    // First create an instance of TaffyTree
    let mut taffy = new_test_tree();

    let w_square = Size { width: length(100.3), height: length(100.3) };
    let child_a = taffy.new_leaf(Style { size: w_square, ..Default::default() }).unwrap();
    let child_b = taffy.new_leaf(Style { size: w_square, ..Default::default() }).unwrap();

    let root_node = taffy
        .new_with_children(
            Style {
                size: Size { width: length(963.3333), height: length(1000.) },
                justify_content: JustifyContent::CENTER,
                ..Default::default()
            },
            &[child_a, child_b],
        )
        .unwrap();

    taffy.compute_layout(root_node, Size::MAX_CONTENT).unwrap();
    taffy.print_tree(root_node);

    let layout_a = taffy.layout(child_a).unwrap();
    let layout_b = taffy.layout(child_b).unwrap();
    assert_eq!(layout_a.location.x + layout_a.size.width, layout_b.location.x);
}

#[cfg(feature = "flexbox")]
#[test]
fn fractional_gaps_at_large_main_axis_offsets() {
    use taffy::style::Direction;

    // At this coordinate f32 positions are 0.5 apart. The gap between
    // two children is smaller, but four gaps must still add up to one.
    const START: f32 = 4_194_304.0;
    const EXTENT: f32 = START + 128.0;
    for (axis, direction) in [(FlexDirection::Column, Direction::Ltr), (FlexDirection::Row, Direction::Rtl)] {
        let mut tree = new_test_tree();
        tree.disable_rounding();
        let children = (0..32)
            .map(|_| {
                tree.new_leaf(Style { size: Size { width: length(1.0), height: length(1.0) }, ..Default::default() })
                    .unwrap()
            })
            .collect::<Vec<_>>();
        let column = axis == FlexDirection::Column;
        let mut style = Style {
            direction,
            flex_direction: axis,
            size: Size { width: length(EXTENT), height: length(EXTENT) },
            gap: Size { width: length(0.25), height: length(0.25) },
            ..Default::default()
        };
        if column {
            style.padding.top = length(START);
        }
        let root = tree.new_with_children(style, &children).unwrap();
        tree.compute_layout(root, Size::MAX_CONTENT).unwrap();
        for (i, child) in children.into_iter().enumerate() {
            let location = tree.layout(child).unwrap().location;
            let distance = i as f64 * 1.25;
            let (actual, expected) = if column {
                (location.y, f64::from(START) + distance)
            } else {
                (location.x, f64::from(EXTENT) - 1.0 - distance)
            };
            assert_eq!(actual, expected as f32, "{axis:?} item {i}");
        }
    }
}

#[cfg(feature = "flexbox")]
#[test]
fn equal_flex_grow_children_land_on_rounded_boundaries() {
    // 8824 split 73 ways is not an integer. Each child's rounded edge should
    // be round(i * 8824 / 73); f32 accumulation put child 69 at 8341, not 8340.
    const WIDTH: f32 = 8824.0;
    const COUNT: usize = 73;
    let mut tree = new_test_tree();
    let children =
        (0..COUNT).map(|_| tree.new_leaf(Style { flex_grow: 1.0, ..Default::default() }).unwrap()).collect::<Vec<_>>();
    let root = tree
        .new_with_children(
            Style { size: Size { width: length(WIDTH), height: length(10.0) }, ..Default::default() },
            &children,
        )
        .unwrap();
    tree.compute_layout(root, Size::MAX_CONTENT).unwrap();
    for (i, child) in children.into_iter().enumerate() {
        let layout = tree.layout(child).unwrap();
        let start = (i as f64 * f64::from(WIDTH) / COUNT as f64).round() as f32;
        let end = ((i + 1) as f64 * f64::from(WIDTH) / COUNT as f64).round() as f32;
        assert_eq!(layout.location.x, start, "item {i} start");
        assert_eq!(layout.size.width, end - start, "item {i} width");
    }
}
