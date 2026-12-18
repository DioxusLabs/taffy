//! Alignment of tracks and final positioning of items
use super::types::GridTrack;
use super::util::{AspectRatioConstraints, content_based_min_axes, resolve_definite_axes};
use crate::compute::common::alignment::{
    apply_alignment_fallback, child_first_baseline, compute_alignment_offset, resolve_self_alignment_safety,
};
use crate::geometry::{AbstractAxis, InBothAbsAxis, Line, Point, Rect, Size};
use crate::style::{
    AlignContent, AlignItems, AlignItemsKeyword, AlignSelf, AvailableSpace, CoreStyle, GridItemStyle, Overflow,
    Position,
};
use crate::tree::{
    Layout, LayoutInput, LayoutPartialTreeExt, NodeId, OofCandidates, RequestedAxis, RunMode, SizingMode,
};
use crate::util::sys::f32_max;
use crate::util::{MaybeMath, MaybeResolve, ResolveOrZero};

#[cfg(feature = "content_size")]
use crate::compute::common::scrollable_overflow::{
    ScrollableOverflowContainer, compute_scrollable_overflow_contribution,
};
use crate::compute::common::sizing_keyword::{SizingKeywordResolution, resolve_sizing_keyword};
use crate::{AbsoluteAxis, BoxSizing, Direction, LayoutGridContainer};

/// Align the grid tracks within the grid according to the align-content (rows) or
/// justify-content (columns) property. This only does anything if the size of the
/// grid is not equal to the size of the grid container in the axis being aligned.
pub(super) fn align_tracks(
    grid_container_content_box_size: f32,
    padding: Line<f32>,
    border: Line<f32>,
    tracks: &mut [GridTrack],
    track_alignment_style: AlignContent,
    axis_is_reversed: bool,
) {
    let used_size: f32 = tracks.iter().map(|track| track.base_size).sum();
    let free_space = grid_container_content_box_size - used_size;
    let origin = padding.start + border.start;

    // Count the number of non-collapsed tracks (not counting gutters)
    let num_tracks = tracks.iter().skip(1).step_by(2).filter(|track| !track.is_collapsed).count();

    // Grid layout treats gaps as full tracks rather than applying them at alignment so we
    // simply pass zero here. Grid layout is never reversed.
    let gap = 0.0;
    let layout_is_reversed = false;
    let track_alignment = apply_alignment_fallback(free_space, num_tracks, track_alignment_style);
    let track_alignment = if axis_is_reversed { track_alignment.reversed() } else { track_alignment };

    // If every track is collapsed then no track receives the alignment offset below, but the
    // grid's lines should still be aligned within the container (e.g. at the inline-start edge
    // for RTL), so apply the offset to the origin instead.
    let empty_grid_offset = if num_tracks == 0 {
        compute_alignment_offset(free_space, num_tracks, gap, track_alignment, layout_is_reversed, true)
    } else {
        0.0
    };

    // Compute offsets. Tracks are stored in logical order; when the axis is reversed (RTL)
    // physical offsets are assigned right-to-left by iterating the tracks in reverse.
    let mut total_offset = origin + empty_grid_offset;
    let mut seen_non_collapsed_track = false;
    let mut position_track = |i: usize, track: &mut GridTrack| {
        // Odd tracks are gutters (but slices are zero-indexed, so odd tracks have even indices)
        let is_gutter = i % 2 == 0;
        let is_non_collapsed_track = !is_gutter && !track.is_collapsed;

        // Alignment offsets should be applied only to non-collapsed tracks.
        let is_first = is_non_collapsed_track && !seen_non_collapsed_track;

        let offset = if is_non_collapsed_track {
            compute_alignment_offset(free_space, num_tracks, gap, track_alignment, layout_is_reversed, is_first)
        } else {
            0.0
        };

        track.offset = total_offset + offset;
        total_offset = total_offset + offset + track.base_size;
        if is_non_collapsed_track {
            seen_non_collapsed_track = true;
        }
    };
    if axis_is_reversed {
        tracks.iter_mut().rev().enumerate().for_each(|(i, track)| position_track(i, track));
    } else {
        tracks.iter_mut().enumerate().for_each(|(i, track)| position_track(i, track));
    }
}

