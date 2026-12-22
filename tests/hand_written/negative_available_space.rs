#[cfg(test)]
mod negative_available_space {
    use taffy::prelude::*;
    use taffy::{AvailableSpace, LayoutInput, LayoutOutput, NodeId, Overflow, Point, Position};
    use taffy_test_helpers::{TestNodeContext, new_test_tree, test_measure_function};

    /// Lays out a 20px wide container of the given display type with a single leaf whose
    /// horizontal margins (40px) exceed the container width. Returns the leaf's final width
    /// and every `LayoutInput` with a negative known dimension or available space that reached
    /// the leaf's measure function.
    fn layout_with_oversized_margins(display: Display, flex_direction: FlexDirection) -> (f32, Vec<String>) {
        let mut taffy = new_test_tree();
        let leaf = taffy
            .new_leaf_with_context(
                Style {
                    margin: Rect {
                        left: LengthPercentageAuto::length(30.0),
                        right: LengthPercentageAuto::length(10.0),
                        top: zero(),
                        bottom: zero(),
                    },
                    size: Size { width: auto(), height: auto() },
                    ..Default::default()
                },
                TestNodeContext::zero(),
            )
            .unwrap();
        let root = taffy
            .new_with_children(
                Style {
                    display,
                    flex_direction,
                    size: Size { width: length(20.0), height: auto() },
                    grid_template_columns: vec![length(20.0)],
                    ..Default::default()
                },
                &[leaf],
            )
            .unwrap();

        let mut negative_inputs = Vec::new();
        taffy
            .compute_layout_with_measure(
                root,
                Size::MAX_CONTENT,
                |inputs: LayoutInput, node_id: NodeId, context: Option<&mut TestNodeContext>, style: &Style| {
                    let known = inputs.known_dimensions;
                    let avail = inputs.available_space;
                    let is_negative = |value: Option<f32>| value.is_some_and(|v| v < 0.0);
                    let is_negative_avail =
                        |value: AvailableSpace| matches!(value, AvailableSpace::Definite(v) if v < 0.0);
                    if is_negative(known.width)
                        || is_negative(known.height)
                        || is_negative_avail(avail.width)
                        || is_negative_avail(avail.height)
                    {
                        negative_inputs.push(format!("known={known:?} available={avail:?}"));
                    }
                    let output: LayoutOutput = test_measure_function(inputs, node_id, context, style);
                    output
                },
            )
            .unwrap();

        (taffy.layout(leaf).unwrap().size.width, negative_inputs)
    }

    fn assert_floored_at_zero(display: Display, flex_direction: FlexDirection) {
        let (leaf_width, negative_inputs) = layout_with_oversized_margins(display, flex_direction);
        assert!(negative_inputs.is_empty(), "leaf received negative layout inputs: {negative_inputs:?}");
        assert_eq!(leaf_width, 0.0);
    }

    #[test]
    fn block_child_margins_exceed_container_width() {
        assert_floored_at_zero(Display::Block, FlexDirection::Row);
    }

    #[test]
    fn flex_column_child_margins_exceed_container_width() {
        assert_floored_at_zero(Display::Flex, FlexDirection::Column);
    }

    #[test]
    fn grid_child_margins_exceed_container_width() {
        assert_floored_at_zero(Display::Grid, FlexDirection::Row);
    }

    /// Lays out an 8px scroll container whose 12px scrollbar gutters leave no room for a content box, and asserts that
    /// its child is neither measured nor laid out against a negative size.
    fn assert_scrollbar_larger_than_container(display: Display, child: Style) {
        let mut taffy = new_test_tree();
        let leaf = taffy.new_leaf_with_context(child.clone(), TestNodeContext::fixed(10.0, 10.0)).unwrap();
        let root = taffy
            .new_with_children(
                Style {
                    display,
                    overflow: Point { x: Overflow::Scroll, y: Overflow::Scroll },
                    scrollbar_width: 12.0,
                    size: Size { width: length(8.0), height: length(8.0) },
                    ..Default::default()
                },
                &[leaf],
            )
            .unwrap();

        taffy
            .compute_layout_with_measure(root, Size::MAX_CONTENT, |inputs, node_id, context, style| {
                let LayoutInput { known_dimensions, parent_size, available_space, .. } = inputs;
                let available_space = available_space.map(|space| space.into_option());
                for size in [known_dimensions, parent_size, available_space] {
                    let is_negative = |value: Option<f32>| value.is_some_and(|v| v < 0.0);
                    assert!(!is_negative(size.width) && !is_negative(size.height), "{display:?}: {inputs:?}");
                }
                test_measure_function(inputs, node_id, context, style)
            })
            .unwrap();

        let Layout { size, padding, .. } = *taffy.layout(leaf).unwrap();
        assert!(size.width >= 0.0 && size.height >= 0.0, "{display:?}: {size:?}");
        assert!(padding.left >= 0.0 && padding.top >= 0.0, "{display:?}: {padding:?}");
    }

    #[test]
    fn scrollbar_larger_than_container() {
        let percent_sizes =
            Style { padding: Rect { left: percent(0.5), top: percent(0.5), ..zero() }, ..Default::default() };
        let max_size = Style { max_size: Size { width: percent(0.5), height: percent(0.5) }, ..Default::default() };
        let absolute = Style { position: Position::Absolute, ..percent_sizes.clone() };
        for display in [Display::Block, Display::Flex, Display::Grid] {
            for child in [&percent_sizes, &max_size, &absolute] {
                assert_scrollbar_larger_than_container(display, child.clone());
            }
        }
    }

    #[test]
    fn block_stretch_height_with_margin_larger_than_container() {
        let mut taffy = new_test_tree();
        let child = taffy
            .new_leaf(Style {
                size: Size { width: auto(), height: Dimension::stretch() },
                margin: Rect { bottom: length(30.0), ..zero() },
                ..Default::default()
            })
            .unwrap();
        let root = taffy
            .new_with_children(
                Style {
                    display: Display::Block,
                    padding: Rect { bottom: length(1.0), ..zero() },
                    size: Size { width: length(20.0), height: length(20.0) },
                    ..Default::default()
                },
                &[child],
            )
            .unwrap();
        taffy.compute_layout(root, Size::MAX_CONTENT).unwrap();
        assert_eq!(taffy.layout(child).unwrap().size.height, 0.0);
    }
}
