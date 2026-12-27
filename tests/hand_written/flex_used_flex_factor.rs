use taffy::prelude::*;

fn assert_row_layout(width: f32, first_style: Style, second_style: Style, expected: [(f32, f32); 2]) {
    let mut taffy = TaffyTree::<()>::new();
    taffy.disable_rounding();

    let first = taffy.new_leaf(first_style).unwrap();
    let second = taffy.new_leaf(second_style).unwrap();
    let root = taffy
        .new_with_children(
            Style {
                display: Display::Flex,
                size: Size { width: length(width), height: length(10.0) },
                ..Default::default()
            },
            &[first, second],
        )
        .unwrap();
    taffy.compute_layout(root, Size::MAX_CONTENT).unwrap();

    let first = taffy.layout(first).unwrap();
    let second = taffy.layout(second).unwrap();
    assert_eq!([(first.location.x, first.size.width), (second.location.x, second.size.width)], expected);
}

#[test]
fn freezes_zero_grow_factor_on_growing_line() {
    assert_row_layout(
        200.0,
        Style {
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: length(32.0),
            min_size: Size { width: length(50.0), height: auto() },
            ..Default::default()
        },
        Style { flex_grow: 0.25, flex_shrink: 1.0, flex_basis: length(32.0), ..Default::default() },
        [(0.0, 50.0), (50.0, 61.5)],
    );
}

#[test]
fn freezes_zero_shrink_factor_on_shrinking_line() {
    assert_row_layout(
        60.0,
        Style {
            flex_grow: 1.0,
            flex_shrink: 0.0,
            flex_basis: length(50.0),
            max_size: Size { width: length(32.0), height: auto() },
            ..Default::default()
        },
        Style {
            flex_grow: 0.0,
            flex_shrink: 0.25,
            flex_basis: length(60.0),
            min_size: Size { width: length(0.0), height: auto() },
            ..Default::default()
        },
        [(0.0, 32.0), (32.0, 52.0)],
    );
}
