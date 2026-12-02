//! Computes size using styles and measure functions

use crate::geometry::Size;
#[cfg(feature = "content_size")]
use crate::geometry::{Point, Rect};
use crate::style::CalcHandle;
use crate::style::{AvailableSpace, Overflow};
use crate::tree::{Baselines, CollapsibleMarginSet, RunMode};
use crate::tree::{LayoutInput, LayoutOutput, SizingMode};
use crate::util::MaybeMath;
use crate::util::debug::debug_log;
use crate::util::sys::f32_max;
use crate::util::{MaybeResolve, ResolveOrZero};
use crate::{BoxSizing, CoreStyle};
use core::unreachable;

/// Compute the size of a leaf node (node with no children)
///
/// A definite `inputs.available_space` is treated as the space available to the node's border box:
/// the caller is expected to have already subtracted the node's margins from it.
pub fn compute_leaf_layout<MeasureFunction>(
    inputs: LayoutInput,
    style: &impl CoreStyle,
    resolve_calc_value: impl Fn(CalcHandle, f32) -> f32,
    measure_function: MeasureFunction,
) -> LayoutOutput
where
    MeasureFunction: FnOnce(Size<Option<f32>>, Size<AvailableSpace>) -> Size<f32>,
{
    let LayoutInput { known_dimensions, parent_size, available_space, sizing_mode, run_mode, .. } = inputs;

    // Note: both horizontal and vertical percentage padding/borders are resolved against the container's inline size (i.e. width).
    // This is not a bug, but is how CSS is specified (see: https://developer.mozilla.org/en-US/docs/Web/CSS/padding#values)
    let padding = style.padding().resolve_or_zero(parent_size.width, &resolve_calc_value);
    let border = style.border().resolve_or_zero(parent_size.width, &resolve_calc_value);
    let padding_border = padding + border;
    let pb_sum = padding_border.sum_axes();
    let box_sizing_adjustment = if style.box_sizing() == BoxSizing::ContentBox { pb_sum } else { Size::ZERO };

    // Resolve node's preferred/min/max sizes (width/heights) against the available space (percentages resolve to pixel values)
    // For ContentSize mode, we pretend that the node has no size styles as these should be ignored.
    let (style_size, node_min_size, node_max_size, aspect_ratio) = match sizing_mode {
        SizingMode::ContentSize => (Size::NONE, Size::NONE, Size::NONE, None),
        SizingMode::InherentSize => {
            let aspect_ratio = style.aspect_ratio();
            let style_size =
                style.size().maybe_resolve(parent_size, &resolve_calc_value).maybe_add(box_sizing_adjustment);
            let style_min_size = style
                .min_size()
                .maybe_resolve(parent_size, &resolve_calc_value)
                .maybe_apply_aspect_ratio(aspect_ratio)
                .maybe_add(box_sizing_adjustment);
            let style_max_size =
                style.max_size().maybe_resolve(parent_size, &resolve_calc_value).maybe_add(box_sizing_adjustment);

            (style_size, style_min_size, style_max_size, aspect_ratio)
        }
    };

    let clamp_width = |width: f32| width.maybe_clamp(node_min_size.width, node_max_size.width).max(pb_sum.width);
    let clamp_height = |height: f32| height.maybe_clamp(node_min_size.height, node_max_size.height).max(pb_sum.height);
    let height_from_width = |width, ratio| (width - box_sizing_adjustment.width) / ratio + box_sizing_adjustment.height;

    // Merge the caller's dimensions before transferring a styled size through the ratio. A dimension
    // resolved independently on the other axis takes precedence over the transferred size.
    let mut node_size = known_dimensions.or(style_size);
    if let Some(ratio) = aspect_ratio {
        match (node_size.width, node_size.height) {
            (Some(width), None) if style_size.width.is_some() => {
                node_size.height = Some(height_from_width(clamp_width(width), ratio));
            }
            (None, Some(height)) if style_size.height.is_some() => {
                let height = clamp_height(height) - box_sizing_adjustment.height;
                node_size.width = Some(height * ratio + box_sizing_adjustment.width);
            }
            _ => {}
        }
    }

    let resolve_size = |size: Size<f32>| {
        let width = clamp_width(size.width);
        let height = match (node_size.height, aspect_ratio) {
            // With no resolved height, the aspect ratio provides a floor for measured content.
            (None, Some(ratio)) => f32_max(size.height, height_from_width(width, ratio)),
            _ => size.height,
        };
        Size { width, height: clamp_height(height) }
    };

    // Scrollbar gutters are reserved when the `overflow` property is set to `Overflow::Scroll`.
    // However, the axis are switched (transposed) because a node that scrolls vertically needs
    // *horizontal* space to be reserved for a scrollbar
    let scrollbar_gutter = style.overflow().transpose().map(|overflow| match overflow {
        Overflow::Scroll => style.scrollbar_width(),
        _ => 0.0,
    });
    // TODO: make side configurable based on the `direction` property
    let mut content_box_inset = padding_border;
    content_box_inset.right += scrollbar_gutter.x;
    content_box_inset.bottom += scrollbar_gutter.y;

    let has_styles_preventing_being_collapsed_through = !style.is_block()
        || style.overflow().x.is_scroll_container()
        || style.overflow().y.is_scroll_container()
        || style.position().is_out_of_flow()
        || style.contain().establishes_independent_formatting_context()
        || padding.top > 0.0
        || padding.bottom > 0.0
        || border.top > 0.0
        || border.bottom > 0.0
        || matches!(node_size.height, Some(h) if h > 0.0)
        || matches!(node_min_size.height, Some(h) if h > 0.0);

    debug_log!("LEAF");
    debug_log!("node_size", dbg:node_size);
    debug_log!("min_size ", dbg:node_min_size);
    debug_log!("max_size ", dbg:node_max_size);

    // Return early if both width and height are known
    if run_mode == RunMode::ComputeSize && has_styles_preventing_being_collapsed_through {
        if let Size { width: Some(width), height: Some(height) } = node_size {
            return LayoutOutput {
                size: resolve_size(Size { width, height }),
                #[cfg(feature = "content_size")]
                scrollable_overflow_rect: crate::tree::ScrollableOverflow::ZERO,
                baselines: Baselines::NONE,
                top_margin: CollapsibleMarginSet::ZERO,
                bottom_margin: CollapsibleMarginSet::ZERO,
                margins_can_collapse_through: false,
                oof_candidates: crate::tree::OofCandidates::NONE,
                oof_positioning_area: None,
            };
        };
    }

    // Compute available space
    let available_space = Size {
        width: available_space.width.maybe_set(node_size.width).map_definite_value(|size| {
            size.maybe_clamp(node_min_size.width, node_max_size.width) - content_box_inset.horizontal_axis_sum()
        }),
        height: available_space.height.maybe_set(node_size.height).map_definite_value(|size| {
            size.maybe_clamp(node_min_size.height, node_max_size.height) - content_box_inset.vertical_axis_sum()
        }),
    };

    // Measure node
    let measured_size = measure_function(
        match run_mode {
            RunMode::ComputeSize => known_dimensions,
            RunMode::PerformLayout => Size::NONE,
            RunMode::PerformHiddenLayout => unreachable!(),
        },
        available_space,
    );
    let size = resolve_size(node_size.unwrap_or(measured_size + content_box_inset.sum_axes()));

    // A scroll container's own padding at the end of the content is part of its scrollable
    // overflow region, so it is included in the overflow rect. Boxes that are not scroll
    // containers do not extend their overflow region by their own padding.
    #[cfg(feature = "content_size")]
    let scrollable_overflow_rect = {
        let is_scroll_container = style.overflow().x.is_scroll_container() || style.overflow().y.is_scroll_container();
        let is_rtl = style.direction().is_rtl();
        let start_padding = if is_rtl { padding.right } else { padding.left };
        let end_padding = if is_rtl { padding.left } else { padding.right };
        let client_width = (size.width - border.horizontal_axis_sum() - scrollbar_gutter.x).max(0.0);
        let content_end = start_padding + measured_size.width + if is_scroll_container { end_padding } else { 0.0 };
        let rect = Rect {
            left: if is_rtl { (client_width - content_end).min(0.0) } else { 0.0 },
            right: if is_rtl { client_width } else { content_end },
            top: 0.0,
            bottom: padding.top + measured_size.height + if is_scroll_container { padding.bottom } else { 0.0 },
        };
        super::common::scrollable_overflow::finalize_scrollable_overflow(
            rect,
            size - border.sum_axes() - Size { width: scrollbar_gutter.x, height: scrollbar_gutter.y },
            Point { x: is_rtl, y: false },
            is_scroll_container,
        )
    };

    LayoutOutput {
        size,
        #[cfg(feature = "content_size")]
        scrollable_overflow_rect,
        baselines: Baselines::NONE,
        top_margin: CollapsibleMarginSet::ZERO,
        bottom_margin: CollapsibleMarginSet::ZERO,
        margins_can_collapse_through: !has_styles_preventing_being_collapsed_through
            && size.height == 0.0
            && measured_size.height == 0.0,
        oof_candidates: crate::tree::OofCandidates::NONE,
        oof_positioning_area: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style_helpers::{FromLength, TaffyAuto};
    use crate::{Dimension, LengthPercentage, LengthPercentageAuto, Style};

    fn assert_leaf_size(
        style: Style,
        known_dimensions: Size<Option<f32>>,
        measured_size: Size<f32>,
        expected_size: Size<f32>,
        measure_for_size: bool,
    ) {
        for run_mode in [RunMode::ComputeSize, RunMode::PerformLayout] {
            let inputs = LayoutInput { run_mode, known_dimensions, ..LayoutInput::HIDDEN };
            let mut measured = false;
            let output = compute_leaf_layout(
                inputs,
                &style,
                |_, _| 0.0,
                |_, _| {
                    measured = true;
                    measured_size
                },
            );
            assert_eq!(output.size, expected_size, "{run_mode:?}");
            assert_eq!(measured, run_mode == RunMode::PerformLayout || measure_for_size, "{run_mode:?}");
        }
    }

    #[test]
    fn aspect_ratio_preserves_independently_definite_axes() {
        let style = Style {
            size: Size { width: Dimension::from_length(100.0), height: Dimension::from_length(20.0) },
            aspect_ratio: Some(2.0),
            ..Style::default()
        };
        assert_leaf_size(style.clone(), Size::NONE, Size::ZERO, Size { width: 100.0, height: 20.0 }, false);
        assert_leaf_size(
            style,
            Size { width: Some(120.0), height: None },
            Size::ZERO,
            Size { width: 120.0, height: 20.0 },
            false,
        );
        assert_leaf_size(
            Style { aspect_ratio: Some(2.0), ..Style::default() },
            Size::new(100.0, 20.0),
            Size::ZERO,
            Size { width: 100.0, height: 20.0 },
            false,
        );
    }

    #[test]
    fn aspect_ratio_uses_clamped_source_and_content_box_for_auto_height() {
        let style = Style {
            box_sizing: BoxSizing::ContentBox,
            size: Size { width: Dimension::from_length(80.0), height: Dimension::AUTO },
            padding: crate::Rect { right: LengthPercentage::from_length(20.0), ..crate::Rect::zero() },
            border: crate::Rect { top: LengthPercentage::from_length(4.0), ..crate::Rect::zero() },
            aspect_ratio: Some(2.0),
            ..Style::default()
        };
        assert_leaf_size(style.clone(), Size::NONE, Size::ZERO, Size { width: 100.0, height: 44.0 }, false);
        assert_leaf_size(
            Style {
                max_size: Size { width: LengthPercentageAuto::from_length(60.0), height: LengthPercentageAuto::AUTO },
                ..style.clone()
            },
            Size::NONE,
            Size::ZERO,
            Size { width: 80.0, height: 34.0 },
            false,
        );
        assert_leaf_size(
            style,
            Size { width: Some(140.0), height: None },
            Size::ZERO,
            Size { width: 140.0, height: 64.0 },
            false,
        );
    }

    #[test]
    fn aspect_ratio_respects_max_height_on_either_side_of_transfer() {
        let max_size = Size { width: LengthPercentageAuto::AUTO, height: LengthPercentageAuto::from_length(25.0) };
        let style = Style {
            size: Size { width: Dimension::AUTO, height: Dimension::from_length(100.0) },
            max_size,
            aspect_ratio: Some(2.0),
            ..Style::default()
        };
        assert_leaf_size(style.clone(), Size::NONE, Size::ZERO, Size { width: 50.0, height: 25.0 }, false);
        assert_leaf_size(
            Style { size: Size { width: Dimension::from_length(100.0), height: Dimension::AUTO }, ..style },
            Size::NONE,
            Size::ZERO,
            Size { width: 100.0, height: 25.0 },
            false,
        );
    }

    #[test]
    fn aspect_ratio_accounts_for_content_when_both_style_axes_are_auto() {
        let style = Style { aspect_ratio: Some(2.0), ..Style::default() };
        assert_leaf_size(
            style.clone(),
            Size::NONE,
            Size { width: 100.0, height: 10.0 },
            Size { width: 100.0, height: 50.0 },
            true,
        );
        assert_leaf_size(
            style.clone(),
            Size { width: Some(100.0), height: None },
            Size { width: 120.0, height: 80.0 },
            Size { width: 100.0, height: 80.0 },
            true,
        );
        assert_leaf_size(
            Style {
                max_size: Size { width: LengthPercentageAuto::AUTO, height: LengthPercentageAuto::from_length(25.0) },
                ..style
            },
            Size { width: Some(100.0), height: None },
            Size::ZERO,
            Size { width: 100.0, height: 25.0 },
            true,
        );
    }
}