/// Align and size a grid item into it's final position
#[allow(clippy::too_many_arguments)]
pub(super) fn align_and_position_item(
    tree: &mut impl LayoutGridContainer,
    node: NodeId,
    order: u32,
    grid_area: Rect<f32>,
    // Percentage basis for the item's styles. Grid passes the grid area size; grid lanes (css-grid-3) items
    // have the container's content box as their containing block in the stacking axis, which is `None` in
    // the block axis of an auto-height container.
    containing_block_size: Size<Option<f32>>,
    container_alignment_styles: InBothAbsAxis<AlignItems>,
    // Axes where `normal` self-alignment behaves as `start` instead of `stretch` (the stacking axis of grid lanes,
    // css-grid-3 §6.4).
    normal_as_start: InBothAbsAxis<bool>,
    baseline_shim: f32,
    direction: Direction,
    #[cfg(feature = "content_size")] padding_box_inset: Rect<f32>,
    #[cfg(feature = "content_size")] overflow_container: &ScrollableOverflowContainer,
    bubbled_candidates: &mut OofCandidates,
) -> (Rect<f32>, f32, f32, Option<f32>) {
    let grid_area_size = Size { width: grid_area.right - grid_area.left, height: grid_area.bottom - grid_area.top };

    let style = tree.get_grid_child_style(node);

    let overflow = style.overflow();
    #[cfg(feature = "content_size")]
    let contain = style.contain();
    let scrollbar_width = style.scrollbar_width();
    let aspect_ratio = style.aspect_ratio();
    let is_replaced = style.is_replaced();
    // Fall back to the container's justify-items/align-items if unset (`None`), and then resolve
    // writing-mode-relative self-start/self-end keywords against the item's own direction.
    // The horizontal axis is the inline axis (Taffy only supports horizontal-tb); the vertical
    // (block) axis resolves them to plain start/end.
    let item_direction = style.direction();
    let justify_self = style.justify_self().unwrap_or(container_alignment_styles.horizontal).resolve_self_relative(
        item_direction,
        direction,
        true,
    );
    let align_self = style.align_self().unwrap_or(container_alignment_styles.vertical).resolve_self_relative(
        item_direction,
        direction,
        false,
    );

    let position = style.position();
    let inset_horizontal = style
        .inset()
        .horizontal_components()
        .map(|size| size.maybe_resolve(containing_block_size.width, |val, basis| tree.calc(val, basis)));
    let inset_vertical = style
        .inset()
        .vertical_components()
        .map(|size| size.maybe_resolve(containing_block_size.height, |val, basis| tree.calc(val, basis)));
    let padding =
        style.padding().map(|p| p.resolve_or_zero(containing_block_size.width, |val, basis| tree.calc(val, basis)));
    let border =
        style.border().map(|p| p.resolve_or_zero(containing_block_size.width, |val, basis| tree.calc(val, basis)));
    let padding_border_size = (padding + border).sum_axes();

    let box_sizing_adjustment =
        if style.box_sizing() == BoxSizing::ContentBox { padding_border_size } else { Size::ZERO };

    let size_style = style.size();
    let min_size_style = style.min_size();
    let style_size = size_style
        .maybe_resolve(containing_block_size, |val, basis| tree.calc(val, basis))
        .maybe_add(box_sizing_adjustment);
    let min_size = min_size_style
        .maybe_resolve(containing_block_size, |val, basis| tree.calc(val, basis))
        .maybe_add(box_sizing_adjustment);
    let max_size = style
        .max_size()
        .maybe_resolve(containing_block_size, |val, basis| tree.calc(val, basis))
        .maybe_add(box_sizing_adjustment);
    let constraints =
        AspectRatioConstraints { min_size, max_size, padding_border_size, box_sizing_adjustment, aspect_ratio };
    let content_min = content_based_min_axes(is_replaced, size_style, min_size_style, overflow);

    // Note: This is not a bug. It is part of the CSS spec that both horizontal and vertical margins
    // resolve against the WIDTH of the grid area.
    let margin = style
        .margin()
        .map(|margin| margin.maybe_resolve(containing_block_size.width, |val, basis| tree.calc(val, basis)));

    drop(style);

    let grid_area_minus_item_margins_size = Size {
        width: grid_area_size.width.maybe_sub(margin.left).maybe_sub(margin.right).max(0.0),
        height: (grid_area_size.height.maybe_sub(margin.top).maybe_sub(margin.bottom) - baseline_shim).max(0.0),
    };

    // A size that is a sizing keyword (min-content, max-content, fit-content,
    // fit-content(...), stretch) either resolves to an exact definite size or is resolved
    // by measuring the item under the corresponding available space constraint.
    let width_is_keyword = size_style.width.is_sizing_keyword();
    let height_is_keyword = size_style.height.is_sizing_keyword();
    let keyword_width = style_size.width.is_none().then(|| {
        resolve_sizing_keyword(
            size_style.width,
            Some(grid_area_minus_item_margins_size.width),
            containing_block_size.width,
            |val, basis| tree.calc(val, basis),
        )
    });
    let keyword_height = style_size.height.is_none().then(|| {
        resolve_sizing_keyword(
            size_style.height,
            Some(grid_area_minus_item_margins_size.height),
            containing_block_size.height,
            |val, basis| tree.calc(val, basis),
        )
    });

    let definite = resolve_definite_axes(
        style_size,
        size_style,
        Size { width: &keyword_width, height: &keyword_height },
        grid_area_minus_item_margins_size.map(Some),
        Size {
            width: margin.left.is_some() && margin.right.is_some(),
            height: margin.top.is_some() && margin.bottom.is_some(),
        },
        Size { width: justify_self, height: align_self },
        !position.is_out_of_flow(),
    );
    let height_is_intrinsic_keyword = matches!(keyword_height, Some(Some(SizingKeywordResolution::Measure(_))));
    let allow_transfer_to = Size { width: true, height: true };
    let mut inherent_size = constraints.resolve_inherent_size(definite, allow_transfer_to);

    if definite.width.is_none()
        && definite.height.is_some()
        && aspect_ratio.is_some()
        && content_min.width
        && !position.is_out_of_flow()
    {
        inherent_size =
            constraints.apply_content_based_min(tree, node, inherent_size, AbstractAxis::Inline, containing_block_size);
    }

    // Resolve `normal` alignment (the default if alignment is set on neither the parent or the node itself)
    // Note: if the child has a preferred aspect ratio but neither width or height are set, then the width is stretched
    // and then the height is calculated from the width according to the aspect ratio.
    // Replaced elements are not stretched: they are sized as for `start`.
    // See: https://www.w3.org/TR/css-grid-1/#grid-item-sizing
    let alignment_styles = InBothAbsAxis {
        horizontal: match justify_self.keyword {
            AlignItemsKeyword::Normal => {
                if normal_as_start.horizontal || inherent_size.width.is_some() || width_is_keyword || is_replaced {
                    AlignSelf::START
                } else {
                    AlignSelf::STRETCH
                }
            }
            _ => justify_self,
        },
        vertical: match align_self.keyword {
            AlignItemsKeyword::Normal => {
                if normal_as_start.vertical
                    || inherent_size.height.is_some()
                    || height_is_keyword
                    || aspect_ratio.is_some()
                    || is_replaced
                {
                    AlignSelf::START
                } else {
                    AlignSelf::STRETCH
                }
            }
            _ => align_self,
        },
    };

    // If both axes need to be measured then resolve them with a single measure call
    let keyword_measured_size: Size<Option<f32>> = match (&keyword_width, &keyword_height) {
        (
            Some(Some(SizingKeywordResolution::Measure(available_width))),
            Some(Some(SizingKeywordResolution::Measure(available_height))),
        ) if !position.is_out_of_flow() => tree
            .measure_child_size_both(
                node,
                Size::NONE,
                containing_block_size,
                Size { width: *available_width, height: *available_height },
                SizingMode::InherentSize,
                Line::FALSE,
            )
            .map(Option::Some),
        _ => Size::NONE,
    };

    // If node is absolutely positioned and width is not set explicitly, then deduce it
    // from left, right and container_content_box if both are set.
    let auto_width = inherent_size
        .width
        .is_none()
        .then(|| {
            // Apply width derived from both the left and right properties of an absolutely
            // positioned element being set
            if position.is_out_of_flow() {
                if let (Some(left), Some(right)) = (inset_horizontal.start, inset_horizontal.end) {
                    return Some(f32_max(grid_area_minus_item_margins_size.width - left - right, 0.0));
                }
            }

            if let Some(Some(SizingKeywordResolution::Measure(available_width))) = keyword_width {
                return Some(keyword_measured_size.width.unwrap_or_else(|| {
                    tree.measure_child_size(
                        node,
                        Size { width: None, height: inherent_size.height },
                        containing_block_size,
                        Size {
                            width: available_width,
                            height: inherent_size
                                .height
                                .map(AvailableSpace::Definite)
                                .unwrap_or(AvailableSpace::Definite(grid_area_minus_item_margins_size.height)),
                        },
                        SizingMode::InherentSize,
                        AbsoluteAxis::Horizontal,
                        Line::FALSE,
                    )
                }));
            }

            // Apply width based on stretch alignment if:
            //  - Alignment style is "stretch"
            //  - The node is not absolutely positioned
            //  - The node does not have auto margins in this axis.
            if margin.left.is_some()
                && margin.right.is_some()
                && alignment_styles.horizontal == AlignSelf::STRETCH
                && !position.is_out_of_flow()
            {
                return Some(grid_area_minus_item_margins_size.width);
            }

            None
        })
        .flatten();
    let Size { width, height } = constraints.clamp_axis_and_transfer(
        inherent_size,
        AbstractAxis::Inline,
        auto_width,
        inherent_size.height.is_some(),
        false,
        allow_transfer_to.height,
    );

    // A height measured from the item's contents is not definite, so percentages within the item
    // must not resolve against it.
    let mut height_is_definite = !height_is_intrinsic_keyword;
    let Size { width, height } = if height_is_intrinsic_keyword
        && definite.height.is_none()
        && width.is_some()
        && height.is_some()
        && aspect_ratio.is_some()
        && content_min.height
        && !position.is_out_of_flow()
    {
        constraints.apply_content_based_min(
            tree,
            node,
            Size { width, height },
            AbstractAxis::Block,
            containing_block_size,
        )
    } else {
        Size { width, height }
    };
    let auto_height = height
        .is_none()
        .then(|| {
            if position.is_out_of_flow() {
                if let (Some(top), Some(bottom)) = (inset_vertical.start, inset_vertical.end) {
                    return Some(f32_max(grid_area_minus_item_margins_size.height - top - bottom, 0.0));
                }
            }

            if let Some(Some(SizingKeywordResolution::Measure(available_height))) = keyword_height {
                height_is_definite = false;
                return Some(keyword_measured_size.height.unwrap_or_else(|| {
                    tree.measure_child_size(
                        node,
                        Size { width, height: None },
                        containing_block_size,
                        Size {
                            width: width
                                .map(AvailableSpace::Definite)
                                .unwrap_or(AvailableSpace::Definite(grid_area_minus_item_margins_size.width)),
                            height: available_height,
                        },
                        SizingMode::InherentSize,
                        AbsoluteAxis::Vertical,
                        Line::FALSE,
                    )
                }));
            }

            // Apply height based on stretch alignment if:
            //  - Alignment style is "stretch"
            //  - The node is not absolutely positioned
            //  - The node does not have auto margins in this axis.
            if margin.top.is_some()
                && margin.bottom.is_some()
                && alignment_styles.vertical == AlignSelf::STRETCH
                && !position.is_out_of_flow()
            {
                return Some(grid_area_minus_item_margins_size.height);
            }

            None
        })
        .flatten();
    let Size { width, height } = constraints.clamp_axis_and_transfer(
        Size { width, height },
        AbstractAxis::Block,
        auto_height,
        width.is_some(),
        content_min.height,
        allow_transfer_to.width,
    );

    // Layout node
    let size = if position.is_out_of_flow() && (width.is_none() || height.is_none()) {
        tree.measure_child_size_both(
            node,
            Size { width, height },
            containing_block_size,
            grid_area_minus_item_margins_size.map(AvailableSpace::Definite),
            SizingMode::InherentSize,
            Line::FALSE,
        )
        .map(Some)
    } else {
        Size { width, height }
    };

    let mut layout_output = tree.compute_child_layout(
        node,
        LayoutInput {
            run_mode: RunMode::PerformLayout,
            sizing_mode: SizingMode::InherentSize,
            axis: RequestedAxis::Both,
            known_dimensions: size,
            known_dimensions_are_definite: Size { width: true, height: height_is_definite },
            parent_size: containing_block_size,
            available_space: grid_area_minus_item_margins_size.map(AvailableSpace::Definite),
            vertical_margins_are_collapsible: Line::FALSE,
        },
    );

    // Resolve final size
    let Size { width, height } = Size {
        width: size.width.unwrap_or_else(|| {
            if size.height.is_some() {
                constraints.clamp_direct(layout_output.size.width, AbstractAxis::Inline)
            } else {
                constraints.clamp_auto(layout_output.size.width, AbstractAxis::Inline, false)
            }
        }),
        height: size.height.unwrap_or_else(|| {
            if size.width.is_some() {
                constraints.clamp_direct(layout_output.size.height, AbstractAxis::Block)
            } else {
                constraints.clamp_auto(layout_output.size.height, AbstractAxis::Block, content_min.height)
            }
        }),
    };

    let (x, x_margin) = align_item_within_area(
        Line { start: grid_area.left, end: grid_area.right },
        alignment_styles.horizontal,
        width,
        position,
        inset_horizontal,
        margin.horizontal_components(),
        0.0,
        direction,
    );
    let (y_without_relative_offset, y_margin) = align_item_within_area(
        Line { start: grid_area.top, end: grid_area.bottom },
        alignment_styles.vertical,
        height,
        position,
        inset_vertical,
        margin.vertical_components(),
        baseline_shim,
        Direction::Ltr,
    );
    // A relative offset moves the item, but does not affect the container's baseline (which is computed from the
    // returned y position, without the offset)
    let x = x + relative_offset(position, inset_horizontal, direction);
    let y = y_without_relative_offset + relative_offset(position, inset_vertical, Direction::Ltr);

    let scrollbar_size = Size {
        width: if overflow.y == Overflow::Scroll { scrollbar_width } else { 0.0 },
        height: if overflow.x == Overflow::Scroll { scrollbar_width } else { 0.0 },
    };

    let resolved_margin = Rect { left: x_margin.start, right: x_margin.end, top: y_margin.start, bottom: y_margin.end };

    // Bubble out-of-flow candidates from the item's subtree, translating anchors from
    // item-relative to container-relative coordinates
    let mut item_candidates = layout_output.oof_candidates.take();
    if !item_candidates.is_empty() {
        item_candidates.translate(Point { x, y });
        bubbled_candidates.append(&mut item_candidates);
    }

    tree.set_unrounded_layout(
        node,
        &Layout {
            order,
            location: Point { x, y },
            size: Size { width, height },
            #[cfg(feature = "content_size")]
            scrollable_overflow_rect: layout_output.scrollable_overflow_rect,
            scrollbar_size,
            padding,
            border,
            margin: resolved_margin,
        },
    );

    #[cfg(feature = "content_size")]
    let contribution = {
        let contribution_location = Point { x: x - padding_box_inset.left, y: y - padding_box_inset.top };
        compute_scrollable_overflow_contribution(
            contribution_location,
            Size { width, height },
            layout_output.scrollable_overflow_rect.rect(),
            border,
            overflow,
            contain,
            overflow_container,
            resolved_margin,
        )
    };
    #[cfg(not(feature = "content_size"))]
    let contribution = Rect::ZERO;

    let baseline = child_first_baseline(layout_output.baselines.first, height, overflow.y);
    (contribution, y_without_relative_offset, height, baseline)
}

