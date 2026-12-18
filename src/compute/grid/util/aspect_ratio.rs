//! Aspect-ratio sizing helpers for CSS Grid containers and items (CSS Sizing 4 §4.3, §5.1).

use crate::compute::common::sizing_keyword::SizingKeywordResolution;
use crate::geometry::{AbstractAxis, Line, Point, Size};
use crate::style::{AlignItemsKeyword, AlignSelf, AvailableSpace, Dimension, LengthPercentageAuto, Overflow};
use crate::tree::{LayoutPartialTree, LayoutPartialTreeExt, NodeId, SizingMode};
use crate::util::MaybeMath;

/// Whether each axis has a CSS Sizing 4 §4.3 content-based automatic minimum.
#[inline]
pub(in super::super) fn content_based_min_axes(
    is_replaced: bool,
    size: Size<Dimension>,
    min_size: Size<LengthPercentageAuto>,
    overflow: Point<Overflow>,
) -> Size<bool> {
    Size {
        width: !is_replaced && min_size.width.is_auto() && !overflow.x.is_scroll_container(),
        height: !is_replaced
            && !size.height.is_stretch()
            && min_size.height.is_auto()
            && !overflow.y.is_scroll_container(),
    }
}

/// Resolve independently definite axis sizes before aspect-ratio transfer: explicit
/// length/percentage, exact sizing keyword (`stretch`), or explicit `stretch` self-alignment.
#[inline]
pub(in super::super) fn resolve_definite_axes(
    style_size: Size<Option<f32>>,
    size_style: Size<Dimension>,
    keywords: Size<&Option<Option<SizingKeywordResolution>>>,
    stretch_size: Size<Option<f32>>,
    non_auto_margins: Size<bool>,
    alignments: Size<AlignSelf>,
    in_flow: bool,
) -> Size<Option<f32>> {
    let resolve = |axis: AbstractAxis, keyword: &Option<Option<SizingKeywordResolution>>| {
        style_size.get(axis).or_else(|| {
            if let Some(Some(SizingKeywordResolution::Exact(size))) = *keyword {
                Some(size)
            } else if !size_style.get(axis).is_sizing_keyword()
                && in_flow
                && non_auto_margins.get(axis)
                && alignments.get(axis).keyword == AlignItemsKeyword::Stretch
            {
                stretch_size.get(axis)
            } else {
                None
            }
        })
    };
    Size { width: resolve(AbstractAxis::Inline, keywords.width), height: resolve(AbstractAxis::Block, keywords.height) }
}

/// Border-box size constraints and aspect-ratio transfer parameters for a grid container or item.
#[derive(Debug, Clone, Copy)]
pub(in super::super) struct AspectRatioConstraints {
    /// Direct minimum border-box size.
    pub min_size: Size<Option<f32>>,
    /// Direct maximum border-box size.
    pub max_size: Size<Option<f32>>,
    /// Padding and border floor.
    pub padding_border_size: Size<f32>,
    /// `padding_border_size` for `content-box`, `Size::ZERO` for `border-box`.
    pub box_sizing_adjustment: Size<f32>,
    /// Preferred width-to-height aspect ratio.
    pub aspect_ratio: Option<f32>,
}

impl AspectRatioConstraints {
    /// Transfer a border-box size from `axis.other()` to `axis` in the `box-sizing` basis.
    #[inline]
    pub fn transfer_from_other(&self, other_size: f32, axis: AbstractAxis, ratio: f32) -> f32 {
        match axis {
            AbstractAxis::Inline => {
                (other_size - self.box_sizing_adjustment.height) * ratio + self.box_sizing_adjustment.width
            }
            AbstractAxis::Block => {
                (other_size - self.box_sizing_adjustment.width) / ratio + self.box_sizing_adjustment.height
            }
        }
    }

    /// Clamp a border-box size in `axis` by direct min/max bounds and floor by padding + border.
    #[inline]
    pub fn clamp_direct(&self, value: f32, axis: AbstractAxis) -> f32 {
        value.maybe_clamp(self.min_size.get(axis), self.max_size.get(axis)).max(self.padding_border_size.get(axis))
    }

    /// Clamp an automatic border-box size in `axis` (transferred bounds first, then direct bounds).
    #[inline]
    pub fn clamp_auto(&self, value: f32, axis: AbstractAxis, suppress_transferred_max: bool) -> f32 {
        let value = if let Some(ratio) = self.aspect_ratio {
            let (t_min, t_max) = self.transferred_bounds(axis, ratio);
            value.maybe_clamp(t_min, if suppress_transferred_max { None } else { t_max })
        } else {
            value
        };
        self.clamp_direct(value, axis)
    }

