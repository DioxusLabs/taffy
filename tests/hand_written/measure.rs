#[cfg(test)]
mod measure {
    use taffy::prelude::*;
    use taffy::{LayoutInput, LayoutOutput};
    use taffy_test_helpers::{TestNodeContext, new_test_tree, test_measure_function};

    const HUNDRED_HUNDRED: TestNodeContext = TestNodeContext::fixed(100.0, 100.0);
    const HUNDRED_FIFTY: TestNodeContext = TestNodeContext::fixed(100.0, 50.0);
    const FIFTY_FIFTY: TestNodeContext = TestNodeContext::fixed(50.0, 50.0);

    #[test]
    fn measure_root() {
        let mut taffy = new_test_tree();
        let node = taffy.new_leaf_with_context(Style::default(), HUNDRED_HUNDRED).unwrap();
        taffy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(taffy.layout(node).unwrap().size.width, 100.0);
        assert_eq!(taffy.layout(node).unwrap().size.height, 100.0);
    }

    #[test]
    fn measure_child() {
        let mut taffy = new_test_tree();

        let child = taffy.new_leaf_with_context(Style::default(), HUNDRED_HUNDRED).unwrap();

        let node = taffy.new_with_children(Style::default(), &[child]).unwrap();
        taffy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(taffy.layout(node).unwrap().size.width, 100.0);
        assert_eq!(taffy.layout(node).unwrap().size.height, 100.0);

        assert_eq!(taffy.layout(child).unwrap().size.width, 100.0);
        assert_eq!(taffy.layout(child).unwrap().size.height, 100.0);
    }

    #[test]
    fn measure_child_constraint() {
        let mut taffy = new_test_tree();
        let child = taffy.new_leaf_with_context(Style::default(), HUNDRED_HUNDRED).unwrap();

        let node = taffy
            .new_with_children(
                Style { size: Size { width: Dimension::from_length(50.0), height: auto() }, ..Default::default() },
                &[child],
            )
            .unwrap();

        taffy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        // Parent
        assert_eq!(taffy.layout(node).unwrap().size.width, 50.0);
        assert_eq!(taffy.layout(node).unwrap().size.height, 100.0);
        // Child
        assert_eq!(taffy.layout(child).unwrap().size.width, 100.0);
        assert_eq!(taffy.layout(child).unwrap().size.height, 100.0);
    }

    #[test]
    fn measure_child_constraint_padding_parent() {
        let mut taffy = new_test_tree();
        let child = taffy.new_leaf_with_context(Style::default(), HUNDRED_HUNDRED).unwrap();

        let node = taffy
            .new_with_children(
                Style {
                    size: Size { width: Dimension::from_length(50.0), height: auto() },
                    padding: Rect {
                        left: LengthPercentage::from_length(10.0),
                        right: LengthPercentage::from_length(10.0),
                        top: LengthPercentage::from_length(10.0),
                        bottom: LengthPercentage::from_length(10.0),
                    },
                    ..Default::default()
                },
                &[child],
            )
            .unwrap();
        taffy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(taffy.layout(node).unwrap().location.x, 0.0);
        assert_eq!(taffy.layout(node).unwrap().location.y, 0.0);
        assert_eq!(taffy.layout(node).unwrap().size.width, 50.0);
        assert_eq!(taffy.layout(node).unwrap().size.height, 120.0);

        assert_eq!(taffy.layout(child).unwrap().location.x, 10.0);
        assert_eq!(taffy.layout(child).unwrap().location.y, 10.0);
        assert_eq!(taffy.layout(child).unwrap().size.width, 100.0);
        assert_eq!(taffy.layout(child).unwrap().size.height, 100.0);
    }