/// Align and size a grid item along a single axis
#[allow(clippy::too_many_arguments)]
pub(super) fn align_item_within_area(
    grid_area: Line<f32>,
    alignment_style: AlignSelf,
    resolved_size: f32,
    position: Position,
    inset: Line<Option<f32>>,
    margin: Line<Option<f32>>,
    baseline_shim: f32,
    direction: Direction,
) -> (f32, Line<f32>) {
    // Calculate grid area dimension in the axis
    let non_auto_margin = Line { start: margin.start.unwrap_or(0.0) + baseline_shim, end: margin.end.unwrap_or(0.0) };
    let grid_area_size = f32_max(grid_area.end - grid_area.start, 0.0);
    let free_space = f32_max(grid_area_size - resolved_size - non_auto_margin.sum(), 0.0);

    // Expand auto margins to fill available space
    let auto_margin_count = margin.start.is_none() as u8 + margin.end.is_none() as u8;
    let auto_margin_size = if auto_margin_count > 0 { free_space / auto_margin_count as f32 } else { 0.0 };
    let resolved_margin = Line {
        start: margin.start.unwrap_or(auto_margin_size) + baseline_shim,
        end: margin.end.unwrap_or(auto_margin_size),
    };

    let overflows = resolved_size + non_auto_margin.sum() > grid_area_size;
    let alignment_keyword = resolve_self_alignment_safety(alignment_style, overflows);

    // Compute offset in the axis
    let alignment_based_offset = match alignment_keyword {
        // TODO: Add support for baseline alignment. For now we treat it as "start".
        AlignItemsKeyword::Start
        | AlignItemsKeyword::FlexStart
        | AlignItemsKeyword::Baseline
        | AlignItemsKeyword::Stretch => {
            if direction.is_rtl() {
                grid_area_size - resolved_size - resolved_margin.end
            } else {
                resolved_margin.start
            }
        }
        AlignItemsKeyword::End | AlignItemsKeyword::FlexEnd => {
            if direction.is_rtl() {
                resolved_margin.start
            } else {
                grid_area_size - resolved_size - resolved_margin.end
            }
        }
        AlignItemsKeyword::Center => {
            (grid_area_size - resolved_size + resolved_margin.start - resolved_margin.end) / 2.0
        }
        // Normal is resolved, and SelfStart/SelfEnd are resolved to Start/End against
        // the item's own direction, in `align_and_position_item`.
        AlignItemsKeyword::Normal | AlignItemsKeyword::SelfStart | AlignItemsKeyword::SelfEnd => unreachable!(),
    };

    let offset_within_area = if position.is_out_of_flow() {
        match (inset.start, inset.end) {
            (Some(start), Some(end)) => {
                if direction.is_rtl() {
                    grid_area_size - end - resolved_size - non_auto_margin.end
                } else {
                    start + non_auto_margin.start
                }
            }
            (Some(start), None) => start + non_auto_margin.start,
            (None, Some(end)) => grid_area_size - end - resolved_size - non_auto_margin.end,
            (None, None) => alignment_based_offset,
        }
    } else {
        alignment_based_offset
    };

    (grid_area.start + offset_within_area, resolved_margin)
}

/// The offset applied to an item in a single axis by its `inset` if it is `position: relative`
fn relative_offset(position: Position, inset: Line<Option<f32>>, direction: Direction) -> f32 {
    if position != Position::Relative {
        return 0.0;
    }
    let relative_inset = if direction.is_rtl() {
        inset.end.map(|pos| -pos).or(inset.start)
    } else {
        inset.start.or(inset.end.map(|pos| -pos))
    };
    relative_inset.unwrap_or(0.0)
}