    /// Effective `(min, max)` border-box bounds for `axis`, folding transferred bounds into
    /// automatic axes with direct bounds taking precedence (CSS Sizing 4 §5.1).
    #[inline]
    pub fn effective_bounds(
        &self,
        axis: AbstractAxis,
        is_definite: bool,
        suppress_transferred_max: bool,
    ) -> (Option<f32>, Option<f32>) {
        let (direct_min, direct_max) = (self.min_size.get(axis), self.max_size.get(axis));
        let Some(ratio) = (!is_definite).then_some(self.aspect_ratio).flatten() else {
            return (direct_min, direct_max);
        };
        let (t_min, t_max) = self.transferred_bounds(axis, ratio);
        let t_max = if suppress_transferred_max { None } else { t_max }.maybe_max(t_min);
        let capped_t_min = t_min.maybe_min(direct_max);
        (direct_min.maybe_max(capped_t_min).or(capped_t_min), direct_max.maybe_min(t_max).or(t_max))
    }

    /// Clamp each definite axis directly, then transfer a single definite axis through
    /// `aspect_ratio` to an unresolved opposite axis when permitted by `allow_transfer_to`.
    #[inline]
    pub fn resolve_inherent_size(
        &self,
        definite_size: Size<Option<f32>>,
        allow_transfer_to: Size<bool>,
    ) -> Size<Option<f32>> {
        let clamped = Size {
            width: definite_size.width.map(|w| self.clamp_direct(w, AbstractAxis::Inline)),
            height: definite_size.height.map(|h| self.clamp_direct(h, AbstractAxis::Block)),
        };
        let Some(ratio) = self.aspect_ratio else {
            return clamped;
        };
        let transfer = |val, ax| Some(self.clamp_direct(self.transfer_from_other(val, ax, ratio), ax));
        match (clamped.width, clamped.height) {
            (Some(w), None) if allow_transfer_to.height => {
                Size { width: Some(w), height: transfer(w, AbstractAxis::Block) }
            }
            (None, Some(h)) if allow_transfer_to.width => {
                Size { width: transfer(h, AbstractAxis::Inline), height: Some(h) }
            }
            _ => clamped,
        }
    }

    /// Clamp a resolved `value` on `axis` (direct when `is_definite`, otherwise applying
    /// transferred bounds first) and transfer through `aspect_ratio` to `axis.other()` if
    /// unresolved and permitted.
    #[inline]
    pub fn clamp_axis_and_transfer(
        &self,
        mut size: Size<Option<f32>>,
        axis: AbstractAxis,
        value: Option<f32>,
        is_definite: bool,
        suppress_transferred_max: bool,
        allow_transfer_to_other: bool,
    ) -> Size<Option<f32>> {
        let Some(val) = value else {
            return size;
        };
        let clamped = if is_definite {
            self.clamp_direct(val, axis)
        } else {
            self.clamp_auto(val, axis, suppress_transferred_max)
        };
        size.set(axis, Some(clamped));
        let other = axis.other();
        if size.get(other).is_none() && allow_transfer_to_other {
            if let Some(ratio) = self.aspect_ratio {
                size.set(other, Some(self.clamp_direct(self.transfer_from_other(clamped, other, ratio), other)));
            }
        }
        size
    }

    /// Enforce CSS Sizing 4 §4.3 content-based automatic minimum on `axis` when its size was
    /// derived from `axis.other()` via `aspect-ratio` (measuring `MinContent`, capped by direct
    /// min/max bounds).
    #[inline]
    pub fn apply_content_based_min(
        &self,
        tree: &mut impl LayoutPartialTree,
        node: NodeId,
        mut size: Size<Option<f32>>,
        axis: AbstractAxis,
        parent_size: Size<Option<f32>>,
    ) -> Size<Option<f32>> {
        let other = axis.other();
        if let (Some(ratio_size), Some(other_size)) = (size.get(axis), size.get(other)) {
            let mut known = Size::NONE;
            known.set(other, Some(other_size));
            let mut available = Size { width: AvailableSpace::MinContent, height: AvailableSpace::MinContent };
            available.set(other, AvailableSpace::Definite(other_size));
            let min_content = tree.measure_child_size(
                node,
                known,
                parent_size,
                available,
                SizingMode::InherentSize,
                axis.as_abs_naive(),
                Line::FALSE,
            );
            if min_content > ratio_size {
                size.set(axis, Some(self.clamp_direct(min_content, axis)));
            }
        }
        size
    }

    /// Transfer min/max bounds from `axis.other()` to `axis`, floored by opposite padding + border.
    #[inline]
    fn transferred_bounds(&self, axis: AbstractAxis, ratio: f32) -> (Option<f32>, Option<f32>) {
        let other = axis.other();
        let other_pb = self.padding_border_size.get(other);
        let transfer = |val: f32| self.transfer_from_other(val.max(other_pb), axis, ratio);
        (self.min_size.get(other).map(transfer), self.max_size.get(other).map(transfer))
    }
}
