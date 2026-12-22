//! Regression test for <https://github.com/DioxusLabs/taffy/issues/1424>.
//!
//! `determine_container_main_size` in the flex algorithm computes an auto-sized container's
//! main size by summing the items' flex base size floored by their main-axis min-size. The
//! max-size clamp was missing, so a column (or row) with an item whose content exceeded its
//! `max-height`/`max-width` grew to the item's unclamped content size.
//!
//! The item itself was always clamped: this covers only the container's auto main size. The
//! four cases in the issue are the cross product of `Overflow::Visible`/`Hidden` (the hidden
//! item is a scroll container) and a `Definite`/`MaxContent` outer available space; a wrap
//! `MinContent` case and the row axis share the same code paths.
#[cfg(test)]
mod flex_auto_main_size_max_clamp {
    use taffy::prelude::*;
    use taffy::style::{FlexDirection, Overflow};
    use taffy::{Point, TaffyTree};
    use taffy_test_helpers::{TestNodeContext, new_test_tree, test_measure_function};

    /// A measured leaf that reports 400x500 regardless of the available space.
    const LEAF: TestNodeContext = TestNodeContext::fixed(400.0, 500.0);

    const AVAILABLE_VISIBLE_DEFINITE: AvailableSpace = AvailableSpace::Definite(600.0);

    fn column_auto_height(overflow: Overflow, available_height: AvailableSpace) -> (f32, f32) {
        let mut tree: TaffyTree<TestNodeContext> = new_test_tree();
        let item = tree
            .new_leaf_with_context(
                Style {
                    max_size: Size { width: auto(), height: length(75.0) },
                    overflow: Point { x: overflow, y: overflow },
                    ..Default::default()
                },
                LEAF,
            )
            .unwrap();
        let column = tree
            .new_with_children(
                Style {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Column,
                    size: Size { width: length(400.0), height: auto() },
                    ..Default::default()
                },
                &[item],
            )
            .unwrap();
        tree.compute_layout_with_measure(
            column,
            Size { width: AvailableSpace::Definite(1000.0), height: available_height },
            test_measure_function,
        )
        .unwrap();
        (tree.layout(column).unwrap().size.height, tree.layout(item).unwrap().size.height)
    }

    #[test]
    fn column_visible_definite_clamps_container_to_item_max_height() {
        let (column, item) = column_auto_height(Overflow::Visible, AVAILABLE_VISIBLE_DEFINITE);
        assert_eq!(item, 75.0);
        assert_eq!(column, 75.0);
    }

    #[test]
    fn column_visible_max_content_clamps_container_to_item_max_height() {
        let (column, item) = column_auto_height(Overflow::Visible, AvailableSpace::MaxContent);
        assert_eq!(item, 75.0);
        assert_eq!(column, 75.0);
    }

    #[test]
    fn column_hidden_definite_clamps_container_to_item_max_height() {
        let (column, item) = column_auto_height(Overflow::Hidden, AVAILABLE_VISIBLE_DEFINITE);
        assert_eq!(item, 75.0);
        assert_eq!(column, 75.0);
    }

    #[test]
    fn column_hidden_max_content_clamps_container_to_item_max_height() {
        let (column, item) = column_auto_height(Overflow::Hidden, AvailableSpace::MaxContent);
        assert_eq!(item, 75.0);
        assert_eq!(column, 75.0);
    }

    #[test]
    fn column_scroll_definite_clamps_container_to_item_max_height() {
        let (column, item) = column_auto_height(Overflow::Scroll, AVAILABLE_VISIBLE_DEFINITE);
        assert_eq!(item, 75.0);
        assert_eq!(column, 75.0);
    }

    #[test]
    fn row_hidden_definite_clamps_container_to_item_max_width() {
        let mut tree: TaffyTree<TestNodeContext> = new_test_tree();
        let item = tree
            .new_leaf_with_context(
                Style {
                    max_size: Size { width: length(75.0), height: auto() },
                    overflow: Point { x: Overflow::Hidden, y: Overflow::Hidden },
                    ..Default::default()
                },
                LEAF,
            )
            .unwrap();
        let row = tree
            .new_with_children(
                Style {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Row,
                    size: Size { width: auto(), height: length(400.0) },
                    ..Default::default()
                },
                &[item],
            )
            .unwrap();
        tree.compute_layout_with_measure(
            row,
            Size { width: AvailableSpace::Definite(1000.0), height: AvailableSpace::Definite(600.0) },
            test_measure_function,
        )
        .unwrap();
        assert_eq!(tree.layout(item).unwrap().size.width, 75.0);
        assert_eq!(tree.layout(row).unwrap().size.width, 75.0);
    }