    #[test]
    fn measure_child_with_flex_grow() {
        let mut taffy = new_test_tree();
        let child0 = taffy
            .new_leaf(Style {
                size: Size { width: Dimension::from_length(50.0), height: Dimension::from_length(50.0) },
                ..Default::default()
            })
            .unwrap();

        let child1 = taffy.new_leaf_with_context(Style { flex_grow: 1.0, ..Default::default() }, FIFTY_FIFTY).unwrap();

        let node = taffy
            .new_with_children(
                Style { size: Size { width: Dimension::from_length(100.0), height: auto() }, ..Default::default() },
                &[child0, child1],
            )
            .unwrap();

        taffy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(taffy.layout(child1).unwrap().size.width, 50.0);
        assert_eq!(taffy.layout(child1).unwrap().size.height, 50.0);
    }

    #[test]
    fn measure_child_with_flex_shrink() {
        let mut taffy = new_test_tree();
        let child0 = taffy
            .new_leaf(Style {
                size: Size { width: Dimension::from_length(50.0), height: Dimension::from_length(50.0) },
                flex_shrink: 0.0,
                ..Default::default()
            })
            .unwrap();

        let child1 = taffy.new_leaf_with_context(Style::default(), HUNDRED_FIFTY).unwrap();

        let node = taffy
            .new_with_children(
                Style { size: Size { width: Dimension::from_length(100.0), height: auto() }, ..Default::default() },
                &[child0, child1],
            )
            .unwrap();

        taffy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(taffy.layout(child1).unwrap().size.width, 100.0);
        assert_eq!(taffy.layout(child1).unwrap().size.height, 50.0);
    }

    #[test]
    fn remeasure_child_after_growing() {
        let mut taffy = new_test_tree();
        let child0 = taffy
            .new_leaf(Style {
                size: Size { width: Dimension::from_length(50.0), height: Dimension::from_length(50.0) },
                ..Default::default()
            })
            .unwrap();

        let child1 = taffy
            .new_leaf_with_context(
                Style { flex_grow: 1.0, ..Default::default() },
                TestNodeContext::aspect_ratio(10.0, 2.0),
            )
            .unwrap();

        let node = taffy
            .new_with_children(
                Style {
                    size: Size { width: Dimension::from_length(100.0), height: auto() },
                    align_items: AlignItems::START,
                    ..Default::default()
                },
                &[child0, child1],
            )
            .unwrap();

        taffy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(taffy.layout(child1).unwrap().size.width, 50.0);
        assert_eq!(taffy.layout(child1).unwrap().size.height, 100.0);
    }

    #[test]
    fn remeasure_child_after_shrinking() {
        let mut taffy = new_test_tree();

        let child0 = taffy
            .new_leaf(Style {
                size: Size { width: Dimension::from_length(50.0), height: Dimension::from_length(50.0) },
                flex_shrink: 0.0,
                ..Default::default()
            })
            .unwrap();

        let child1 = taffy.new_leaf_with_context(Style::default(), TestNodeContext::aspect_ratio(100.0, 2.0)).unwrap();

        let node = taffy
            .new_with_children(
                Style {
                    size: Size { width: Dimension::from_length(100.0), height: auto() },
                    align_items: AlignItems::START,
                    ..Default::default()
                },
                &[child0, child1],
            )
            .unwrap();

        taffy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(taffy.layout(child1).unwrap().size.width, 100.0);
        assert_eq!(taffy.layout(child1).unwrap().size.height, 200.0);
    }

    #[test]
    fn remeasure_child_after_stretching() {
        let mut taffy: TaffyTree<()> = TaffyTree::new();

        fn custom_measure_function(
            inputs: LayoutInput,
            _node_id: NodeId,
            _node_context: Option<&mut ()>,
            style: &Style,
        ) -> LayoutOutput {
            taffy::compute_leaf_layout(
                inputs,
                style,
                |_, _| 0.0,
                |known_dimensions, _available_space| {
                    let height = known_dimensions.height.unwrap_or(50.0);
                    let width = known_dimensions.width.unwrap_or(height);
                    Size { width, height }
                },
            )
        }

        let child = taffy.new_leaf_with_context(Style::default(), ()).unwrap();

        let node = taffy
            .new_with_children(
                Style {
                    size: Size { width: Dimension::from_length(100.0), height: Dimension::from_length(100.0) },
                    ..Default::default()
                },
                &[child],
            )
            .unwrap();

        taffy.compute_layout_with_measure(node, Size::MAX_CONTENT, custom_measure_function).unwrap();

        assert_eq!(taffy.layout(child).unwrap().size.width, 100.0);
        assert_eq!(taffy.layout(child).unwrap().size.height, 100.0);
    }

