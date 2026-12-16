use taffy::prelude::*;
use taffy_test_helpers::new_test_tree;

fn item(width: f32, height: f32, margin: Rect<LengthPercentageAuto>) -> Style {
    Style { size: Size { width: length(width), height: length(height) }, margin, ..Default::default() }
}

fn margins(top: bool, right: bool, bottom: bool, left: bool) -> Rect<LengthPercentageAuto> {
    let side = |is_auto: bool| if is_auto { auto() } else { zero() };
    Rect { top: side(top), right: side(right), bottom: side(bottom), left: side(left) }
}

/// Chrome resolves cross-axis auto margins to zero when an item is larger than its line
#[test]
fn cross_axis_auto_margins_of_an_overflowing_item_are_zero() {
    let mut taffy = new_test_tree();
    let both = taffy.new_leaf(item(20.0, 60.0, margins(true, false, true, false))).unwrap();
    let start = taffy.new_leaf(item(20.0, 80.0, margins(true, false, false, false))).unwrap();
    let end = taffy.new_leaf(item(20.0, 70.0, margins(false, false, true, false))).unwrap();
    let row = taffy
        .new_with_children(
            Style {
                display: Display::Flex,
                align_items: AlignItems::CENTER,
                size: Size { width: length(100.0), height: length(40.0) },
                ..Default::default()
            },
            &[both, start, end],
        )
        .unwrap();
    taffy.compute_layout(row, Size::MAX_CONTENT).unwrap();
    for node in [both, start, end] {
        let layout = taffy.layout(node).unwrap();
        assert_eq!(layout.location.y, 0.0);
        assert_eq!(layout.margin.top, 0.0);
        assert_eq!(layout.margin.bottom, 0.0);
    }

    let both = taffy.new_leaf(item(60.0, 20.0, margins(false, true, false, true))).unwrap();
    let start = taffy.new_leaf(item(70.0, 20.0, margins(false, false, false, true))).unwrap();
    let end = taffy.new_leaf(item(80.0, 20.0, margins(false, true, false, false))).unwrap();
    let column = taffy
        .new_with_children(
            Style {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::CENTER,
                size: Size { width: length(40.0), height: length(100.0) },
                ..Default::default()
            },
            &[both, start, end],
        )
        .unwrap();
    taffy.compute_layout(column, Size::MAX_CONTENT).unwrap();
    for node in [both, start, end] {
        let layout = taffy.layout(node).unwrap();
        assert_eq!(layout.location.x, 0.0);
        assert_eq!(layout.margin.left, 0.0);
        assert_eq!(layout.margin.right, 0.0);
    }
}
