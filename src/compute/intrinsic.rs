//! Resolving content-box intrinsic widths into an item's border-box contribution.

use super::common::sizing_keyword::{SizingKeywordResolution, resolve_sizing_keyword};
use crate::geometry::{Line, Rect, Size};
use crate::style::{AvailableSpace, BoxGenerationMode, BoxSizing, CalcHandle, CoreStyle, Overflow};
use crate::tree::{
    IntrinsicSizes, IntrinsicWidthsInput, IntrinsicWidthsOutput, LayoutInput, LayoutPartialTree, NodeId, RequestedAxis,
    RunMode,
};
use crate::util::{MaybeMath, MaybeResolve, ResolveOrZero};
use crate::{Dimension, LengthPercentage, LengthPercentageAuto};

impl IntrinsicWidthsInput {
    /// Adapt block constraints for an algorithm's intrinsic measurement.
    pub(crate) fn layout_input(self, available_width: AvailableSpace) -> LayoutInput {
        LayoutInput {
            known_dimensions: Size { width: None, height: self.known_height },
            known_dimensions_are_definite: Size { width: true, height: true },
            parent_size: Size { width: None, height: self.parent_height },
            available_space: Size { width: available_width, height: self.available_height },
            run_mode: RunMode::ComputeSize,
            axis: RequestedAxis::Horizontal,
            vertical_margins_are_collapsible: Line::FALSE,
        }
    }
}

#[derive(Clone, Copy)]
/// Sizing styles expressed in the parent's layout axes.
pub(crate) struct WidthStyles {
    /// Preferred sizes.
    pub(crate) size: Size<Dimension>,
    /// Minimum sizes.
    pub(crate) min_size: Size<LengthPercentageAuto>,
    /// Maximum sizes.
    pub(crate) max_size: Size<LengthPercentageAuto>,
    /// Insets inside the border.
    pub(crate) padding: Rect<LengthPercentage>,
    /// Border widths.
    pub(crate) border: Rect<LengthPercentage>,
    /// Coordinate space of styled sizes.
    pub(crate) box_sizing: BoxSizing,
    /// Preferred width-to-height ratio.
    pub(crate) aspect_ratio: Option<f32>,
    /// Space reserved for scrollbars.
    pub(crate) gutter: Size<f32>,
    /// Whether the node generates no box.
    hidden: bool,
}

impl WidthStyles {
    /// Copy sizing properties so the tree can be borrowed mutably for measurement.
    pub(crate) fn from_style(style: &impl CoreStyle) -> Self {
        let overflow = style.overflow();
        let gutter = Size {
            width: if overflow.y == Overflow::Scroll { style.scrollbar_width() } else { 0.0 },
            height: if overflow.x == Overflow::Scroll { style.scrollbar_width() } else { 0.0 },
        };
        Self {
            size: style.size(),
            min_size: style.min_size(),
            max_size: style.max_size(),
            padding: style.padding(),
            border: style.border(),
            box_sizing: style.box_sizing(),
            aspect_ratio: style.aspect_ratio(),
            gutter,
            hidden: style.box_generation_mode() == BoxGenerationMode::None,
        }
    }

    /// Resolve both axes of padding and border against the parent's width.
    pub(crate) fn padding_border(self, width: Option<f32>, calc: impl Fn(CalcHandle, f32) -> f32) -> Size<f32> {
        (self.padding.resolve_or_zero(width, &calc) + self.border.resolve_or_zero(width, &calc)).sum_axes()
    }
}