    /// CSS Flexbox clamps the item's main size as `min(max, basis).max(min)`, so when
    /// `min-height > max-height` the min wins. The container must follow the same rule.
    #[test]
    fn column_min_over_max_resolves_to_min() {
        let mut tree: TaffyTree<TestNodeContext> = new_test_tree();
        let item = tree
            .new_leaf_with_context(
                Style {
                    min_size: Size { width: auto(), height: length(120.0) },
                    max_size: Size { width: auto(), height: length(50.0) },
                    ..Default::default()
                },
                LEAF,
            )
            .unwrap();
        let column = tree
            .new_with_children(
                Style {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Column,
                    size: Size { width: length(400.0), height: auto() },
                    ..Default::default()
                },
                &[item],
            )
            .unwrap();
        tree.compute_layout_with_measure(
            column,
            Size { width: AvailableSpace::Definite(1000.0), height: AvailableSpace::Definite(600.0) },
            test_measure_function,
        )
        .unwrap();
        assert_eq!(tree.layout(item).unwrap().size.height, 120.0);
        assert_eq!(tree.layout(column).unwrap().size.height, 120.0);
    }

    /// A wrapping column under `MinContent` runs through the dedicated
    /// `MinContent if constants.is_wrap` arm; it must clamp by max too.
    #[test]
    fn wrap_column_min_content_clamps_container_to_item_max_height() {
        let mut tree: TaffyTree<TestNodeContext> = new_test_tree();
        let item = tree
            .new_leaf_with_context(
                Style { max_size: Size { width: auto(), height: length(75.0) }, ..Default::default() },
                LEAF,
            )
            .unwrap();
        let column = tree
            .new_with_children(
                Style {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Column,
                    flex_wrap: FlexWrap::Wrap,
                    size: Size { width: length(400.0), height: auto() },
                    ..Default::default()
                },
                &[item],
            )
            .unwrap();
        tree.compute_layout_with_measure(
            column,
            Size { width: AvailableSpace::Definite(1000.0), height: AvailableSpace::MinContent },
            test_measure_function,
        )
        .unwrap();
        assert_eq!(tree.layout(item).unwrap().size.height, 75.0);
        assert_eq!(tree.layout(column).unwrap().size.height, 75.0);
    }

    /// The container must stay at or above the item's `padding + border` floor, even when
    /// `max-height` would clamp it lower.
    #[test]
    fn column_padding_border_floor_is_preserved() {
        let mut tree: TaffyTree<TestNodeContext> = new_test_tree();
        let item = tree
            .new_leaf_with_context(
                Style {
                    max_size: Size { width: auto(), height: length(10.0) },
                    padding: Rect { top: length(20.0), bottom: length(20.0), left: zero(), right: zero() },
                    border: Rect { top: length(5.0), bottom: length(5.0), left: zero(), right: zero() },
                    ..Default::default()
                },
                LEAF,
            )
            .unwrap();
        let column = tree
            .new_with_children(
                Style {
                    display: Display::Flex,
                    flex_direction: FlexDirection::Column,
                    size: Size { width: length(400.0), height: auto() },
                    ..Default::default()
                },
                &[item],
            )
            .unwrap();
        tree.compute_layout_with_measure(
            column,
            Size { width: AvailableSpace::Definite(1000.0), height: AvailableSpace::Definite(600.0) },
            test_measure_function,
        )
        .unwrap();
        // Item's own layout is capped by max-height at 10, below its padding+border of 50.
        // The container's auto main size is floored by the item's padding+border (50) +
        // margin (0), so it must not drop to 10.
        assert_eq!(tree.layout(column).unwrap().size.height, 50.0);
    }
}
