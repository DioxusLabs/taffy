//! Step 4e of "Resolving Flexible Lengths" must not act on min/max violations that are only rounding errors
#[cfg(feature = "flexbox")]
mod flex_violation_rounding {
    use taffy::prelude::*;

    /// Lays out a row of items given as (flex_basis, flex_shrink, min_width, max_width), and returns their widths
    fn item_widths(container_width: f32, items: &[(f32, f32, f32, Option<f32>)]) -> Vec<f32> {
        item_widths_with_margin(container_width, 0.0, items)
    }

    /// Same as `item_widths`, but the first item has a left margin
    fn item_widths_with_margin(
        container_width: f32,
        first_margin: f32,
        items: &[(f32, f32, f32, Option<f32>)],
    ) -> Vec<f32> {
        let mut taffy: TaffyTree<()> = TaffyTree::new();
        taffy.disable_rounding();
        let children: Vec<_> = items
            .iter()
            .enumerate()
            .map(|(index, &(flex_basis, flex_shrink, min_width, max_width))| {
                let margin_left = if index == 0 { first_margin } else { 0.0 };
                taffy
                    .new_leaf(Style {
                        flex_basis: length(flex_basis),
                        flex_shrink,
                        min_size: Size { width: length(min_width), height: auto() },
                        max_size: Size { width: max_width.map_or(auto(), length), height: auto() },
                        margin: Rect { left: length(margin_left), right: zero(), top: zero(), bottom: zero() },
                        ..Default::default()
                    })
                    .unwrap()
            })
            .collect();
        let root = taffy
            .new_with_children(
                Style { size: Size { width: length(container_width), height: length(10.0) }, ..Default::default() },
                &children,
            )
            .unwrap();
        taffy.compute_layout(root, Size::MAX_CONTENT).unwrap();
        children.iter().map(|&child| taffy.layout(child).unwrap().size.width).collect()
    }

    #[track_caller]
    fn assert_widths(actual: Vec<f32>, expected: &[f32]) {
        assert!(actual.iter().zip(expected).all(|(a, b)| (a - b).abs() < 0.01), "{actual:?} != {expected:?}");
    }

    /// The min violation of the first item and the max violation of the second one cancel each other out
    #[test]
    fn total_violation_of_zero() {
        let widths = item_widths(72.0, &[(168.0, 0.7, 72.0, None), (16.0, 1.0, 0.0, Some(0.0))]);
        assert_widths(widths, &[72.0, 0.0]);
    }

    /// The rounding errors have the scale of the flex bases, even if a negative margin makes the used space small
    #[test]
    fn total_violation_of_zero_with_negative_margin() {
        let items = [(10000.0, 0.7, 9904.0, None), (16.0, 1.0, 0.0, Some(0.0))];
        assert_widths(item_widths_with_margin(72.0, -9832.0, &items), &[9904.0, 0.0]);
    }

    /// The last item shrinks to exactly zero, which isn't a violation, and gets more space once the first is frozen
    #[test]
    fn item_without_violation() {
        let items = [(9.2, 0.6, 0.0, None), (52.2, 0.2, 120.6, None), (279.1, 0.4, 0.0, None)];
        assert_widths(item_widths(116.0, &items), &[0.0, 120.6, 161.94]);
    }
}