/// Resolve one outer width. Available width and known height are border-box quantities.
/// The measured content itself does not see any of the node's own inline-axis styles.
pub(crate) fn outer_width(
    tree: &mut impl LayoutPartialTree,
    node: NodeId,
    styles: WidthStyles,
    parent: Size<Option<f32>>,
    available: Size<AvailableSpace>,
    known_height: Option<f32>,
) -> (f32, bool) {
    if styles.hidden {
        return (0.0, false);
    }
    let calc = |val, basis| tree.resolve_calc_value(val, basis);
    let pb = styles.padding_border(parent.width, calc);
    let adjust = if styles.box_sizing == BoxSizing::ContentBox { pb } else { Size::ZERO };
    let preferred = styles.size.maybe_resolve(parent, calc);
    let min = styles.min_size.maybe_resolve(parent, calc);
    let max = styles.max_size.maybe_resolve(parent, calc);
    let styled_height = preferred.height.maybe_clamp(min.height, max.height).maybe_add(adjust.height);
    let height = known_height.or(styled_height);
    let transfer_height = |height: Option<f32>| {
        height.zip(styles.aspect_ratio).map(|(height, ratio)| (height - adjust.height).max(0.0) * ratio)
    };
    let min_width = min.width.or(transfer_height(min.height.maybe_add(adjust.height))).maybe_add(adjust.width);
    let max_width = max.width.or(transfer_height(max.height.maybe_add(adjust.height))).maybe_add(adjust.width);
    let finish = |width: f32| width.maybe_clamp(min_width, max_width).max(pb.width);
    // These styles or a transferred height can make the result vary even when the measured
    // content itself is independent of block constraints.
    let height_can_transfer = styles.aspect_ratio.is_some()
        && (styles.size.width.is_auto()
            || styles.min_size.height.0.uses_percentage()
            || styles.max_size.height.0.uses_percentage());
    if let Some(width) = preferred.width.or(transfer_height(height)).maybe_add(adjust.width) {
        return (finish(width), height_can_transfer);
    }
    if let (Some(min), Some(max)) = (min_width, max_width) {
        if min >= max {
            return (finish(min), height_can_transfer);
        }
    }

    let width_constraint =
        match resolve_sizing_keyword(styles.size.width, available.width.into_option(), parent.width, calc) {
            Some(SizingKeywordResolution::Exact(width)) => return (finish(width), height_can_transfer),
            Some(SizingKeywordResolution::Measure(space)) => space,
            None => available.width,
        };

    let inset = pb + styles.gutter;
    let available_height =
        available.height.maybe_clamp(min.height.maybe_add(adjust.height), max.height.maybe_add(adjust.height));
    let available_height = match max.height {
        Some(max) if available_height == AvailableSpace::MaxContent => AvailableSpace::Definite(max + adjust.height),
        _ => available_height,
    };
    let result = tree.compute_intrinsic_widths(
        node,
        IntrinsicWidthsInput {
            available_height: available_height.map_definite_value(|h| (h - inset.height).max(0.0)),
            known_height: height.map(|h| (h - inset.height).max(0.0)),
            parent_height: parent.height,
            max_height: max.height.map(|h| (h + adjust.height - inset.height).max(0.0)),
        },
    );
    let width = result.sizes.fit(width_constraint.maybe_sub(inset.width)) + inset.width;
    (finish(width), result.depends_on_block_constraints || height_can_transfer)
}

/// Measure an intrinsic contribution without applying preferred, minimum or maximum sizing styles.
pub(crate) fn raw_border_width(
    tree: &mut impl LayoutPartialTree,
    node: NodeId,
    parent: Size<Option<f32>>,
    available: Size<AvailableSpace>,
    known_height: Option<f32>,
) -> f32 {
    let styles = WidthStyles::from_style(&tree.get_core_container_style(node));
    let inset = styles.padding_border(parent.width, |val, basis| tree.resolve_calc_value(val, basis)) + styles.gutter;
    let sizes = tree
        .compute_intrinsic_widths(
            node,
            IntrinsicWidthsInput {
                available_height: available.height.map_definite_value(|h| (h - inset.height).max(0.0)),
                known_height: known_height.map(|h| (h - inset.height).max(0.0)),
                parent_height: parent.height,
                max_height: None,
            },
        )
        .sizes;
    sizes.fit(available.width.maybe_sub(inset.width)) + inset.width
}

/// Create an intrinsic measurement with an ordered min/max pair.
pub(crate) fn widths(min_content: f32, max_content: f32, depends_on_block_constraints: bool) -> IntrinsicWidthsOutput {
    IntrinsicWidthsOutput {
        sizes: IntrinsicSizes { min_content, max_content: max_content.max(min_content) },
        depends_on_block_constraints,
    }
}