    #[test]
    fn width_overrides_measure() {
        let mut taffy = new_test_tree();
        let child = taffy
            .new_leaf_with_context(
                Style { size: Size { width: Dimension::from_length(50.0), height: auto() }, ..Default::default() },
                HUNDRED_HUNDRED,
            )
            .unwrap();

        let node = taffy.new_with_children(Style::default(), &[child]).unwrap();
        taffy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(taffy.layout(child).unwrap().size.width, 50.0);
        assert_eq!(taffy.layout(child).unwrap().size.height, 100.0);
    }

    #[test]
    fn height_overrides_measure() {
        let mut taffy = new_test_tree();
        let child = taffy
            .new_leaf_with_context(
                Style { size: Size { width: auto(), height: Dimension::from_length(50.0) }, ..Default::default() },
                HUNDRED_HUNDRED,
            )
            .unwrap();

        let node = taffy.new_with_children(Style::default(), &[child]).unwrap();
        taffy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(taffy.layout(child).unwrap().size.width, 100.0);
        assert_eq!(taffy.layout(child).unwrap().size.height, 50.0);
    }

    #[test]
    fn flex_basis_overrides_measure() {
        let mut taffy = new_test_tree();
        let child0 = taffy
            .new_leaf(Style { flex_basis: Dimension::from_length(50.0), flex_grow: 1.0, ..Default::default() })
            .unwrap();

        let child1 = taffy
            .new_leaf_with_context(
                Style { flex_basis: Dimension::from_length(50.0), flex_grow: 1.0, ..Default::default() },
                HUNDRED_HUNDRED,
            )
            .unwrap();

        let node = taffy
            .new_with_children(
                Style {
                    size: Size { width: Dimension::from_length(200.0), height: Dimension::from_length(100.0) },
                    ..Default::default()
                },
                &[child0, child1],
            )
            .unwrap();

        taffy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(taffy.layout(child0).unwrap().size.width, 100.0);
        assert_eq!(taffy.layout(child0).unwrap().size.height, 100.0);
        assert_eq!(taffy.layout(child1).unwrap().size.width, 100.0);
        assert_eq!(taffy.layout(child1).unwrap().size.height, 100.0);
    }

    #[test]
    fn stretch_overrides_measure() {
        let mut taffy = new_test_tree();
        let child = taffy.new_leaf_with_context(Style::default(), FIFTY_FIFTY).unwrap();

        let node = taffy
            .new_with_children(
                Style {
                    size: Size { width: Dimension::from_length(100.0), height: Dimension::from_length(100.0) },
                    ..Default::default()
                },
                &[child],
            )
            .unwrap();

        taffy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(taffy.layout(child).unwrap().size.width, 50.0);
        assert_eq!(taffy.layout(child).unwrap().size.height, 100.0);
    }

    #[test]
    fn explicit_min_main_size_skips_min_content_measurement() {
        fn assert_not_min_content(
            inputs: LayoutInput,
            _node_id: NodeId,
            _context: Option<&mut ()>,
            _style: &Style,
        ) -> LayoutOutput {
            assert_ne!(inputs.available_space.width, AvailableSpace::MinContent);
            LayoutOutput::from_outer_size(Size { width: 10.0, height: 10.0 })
        }

        let mut taffy = TaffyTree::new();
        let child = taffy
            .new_leaf_with_context(
                Style { min_size: Size { width: length(10.0), height: auto() }, ..Default::default() },
                (),
            )
            .unwrap();
        let root = taffy.new_with_children(Style::default(), &[child]).unwrap();

        taffy.compute_layout_with_measure(root, Size::MAX_CONTENT, assert_not_min_content).unwrap();
    }

