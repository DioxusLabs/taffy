use taffy::prelude::*;

fn assert_fractional_flex_with_gap(container_width: f32, item_style: Style, expected_item_width: f32) {
    let mut taffy: TaffyTree<()> = TaffyTree::new();
    let first = taffy.new_leaf(item_style.clone()).unwrap();
    let second = taffy.new_leaf(item_style).unwrap();
    let root = taffy
        .new_with_children(
            Style {
                display: Display::Flex,
                size: Size { width: length(container_width), height: auto() },
                gap: Size { width: length(20.0), height: zero() },
                ..Default::default()
            },
            &[first, second],
        )
        .unwrap();

    taffy.compute_layout(root, Size::MAX_CONTENT).unwrap();

    assert_eq!(taffy.layout(first).unwrap().size.width, expected_item_width);
    assert_eq!(taffy.layout(second).unwrap().size.width, expected_item_width);
    assert_eq!(taffy.layout(second).unwrap().location.x, expected_item_width + 20.0);
}

#[test]
fn fractional_flex_grow_with_gap() {
    let item_style = Style { flex_basis: length(40.0), flex_grow: 0.25, ..Default::default() };
    assert_fractional_flex_with_gap(200.0, item_style, 65.0);
}

#[test]
fn fractional_flex_shrink_with_gap() {
    let item_style = Style { flex_basis: length(60.0), flex_shrink: 0.25, ..Default::default() };
    assert_fractional_flex_with_gap(100.0, item_style, 50.0);
}