    #[test]
    fn measure_absolute_child() {
        let mut taffy = new_test_tree();
        let child = taffy
            .new_leaf_with_context(Style { position: Position::Absolute, ..Default::default() }, FIFTY_FIFTY)
            .unwrap();

        let node = taffy
            .new_with_children(
                Style {
                    size: Size { width: Dimension::from_length(100.0), height: Dimension::from_length(100.0) },
                    ..Default::default()
                },
                &[child],
            )
            .unwrap();

        taffy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(taffy.layout(child).unwrap().size.width, 50.0);
        assert_eq!(taffy.layout(child).unwrap().size.height, 50.0);
    }

    #[test]
    fn ignore_invalid_measure() {
        let mut taffy = new_test_tree();
        let child = taffy.new_leaf(Style { flex_grow: 1.0, ..Default::default() }).unwrap();

        let node = taffy
            .new_with_children(
                Style {
                    size: Size { width: Dimension::from_length(100.0), height: Dimension::from_length(100.0) },
                    ..Default::default()
                },
                &[child],
            )
            .unwrap();

        taffy.compute_layout_with_measure(node, Size::MAX_CONTENT, test_measure_function).unwrap();

        assert_eq!(taffy.layout(child).unwrap().size.width, 100.0);
        assert_eq!(taffy.layout(child).unwrap().size.height, 100.0);
    }
}

#[cfg(feature = "flexbox")]
mod flex_measurement {
    use taffy::{
        Layout, LayoutFlexboxContainer, LayoutInput, LayoutOutput, LayoutPartialTree, Overflow, Point, RequestedAxis,
        RunMode, TraversePartialTree, compute_flexbox_layout, compute_leaf_layout, prelude::*,
    };

    const CONTAINER: NodeId = NodeId::new(0);
    const CHILD: NodeId = NodeId::new(1);

    struct FlexTree<'a> {
        style: &'a Style,
        child_style: Style,
        children: &'a [NodeId],
    }

    impl TraversePartialTree for FlexTree<'_> {
        type ChildIter<'a>
            = std::iter::Copied<std::slice::Iter<'a, NodeId>>
        where
            Self: 'a;

        fn child_ids(&self, node: NodeId) -> Self::ChildIter<'_> {
            let children = if node == CONTAINER { self.children } else { &[] };
            children.iter().copied()
        }

        fn child_count(&self, node: NodeId) -> usize {
            self.child_ids(node).len()
        }

        fn get_child_id(&self, node: NodeId, index: usize) -> NodeId {
            self.child_ids(node).nth(index).unwrap()
        }
    }

    impl LayoutPartialTree for FlexTree<'_> {
        type CoreContainerStyle<'a>
            = &'a Style
        where
            Self: 'a;
        type CustomIdent = String;

        fn get_core_container_style(&self, node: NodeId) -> Self::CoreContainerStyle<'_> {
            if node == CONTAINER { self.style } else { &self.child_style }
        }

        fn set_unrounded_layout(&mut self, _: NodeId, _: &Layout) {}

        fn compute_intrinsic_widths(
            &mut self,
            _: NodeId,
            _: taffy::IntrinsicWidthsInput,
        ) -> taffy::IntrinsicWidthsOutput {
            taffy::IntrinsicWidthsOutput::default()
        }

        fn compute_child_layout(&mut self, node: NodeId, inputs: LayoutInput) -> LayoutOutput {
            compute_leaf_layout(inputs, self.get_core_container_style(node), |_, _| 0.0, |_, _| Size::ZERO)
        }
    }

    impl LayoutFlexboxContainer for FlexTree<'_> {
        type FlexboxContainerStyle<'a>
            = &'a Style
        where
            Self: 'a;
        type FlexboxItemStyle<'a>
            = &'a Style
        where
            Self: 'a;

        fn get_flexbox_container_style(&self, node: NodeId) -> Self::FlexboxContainerStyle<'_> {
            self.get_core_container_style(node)
        }

        fn get_flexbox_child_style(&self, node: NodeId) -> Self::FlexboxItemStyle<'_> {
            self.get_core_container_style(node)
        }
    }

    fn assert_flex_size(style: Style, known_dimensions: Size<Option<f32>>, axis: RequestedAxis, expected: Size<f32>) {
        for empty in [false, true] {
            let children = if empty { &[][..] } else { &[CHILD] };
            let mut tree = FlexTree { style: &style, child_style: Style::DEFAULT, children };

            let inputs = LayoutInput { run_mode: RunMode::PerformLayout, known_dimensions, ..LayoutInput::HIDDEN };
            let layout = compute_flexbox_layout(&mut tree, CONTAINER, inputs).size;
            let measure = compute_flexbox_layout(
                &mut tree,
                CONTAINER,
                LayoutInput { run_mode: RunMode::ComputeSize, axis, ..inputs },
            )
            .size;

            let requested_size = |size: Size<f32>| match axis {
                RequestedAxis::Both => size,
                RequestedAxis::Horizontal => Size { width: size.width, height: 0.0 },
                RequestedAxis::Vertical => Size { width: 0.0, height: size.height },
            };
            assert_eq!(requested_size(layout), expected, "full layout (empty={empty})");
            assert_eq!(requested_size(measure), expected, "size-only layout (empty={empty})");
        }
    }

    #[test]
    fn known_cross_size_obeys_min_max_and_padding_border_floor() {
        let known_size = |height| Size { width: Some(100.0), height: Some(height) };
        let expected_size = |height| Size { width: 100.0, height };
        let cases = [
            (Style { min_size: Size { width: auto(), height: length(30.0) }, ..Style::DEFAULT }, 20.0, 30.0),
            (Style { max_size: Size { width: auto(), height: length(30.0) }, ..Style::DEFAULT }, 40.0, 30.0),
            (
                Style {
                    padding: Rect { top: length(15.0), ..Rect::zero() },
                    border: Rect { bottom: length(10.0), ..Rect::zero() },
                    overflow: Point { x: Overflow::Scroll, y: Overflow::Visible },
                    scrollbar_width: 6.0,
                    ..Style::DEFAULT
                },
                20.0,
                25.0,
            ),
            (
                Style {
                    padding: Rect { top: length(2.1), ..Rect::zero() },
                    border: Rect { bottom: length(10.2), ..Rect::zero() },
                    overflow: Point { x: Overflow::Scroll, y: Overflow::Visible },
                    scrollbar_width: 6.0,
                    ..Style::DEFAULT
                },
                10.0,
                2.1_f32 + (10.2_f32 + 6.0) - 6.0,
            ),
        ];
        for (style, known_height, expected_height) in cases {
            assert_flex_size(style, known_size(known_height), RequestedAxis::Both, expected_size(expected_height));
        }
    }

    #[test]
    fn horizontal_only_cross_size_obeys_constraints() {
        assert_flex_size(
            Style {
                flex_direction: FlexDirection::Column,
                min_size: Size { width: length(30.0), height: auto() },
                ..Style::DEFAULT
            },
            Size { width: Some(20.0), height: None },
            RequestedAxis::Horizontal,
            Size { width: 30.0, height: 0.0 },
        );
    }

    #[test]
    fn known_fractional_main_size_is_not_reconstructed_from_inner_size() {
        for (flex_direction, expected) in [
            (FlexDirection::Row, Size { width: 12.3, height: 100.0 }),
            (FlexDirection::Column, Size { width: 100.0, height: 12.3 }),
        ] {
            assert_flex_size(
                Style {
                    flex_direction,
                    size: expected.map(length),
                    padding: Rect { top: length(2.1), left: length(2.1), ..Rect::zero() },
                    ..Style::DEFAULT
                },
                Size::NONE,
                RequestedAxis::Both,
                expected,
            );
        }
    }
}
