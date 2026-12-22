//! This module is a partial implementation of the CSS Grid Level 1 specification
//! <https://www.w3.org/TR/css-grid-1>
#[cfg(feature = "content_size")]
use super::common::scrollable_overflow::{ScrollableOverflowContainer, finalize_scrollable_overflow};
use crate::geometry::{AbsoluteAxis, AbstractAxis, InBothAbsAxis};
use crate::geometry::{Line, Point, Rect, Size};
use crate::style::{AlignContent, AlignItems, AvailableSpace, Contain, ContainingBlockClaims, Overflow};
use crate::tree::{
    AxisStaticPosition, Baselines, Layout, LayoutInput, LayoutOutput, LayoutPartialTree, LayoutPartialTreeExt, NodeId,
    OofCandidate, OofCandidates, OofPositioningArea, RunMode, SizingMode,
};
use crate::util::MaybeMath;
use crate::util::debug::debug_log;
use crate::util::sys::{GridTrackVec, Vec, f32_max, f32_min};
use crate::util::{MaybeResolve, ResolveOrZero};
use crate::{
    BoxGenerationMode, BoxSizing, CoreStyle, Direction, GridContainerStyle, GridItemStyle, LayoutGridContainer,
    RequestedAxis, style_helpers::*,
};
use alignment::{align_and_position_item, align_tracks};
use explicit_grid::{AutoRepeatStrategy, compute_explicit_grid_size_in_axis, initialize_grid_tracks};
use implicit_grid::compute_grid_size_estimate;
use placement::{ItemPlacement, place_grid_items};
use subgrid::{Nest, SubgridAttachment, SubgridItem, automatic_subgrid_span, subgridded_axes};
use track_sizing::{
    compute_alignment_gutter_adjustment, determine_if_item_crosses_flexible_or_intrinsic_tracks,
    resolve_item_track_indexes, track_sizing_algorithm,
};
use types::{CellOccupancyMatrix, GridAreasMap, GridTrack, NamedLineResolver};

use crate::sys::{DefaultCheapStr, String};
use crate::{CheapCloneStr, GridAreaAxis, GridPlacement};
use core::ops::Range;
use types::{GridItem, GridTrackKind, TrackCounts};

pub(crate) use types::{GridCoordinate, GridLine, MAX_GRID_TRACKS, MAX_OZ_LINE, MIN_OZ_LINE, OriginZeroLine};

#[cfg(feature = "grid_lanes")]
pub use lanes::{DetailedGridLanesInfo, DetailedGridLanesItemInfo, compute_grid_lanes_layout};
pub use subgrid::SubgridContext;
pub use types::{GridLineNames, GridLineNamesIter};

mod alignment;
mod explicit_grid;
mod implicit_grid;
#[cfg(feature = "grid_lanes")]
mod lanes;
mod placement;
mod subgrid;
mod track_sizing;
mod types;
mod util;
/// The grid container's resolved box, size constraints, alignment styles and available space,
/// computed once from the container's style and the layout inputs before the grid is laid out
#[derive(Clone, Copy)]
struct GridContainerConstants {
    /// The container's `direction` style
    direction: Direction,
    /// The container's `contain` style
    contain: Contain,
    /// Which positioning schemes the container is a containing block for
    containing_block_claims: ContainingBlockClaims,
    /// The container's resolved padding
    padding: Rect<f32>,
    /// The container's resolved border
    border: Rect<f32>,
    /// The sum of padding and border in each axis
    padding_border_size: Size<f32>,
    /// The container's border-box min size, if definite
    min_size: Size<Option<f32>>,
    /// The container's border-box max size, if definite
    max_size: Size<Option<f32>>,
    /// The container's border-box preferred size, if definite
    preferred_size: Size<Option<f32>>,
    /// The space reserved for scrollbars in each axis
    scrollbar_gutter: Point<f32>,
    /// Whether the container's overflow makes it a scroll container
    #[cfg(feature = "content_size")]
    is_scroll_container: bool,
    /// Padding, border and scrollbar gutter combined
    content_box_inset: Rect<f32>,
    /// The container's `align-content` style
    align_content: AlignContent,
    /// The container's `justify-content` style
    justify_content: AlignContent,
    /// The container's `align-items` style
    align_items: AlignItems,
    /// The container's `justify-items` style
    justify_items: AlignItems,
    /// The space available to size the grid tracks in each axis
    available_grid_space: Size<AvailableSpace>,
    /// The container's border-box size, if definite
    outer_node_size: Size<Option<f32>>,
    /// The container's content-box min size, if definite
    inner_min_size: Size<Option<f32>>,
    /// The container's content-box max size, if definite
    inner_max_size: Size<Option<f32>>,
    /// The container's content-box size, if definite
    inner_node_size: Size<Option<f32>>,
}

impl GridContainerConstants {
    /// The size of the container's content box, given the size of its border box
    fn content_box_size(&self, border_box: Size<f32>) -> Size<f32> {
        (border_box - self.content_box_inset.sum_axes()).map(|size| f32_max(size, 0.0))
    }
}

/// Resolve the grid container's style against the layout inputs (step 1 of `compute_grid_layout`)
fn compute_container_constants<Tree: LayoutGridContainer>(
    tree: &Tree,
    style: &Tree::GridContainerStyle<'_>,
    inputs: LayoutInput,
) -> GridContainerConstants {
    let LayoutInput { known_dimensions, parent_size, available_space, .. } = inputs;

    let direction = style.direction();
    let contain = style.contain();
    let containing_block_claims = style.is_containing_block();

    // 1. Compute "available grid space"
    // https://www.w3.org/TR/css-grid-1/#available-grid-space
    let aspect_ratio = style.aspect_ratio();
    let padding = style.padding().resolve_or_zero(parent_size.width, |val, basis| tree.calc(val, basis));
    let border = style.border().resolve_or_zero(parent_size.width, |val, basis| tree.calc(val, basis));
    let padding_border = padding + border;
    let padding_border_size = padding_border.sum_axes();
    let box_sizing_adjustment =
        if style.box_sizing() == BoxSizing::ContentBox { padding_border_size } else { Size::ZERO };

    let min_size = style
        .min_size()
        .maybe_resolve(parent_size, |val, basis| tree.calc(val, basis))
        .maybe_apply_aspect_ratio(aspect_ratio)
        .maybe_add(box_sizing_adjustment);
    let max_size = style
        .max_size()
        .maybe_resolve(parent_size, |val, basis| tree.calc(val, basis))
        .maybe_apply_aspect_ratio(aspect_ratio)
        .maybe_add(box_sizing_adjustment);
    let preferred_size = if inputs.sizing_mode == SizingMode::InherentSize {
        style
            .size()
            .maybe_resolve(parent_size, |val, basis| tree.calc(val, basis))
            .maybe_apply_aspect_ratio(style.aspect_ratio())
            .maybe_add(box_sizing_adjustment)
    } else {
        Size::NONE
    };

    // Scrollbar gutters are reserved when the `overflow` property is set to `Overflow::Scroll`.
    // However, the axis are switched (transposed) because a node that scrolls vertically needs
    // *horizontal* space to be reserved for a scrollbar
    let scrollbar_gutter = style.overflow().transpose().map(|overflow| match overflow {
        Overflow::Scroll => style.scrollbar_width(),
        _ => 0.0,
    });
    #[cfg(feature = "content_size")]
    let is_scroll_container = {
        let overflow = style.overflow();
        overflow.x.is_scroll_container() || overflow.y.is_scroll_container()
    };
    let mut content_box_inset = padding_border;
    content_box_inset.bottom += scrollbar_gutter.y;

    match direction {
        Direction::Ltr => content_box_inset.right += scrollbar_gutter.x,
        Direction::Rtl => content_box_inset.left += scrollbar_gutter.x,
    };

    // `normal` behaves as `stretch` for grid containers
    let align_content = style.grid_align_content(AbstractAxis::Block);
    let justify_content = style.grid_align_content(AbstractAxis::Inline);
    let align_items = style.align_items();
    let justify_items = style.justify_items();
    let constrained_available_space = known_dimensions
        .or(preferred_size)
        .map(|size| size.map(AvailableSpace::Definite))
        .unwrap_or(available_space)
        .maybe_clamp(min_size, max_size)
        .maybe_max(padding_border_size);

    let available_grid_space = Size {
        width: constrained_available_space
            .width
            .map_definite_value(|space| space - content_box_inset.horizontal_axis_sum()),
        height: constrained_available_space
            .height
            .map_definite_value(|space| space - content_box_inset.vertical_axis_sum()),
    };

    let outer_node_size =
        known_dimensions.or(preferred_size).maybe_clamp(min_size, max_size).maybe_max(padding_border_size);

    // The track sizing algorithm operates on the grid container's content box, so the min/max sizes
    // (which are border-box sizes) need converting to content-box sizes before being passed to it
    let inner_min_size = min_size.maybe_sub(content_box_inset.sum_axes());
    let inner_max_size = max_size.maybe_sub(content_box_inset.sum_axes());
    let inner_node_size = Size {
        width: outer_node_size.width.map(|space| space - content_box_inset.horizontal_axis_sum()),
        height: outer_node_size.height.map(|space| space - content_box_inset.vertical_axis_sum()),
    };

    GridContainerConstants {
        direction,
        contain,
        containing_block_claims,
        padding,
        border,
        padding_border_size,
        min_size,
        max_size,
        preferred_size,
        scrollbar_gutter,
        #[cfg(feature = "content_size")]
        is_scroll_container,
        content_box_inset,
        align_content,
        justify_content,
        align_items,
        justify_items,
        available_grid_space,
        outer_node_size,
        inner_min_size,
        inner_max_size,
        inner_node_size,
    }
}

/// A grid whose items have been placed, along with its tracks
#[derive(Default)]
struct PlacedGrid<S: CheapCloneStr> {
    /// The in-flow items, in document order
    items: Vec<GridItem>,
    /// The column tracks and gutters
    columns: GridTrackVec<GridTrack>,
    /// The row tracks and gutters
    rows: GridTrackVec<GridTrack>,
    /// The number of explicit and implicit columns
    column_counts: TrackCounts,
    /// The number of explicit and implicit rows
    row_counts: TrackCounts,
    /// Resolves the line and area names used by out-of-flow children
    name_resolver: NamedLineResolver<S>,
    /// The names of each column line in the explicit grid
    column_line_names: GridLineNames<S>,
    /// The names of each row line in the explicit grid
    row_line_names: GridLineNames<S>,
    /// Whether any item participates in baseline alignment
    has_baseline_aligned_item: bool,
    /// The number of `auto-fill`/`auto-fit` repetitions in each axis
    auto_repetition_counts: InBothAbsAxis<u16>,
    /// Which axes adopt their tracks from the parent grid
    subgridded_axes: InBothAbsAxis<bool>,
    /// The items that are subgrids of this grid
    subgrids: Vec<SubgridItem>,
    /// The items that contribute to sizing this grid's tracks in each axis if it is part of a nest of subgrids,
    /// which includes items of subgrids. Unused otherwise.
    nest_items: Size<Vec<GridItem>>,
}

impl<S: CheapCloneStr> PlacedGrid<S> {
    /// The sum of the base sizes of the tracks (and gutters) in the given axis
    fn track_sum(&self, axis: AbstractAxis) -> f32 {
        self.tracks(axis).iter().map(|track| track.base_size).sum()
    }

    /// The tracks and gutters in the given axis
    fn tracks(&self, axis: AbstractAxis) -> &GridTrackVec<GridTrack> {
        match axis {
            AbstractAxis::Inline => &self.columns,
            AbstractAxis::Block => &self.rows,
        }
    }

    /// The tracks and gutters in the given axis
    fn tracks_mut(&mut self, axis: AbstractAxis) -> &mut GridTrackVec<GridTrack> {
        match axis {
            AbstractAxis::Inline => &mut self.columns,
            AbstractAxis::Block => &mut self.rows,
        }
    }

    /// The number of explicit and implicit tracks in the given axis
    fn track_counts(&self, axis: AbstractAxis) -> TrackCounts {
        match axis {
            AbstractAxis::Inline => self.column_counts,
            AbstractAxis::Block => self.row_counts,
        }
    }

    /// The items that contribute to sizing the tracks in the given axis if this grid is part of a nest of subgrids
    fn nest_items_mut(&mut self, axis: AbstractAxis) -> &mut Vec<GridItem> {
        match axis {
            AbstractAxis::Inline => &mut self.nest_items.width,
            AbstractAxis::Block => &mut self.nest_items.height,
        }
    }

    /// Run the track sizing algorithm in the given axis. If the grid has subgrids then `nest` takes over, because the
    /// items of those subgrids also contribute to this grid's tracks.
    #[inline(always)]
    fn size_axis<Tree: LayoutGridContainer<CustomIdent = S>>(
        &mut self,
        tree: &mut Tree,
        nest: &mut Nest<S>,
        axis: AbstractAxis,
        constants: &GridContainerConstants,
        inner_node_size: Size<Option<f32>>,
        get_track_size_estimate: fn(&GridTrack, Option<f32>, &Tree) -> Option<f32>,
    ) {
        if !nest.is_empty() {
            return nest.size_axis(tree, self, axis, constants, inner_node_size);
        }
        let GridContainerConstants { align_content, justify_content, .. } = *constants;
        let (axis_tracks, other_axis_tracks, axis_alignment, other_axis_alignment) = match axis {
            AbstractAxis::Inline => (&mut self.columns, &mut self.rows, justify_content, align_content),
            AbstractAxis::Block => (&mut self.rows, &mut self.columns, align_content, justify_content),
        };
        track_sizing_algorithm(
            tree,
            axis,
            constants.inner_min_size.get(axis),
            constants.inner_max_size.get(axis),
            axis_alignment,
            other_axis_alignment,
            constants.available_grid_space,
            inner_node_size,
            axis_tracks,
            other_axis_tracks,
            &mut self.items,
            get_track_size_estimate,
            // TODO: Support baseline alignment in the vertical axis
            axis == AbstractAxis::Inline && self.has_baseline_aligned_item,
        );
    }

    /// Size the grid's subgrids (if any) in the given axis, now that its own tracks have been sized
    #[inline(always)]
    fn finalize_axis<Tree: LayoutGridContainer<CustomIdent = S>>(
        &mut self,
        tree: &mut Tree,
        nest: &mut Nest<S>,
        axis: AbstractAxis,
        constants: &GridContainerConstants,
        content_box_size: Option<f32>,
    ) {
        if !nest.is_empty() {
            nest.finalize_axis(tree, self, axis, constants, content_box_size);
        }
    }

    /// Clear the items' cached intrinsic contributions in the given axis
    fn clear_contributions(&mut self, axis: AbstractAxis) {
        for item in self.items.iter_mut() {
            item.grid_area_size_cache = None;
            item.min_content_contribution_cache.set(axis, None);
            item.max_content_contribution_cache.set(axis, None);
            item.minimum_contribution_cache.set(axis, None);
        }
    }

    /// Recompute the min-content contribution of each item that crosses an intrinsically sized track in the
    /// given axis, now that both axes have been sized. Returns whether any of the contributions changed.
    fn update_contributions<Tree: LayoutGridContainer<CustomIdent = S>>(
        &mut self,
        tree: &mut Tree,
        nest: &mut Nest<S>,
        axis: AbstractAxis,
        inner_node_size: Size<Option<f32>>,
    ) -> bool {
        if !nest.is_empty() {
            return nest.update_contributions(tree, self, axis, inner_node_size);
        }
        let (axis_tracks, other_axis_tracks) = match axis {
            AbstractAxis::Inline => (&self.columns, &self.rows),
            AbstractAxis::Block => (&self.rows, &self.columns),
        };
        update_item_contributions(tree, axis, axis_tracks, other_axis_tracks, &mut self.items, inner_node_size)
    }
}

/// Recompute the min-content contribution of each of `items` that crosses an intrinsically sized track in the given
/// axis, now that both axes have been sized. Returns whether any of the contributions changed.
fn update_item_contributions(
    tree: &mut impl LayoutPartialTree,
    axis: AbstractAxis,
    axis_tracks: &[GridTrack],
    other_axis_tracks: &[GridTrack],
    items: &mut [GridItem],
    inner_node_size: Size<Option<f32>>,
) -> bool {
    let mut any_changed = false;
    for item in items.iter_mut().filter(|item| item.crosses_intrinsic_track(axis)) {
        let grid_area_size = item.grid_area_size(
            axis,
            axis_tracks,
            other_axis_tracks,
            inner_node_size,
            |track: &GridTrack, _| Some(track.base_size),
            &|val, basis| tree.calc(val, basis),
        );
        let available_space = grid_area_size.with(axis, None);
        let min_content_contribution = item.min_content_contribution(axis, tree, grid_area_size, available_space);

        any_changed |= Some(min_content_contribution) != item.min_content_contribution_cache.get(axis);

        item.grid_area_size_cache = Some(grid_area_size);
        item.min_content_contribution_cache.set(axis, Some(min_content_contribution));
        item.max_content_contribution_cache.set(axis, None);
        item.minimum_contribution_cache.set(axis, None);
    }
    any_changed
}

/// Grid layout algorithm
/// This consists of a few phases:
///   - Resolving the explicit grid and placing items, which also resolves the implicit grid (`place_grid`)
///   - Track (row/column) sizing (`size_grid`)
///   - Alignment & Final item placement (`position_grid`)
pub fn compute_grid_layout<Tree: LayoutGridContainer>(
    tree: &mut Tree,
    node: NodeId,
    inputs: LayoutInput,
) -> LayoutOutput {
    let style = tree.get_grid_container_style(node);
    let constants = compute_container_constants(tree, &style, inputs);

    debug_log!("parent_size", dbg:inputs.parent_size);
    debug_log!("outer_node_size", dbg:constants.outer_node_size);
    debug_log!("inner_node_size", dbg:constants.inner_node_size);

    // Short-circuit layout if the container's size is fully determined by the container's size and the run mode
    // is ComputeSize (and thus the container's size is all that we're interested in)
    if inputs.run_mode == RunMode::ComputeSize {
        if let Size { width: Some(width), height: Some(height) } = constants.outer_node_size {
            return LayoutOutput::from_outer_size(Size { width, height });
        }

        // We can also short-circuit if the width is known and only the width has been requested.
        if inputs.axis == RequestedAxis::Horizontal {
            if let Some(width) = constants.outer_node_size.width {
                return LayoutOutput::from_outer_size(Size { width, height: 0.0 });
            }
        }
    }

    let mut grid = place_grid(tree, node, style, &constants, None);
    let mut nest = Nest::new(tree, node, &mut grid, &constants);
    let container_border_box = size_grid(tree, &mut grid, &mut nest, &constants, inputs);

    // If only the container's size has been requested
    if inputs.run_mode == RunMode::ComputeSize {
        return LayoutOutput::from_outer_size(container_border_box);
    }

    position_grid(tree, node, grid, &mut nest, &constants, container_border_box)
}

/// Lay out a subgrid whose tracks have already been sized along with those of the grid that it is nested within
///
/// This is called by implementations of
/// [`LayoutGridContainer::compute_subgrid_layout`](LayoutGridContainer::compute_subgrid_layout).
pub fn compute_subgrid_layout<Tree: LayoutGridContainer>(
    tree: &mut Tree,
    node: NodeId,
    subgrid: SubgridContext<'_, Tree::CustomIdent>,
) -> LayoutOutput {
    let (grid, constants, container_border_box, nest) = subgrid.into_sized_grid();
    position_grid(tree, node, grid, nest, &constants, container_border_box)
}

/// The number of `auto-fill`/`auto-fit` repetitions and the total number of tracks in the `grid-template-columns` and
/// `grid-template-rows` of a grid container
fn compute_explicit_track_counts(
    tree: &impl LayoutGridContainer,
    style: &impl GridContainerStyle,
    constants: &GridContainerConstants,
) -> InBothAbsAxis<(u16, u16)> {
    let GridContainerConstants { padding_border_size, min_size, max_size, content_box_inset, outer_node_size, .. } =
        *constants;

    // This is very similar to the inner_node_size except if the inner_node_size is not definite but the node
    // has a min- or max- size style then that will be used in it's place.
    let auto_fit_container_size = outer_node_size
        .or(max_size)
        .or(min_size)
        .maybe_clamp(min_size, max_size)
        .maybe_max(padding_border_size)
        .maybe_sub(content_box_inset.sum_axes());

    // If the grid container has a definite size or max size in the relevant axis:
    //   - then the number of repetitions is the largest possible positive integer that does not cause the grid to overflow the content
    //     box of its grid container.
    // Otherwise, if the grid container has a definite min size in the relevant axis:
    //   - then the number of repetitions is the smallest possible positive integer that fulfills that minimum requirement
    // Otherwise, the specified track list repeats only once.
    let auto_repeat_fit_strategy = outer_node_size.or(max_size).map(|val| match val {
        Some(_) => AutoRepeatStrategy::MaxRepetitionsThatDoNotOverflow,
        None => AutoRepeatStrategy::MinRepetitionsThatDoOverflow,
    });

    // Compute the number of rows and columns in the explicit grid *template*
    // (explicit tracks from grid_areas are computed separately below)
    let horizontal = compute_explicit_grid_size_in_axis(
        style,
        auto_fit_container_size.width,
        auto_repeat_fit_strategy.width,
        |val, basis| tree.calc(val, basis),
        AbsoluteAxis::Horizontal,
        None,
    );
    let vertical = compute_explicit_grid_size_in_axis(
        style,
        auto_fit_container_size.height,
        auto_repeat_fit_strategy.height,
        |val, basis| tree.calc(val, basis),
        AbsoluteAxis::Vertical,
        None,
    );
    InBothAbsAxis { horizontal, vertical }
}

/// Resolve the explicit grid, place the items and initialise the tracks (steps 2 to 5 of `compute_grid_layout`)
///
/// If the grid is a subgrid then `subgrid` describes how it is attached to its parent grid.
fn place_grid<Tree: LayoutGridContainer>(
    tree: &Tree,
    node: NodeId,
    style: Tree::GridContainerStyle<'_>,
    constants: &GridContainerConstants,
    subgrid: Option<SubgridAttachment<'_, Tree::CustomIdent>>,
) -> PlacedGrid<Tree::CustomIdent> {
    let GridContainerConstants { align_items, justify_items, .. } = *constants;

    // Note: we avoid accessing the grid rows/columns methods more than once as this can
    // cause an expensive-ish computation
    let grid_template_columns = style.grid_template_columns();
    let grid_template_rows = style.grid_template_rows();
    let grid_auto_columns = style.grid_auto_columns();
    let grid_auto_rows = style.grid_auto_rows();

    // 2. Resolve the explicit grid

    let InBothAbsAxis {
        horizontal: (col_auto_repetition_count, grid_template_col_count),
        vertical: (row_auto_repetition_count, grid_template_row_count),
    } = compute_explicit_track_counts(tree, &style, constants);

    // type CustomIdent<'a> = <<Tree as LayoutPartialTree>::CoreContainerStyle<'_> as CoreStyle>::CustomIdent;
    let mut name_resolver = NamedLineResolver::new(&style, col_auto_repetition_count, row_auto_repetition_count);

    // Clamp the explicit grid to MAX_GRID_TRACKS tracks in each axis
    // https://www.w3.org/TR/css-grid-1/#overlarge-grids
    let mut explicit_col_count = grid_template_col_count.max(name_resolver.area_column_count()).min(MAX_GRID_TRACKS);
    let mut explicit_row_count = grid_template_row_count.max(name_resolver.area_row_count()).min(MAX_GRID_TRACKS);

    name_resolver.set_explicit_column_count(explicit_col_count);
    name_resolver.set_explicit_row_count(explicit_row_count);

    // The explicit grid of a subgridded axis is the tracks that the subgrid spans in its parent, and there are no
    // implicit tracks: https://www.w3.org/TR/css-grid-2/#subgrid-implicit
    let mut adopted_track_counts = InBothAbsAxis { horizontal: None, vertical: None };
    if let Some(subgrid) = &subgrid {
        subgrid.inherit_line_names(tree, &style, &mut name_resolver);
        adopted_track_counts = subgrid.adopted_track_counts();
        explicit_col_count = adopted_track_counts.horizontal.unwrap_or(explicit_col_count);
        explicit_row_count = adopted_track_counts.vertical.unwrap_or(explicit_row_count);
    }

    // Build the per-line names of the explicit grid from the name resolver's collected pairs
    let column_line_names = name_resolver.detailed_line_names(AbsoluteAxis::Horizontal);
    let row_line_names = name_resolver.detailed_line_names(AbsoluteAxis::Vertical);

    // 3. Create the grid items (in document order) and resolve the named lines in their `grid-row`/`grid-column` styles
    // Absolutely positioned children do not take part in grid placement and do not create implicit tracks,
    // so they are excluded here. Each child's style is read and its named lines resolved exactly once; the
    // results drive both the grid size estimate and item placement below.
    let child_count = tree.child_count(node);
    let mut items: Vec<GridItem> = Vec::with_capacity(child_count);
    let mut placements: Vec<ItemPlacement> = Vec::with_capacity(child_count);
    let mut subgrids: Vec<SubgridItem> = Vec::new();
    for (index, child_node) in tree.child_ids(node).enumerate() {
        let child_style = tree.get_grid_child_style(child_node);
        if child_style.box_generation_mode() == BoxGenerationMode::None || child_style.position().is_out_of_flow() {
            continue;
        }
        let mut placement = InBothAbsAxis {
            horizontal: name_resolver
                .resolve_column_names(&child_style.grid_column())
                .into_origin_zero(explicit_col_count),
            vertical: name_resolver.resolve_row_names(&child_style.grid_row()).into_origin_zero(explicit_row_count),
        };

        let mut item =
            GridItem::new_with_style_and_order(child_node, child_style, align_items, justify_items, index as u32);

        if let Some(container_style) = tree.get_subgrid_container_style(child_node) {
            let axes = subgridded_axes(&container_style);
            if axes.horizontal || axes.vertical {
                if axes.horizontal {
                    placement.horizontal =
                        automatic_subgrid_span(placement.horizontal, container_style.grid_template_columns());
                }
                if axes.vertical {
                    placement.vertical =
                        automatic_subgrid_span(placement.vertical, container_style.grid_template_rows());
                }
                item.stretch_subgridded_axes(axes);
                subgrids.push(SubgridItem { item_index: items.len(), axes, nest_index: 0 });
            }
        }

        if let Some(track_count) = adopted_track_counts.horizontal {
            placement.horizontal = placement.horizontal.clamp_to_adopted_tracks(track_count);
        }
        if let Some(track_count) = adopted_track_counts.vertical {
            placement.vertical = placement.vertical.clamp_to_adopted_tracks(track_count);
        }
        placements.push(placement);
        items.push(item);
    }

    // 4. Implicit Grid: Estimate Track Counts
    // Estimate the number of rows and columns in the implicit grid (= the entire grid)
    // This is necessary as part of placement. Doing it early here is a perf optimisation to reduce allocations.
    let (est_col_counts, est_row_counts) =
        compute_grid_size_estimate(explicit_col_count, explicit_row_count, &placements);

    // 5. Grid Item Placement
    // Match items (children) to a definite grid position (row start/end and column start/end position)
    let mut cell_occupancy_matrix = CellOccupancyMatrix::with_track_counts(est_col_counts, est_row_counts);
    // `items` is in document order from here on (placement only fills in each item's grid area). The track
    // sizing and baseline passes sort references to the items rather than the items themselves.
    place_grid_items(&mut cell_occupancy_matrix, &mut items, &placements, style.grid_auto_flow(), adopted_track_counts);

    // Extract track counts from previous step (auto-placement can expand the number of tracks)
    let column_counts = *cell_occupancy_matrix.track_counts(AbsoluteAxis::Horizontal);
    let row_counts = *cell_occupancy_matrix.track_counts(AbsoluteAxis::Vertical);

    // 5. Initialize Tracks
    // Initialize (explicit and implicit) grid tracks (and gutters)
    // This resolves the min and max track sizing functions for all tracks and gutters
    let mut columns = GridTrackVec::new();
    let mut rows = GridTrackVec::new();
    initialize_grid_tracks(
        &mut columns,
        column_counts,
        &style,
        AbsoluteAxis::Horizontal,
        col_auto_repetition_count,
        |column_index| cell_occupancy_matrix.column_is_occupied(column_index),
    );
    initialize_grid_tracks(
        &mut rows,
        row_counts,
        &style,
        AbsoluteAxis::Vertical,
        row_auto_repetition_count,
        |row_index| cell_occupancy_matrix.row_is_occupied(row_index),
    );

    drop(grid_template_rows);
    drop(grid_template_columns);
    drop(grid_auto_rows);
    drop(grid_auto_columns);
    drop(style);

    // Convert grid placements in origin-zero coordinates to indexes into the GridTrack (rows and columns) vectors
    // This computation is relatively trivial, but it requires the final number of negative (implicit) tracks in
    // each axis, and doing it up-front here means we don't have to keep repeating that calculation
    resolve_item_track_indexes(&mut items, column_counts, row_counts);
    // For each item, and in each axis, determine whether the item crosses any flexible (fr) tracks
    // Record this as a boolean (per-axis) on each item for later use in the track-sizing algorithm
    determine_if_item_crosses_flexible_or_intrinsic_tracks(&mut items, &columns, &rows);

    // Determine if the grid has any baseline aligned items
    let has_baseline_aligned_item = items.iter().any(|item| item.participates_in_baseline_alignment());

    PlacedGrid {
        items,
        columns,
        rows,
        column_counts,
        row_counts,
        name_resolver,
        column_line_names,
        row_line_names,
        has_baseline_aligned_item,
        auto_repetition_counts: InBothAbsAxis {
            horizontal: col_auto_repetition_count,
            vertical: row_auto_repetition_count,
        },
        subgridded_axes: InBothAbsAxis {
            horizontal: adopted_track_counts.horizontal.is_some(),
            vertical: adopted_track_counts.vertical.is_some(),
        },
        subgrids,
        nest_items: Size { width: Vec::new(), height: Vec::new() },
    }
}

/// Size the tracks and the container (steps 6 and 7 of `compute_grid_layout`), returning the container's
/// border-box size. In [`RunMode::ComputeSize`] this does only the sizing needed for the requested axis.
fn size_grid<Tree: LayoutGridContainer>(
    tree: &mut Tree,
    grid: &mut PlacedGrid<Tree::CustomIdent>,
    nest: &mut Nest<Tree::CustomIdent>,
    constants: &GridContainerConstants,
    inputs: LayoutInput,
) -> Size<f32> {
    let GridContainerConstants {
        padding_border_size,
        min_size,
        max_size,
        preferred_size,
        content_box_inset,
        outer_node_size,
        mut inner_node_size,
        ..
    } = *constants;
    let LayoutInput { known_dimensions, run_mode, .. } = inputs;

    // 6. Track Sizing

    // Run track sizing algorithm for Inline axis
    grid.size_axis(
        tree,
        nest,
        AbstractAxis::Inline,
        constants,
        inner_node_size,
        |track: &GridTrack, parent_size: Option<f32>, tree: &Tree| {
            track.max_track_sizing_function.definite_value(parent_size, |val, basis| tree.calc(val, basis))
        },
    );
    let initial_column_sum = grid.track_sum(AbstractAxis::Inline);
    inner_node_size.width = inner_node_size.width.or_else(|| initial_column_sum.into());

    // If only the container's width has been requested then we can skip sizing the rows entirely (which avoids
    // measuring the height of every item), as column sizing is not re-run when only computing the container's size.
    // Note: the short-circuit in `compute_grid_layout` has already handled the case where the container's width is known.
    if run_mode == RunMode::ComputeSize && inputs.axis == RequestedAxis::Horizontal {
        let width = (initial_column_sum + content_box_inset.horizontal_axis_sum())
            .maybe_clamp(min_size.width, max_size.width)
            .max(padding_border_size.width);
        return Size { width, height: 0.0 };
    }

    grid.items.iter_mut().for_each(|item| item.grid_area_size_cache = None);

    // Now that the columns are sized, the subgrids' columns can be sized or adopted from them
    grid.finalize_axis(tree, nest, AbstractAxis::Inline, constants, inner_node_size.width);

    // Run track sizing algorithm for Block axis
    grid.size_axis(tree, nest, AbstractAxis::Block, constants, inner_node_size, |track, _, _| Some(track.base_size));
    let initial_row_sum = grid.track_sum(AbstractAxis::Block);

    debug_log!("initial_column_sum", dbg:initial_column_sum);
    debug_log!(dbg: grid.columns.iter().map(|track| track.base_size).collect::<Vec<_>>());
    debug_log!("initial_row_sum", dbg:initial_row_sum);
    debug_log!(dbg: grid.rows.iter().map(|track| track.base_size).collect::<Vec<_>>());

    // 7. Compute container size
    let resolved_style_size = known_dimensions.or(preferred_size);
    let resolve_container_size = |axis: AbstractAxis, track_sum: f32| {
        resolved_style_size
            .get(axis)
            .unwrap_or_else(|| track_sum + content_box_inset.sum_axes().get(axis))
            .maybe_clamp(min_size.get(axis), max_size.get(axis))
            .max(padding_border_size.get(axis))
    };
    let mut container_border_box = Size {
        width: resolve_container_size(AbstractAxis::Inline, initial_column_sum),
        height: resolve_container_size(AbstractAxis::Block, initial_row_sum),
    };

    // If only the container's size has been requested
    if run_mode == RunMode::ComputeSize {
        return container_border_box;
    }

    // The container's size is now determined, so percentages resolve against its content box when re-running track sizing.
    // This may be a no-op if the container's size was known upfront (in which case it already equals `inner_node_size`).
    inner_node_size = constants.content_box_size(container_border_box).map(Some);
    grid.finalize_axis(tree, nest, AbstractAxis::Block, constants, inner_node_size.height);

    // Column sizing must be re-run (once) if:
    //   - The grid container's width was initially indefinite and there are any columns with percentage track sizing functions
    //   - Any grid item crossing an intrinsically sized track's min content contribution width has changed
    // TODO: Only rerun sizing for tracks that actually require it rather than for all tracks if any need it.
    let has_percentage_column = grid.columns.iter().any(|track| track.uses_percentage());
    let has_percentage_row = grid.rows.iter().any(|track| track.uses_percentage());
    let parent_width_indefinite = outer_node_size.width.is_none();
    let mut rerun_column_sizing = parent_width_indefinite && has_percentage_column;
    let mut intrinsic_column_contribution_changed = false;

    if rerun_column_sizing {
        grid.clear_contributions(AbstractAxis::Inline);
    } else {
        intrinsic_column_contribution_changed =
            grid.update_contributions(tree, nest, AbstractAxis::Inline, inner_node_size);
        rerun_column_sizing = intrinsic_column_contribution_changed;
    }

    // Row sizing must be re-run (once) if:
    //   - The grid container's height was initially indefinite and there are any rows with percentage track sizing functions
    //   - Column sizing was re-run and any grid item crossing an intrinsically sized track's min content contribution height has changed
    // TODO: Only rerun sizing for tracks that actually require it rather than for all tracks if any need it.
    let parent_height_indefinite = outer_node_size.height.is_none();
    let mut rerun_row_sizing = parent_height_indefinite && has_percentage_row;
    let mut intrinsic_row_contribution_changed = false;

    if rerun_row_sizing {
        grid.clear_contributions(AbstractAxis::Block);
    }

    if rerun_column_sizing {
        // Re-run track sizing algorithm for Inline axis
        grid.size_axis(tree, nest, AbstractAxis::Inline, constants, inner_node_size, |track, _, _| {
            Some(track.base_size)
        });

        grid.finalize_axis(tree, nest, AbstractAxis::Inline, constants, inner_node_size.width);

        // The column widths may have changed, so the items' intrinsic height contributions need to be recomputed
        // (unless row sizing is being re-run anyway, in which case the caches have already been cleared).
        if !rerun_row_sizing {
            intrinsic_row_contribution_changed =
                grid.update_contributions(tree, nest, AbstractAxis::Block, inner_node_size);
            rerun_row_sizing = intrinsic_row_contribution_changed;
        }
    }

    if rerun_row_sizing {
        // Re-run track sizing algorithm for Block axis
        grid.size_axis(tree, nest, AbstractAxis::Block, constants, inner_node_size, |track, _, _| {
            Some(track.base_size)
        });
    }

    if intrinsic_column_contribution_changed && !has_percentage_column {
        container_border_box.width = resolve_container_size(AbstractAxis::Inline, grid.track_sum(AbstractAxis::Inline));
    }
    if intrinsic_row_contribution_changed && !has_percentage_row {
        container_border_box.height = resolve_container_size(AbstractAxis::Block, grid.track_sum(AbstractAxis::Block));
    }

    // The final sizes of the subgrids depend on the final sizes of this grid's tracks and on the space distributed
    // between them
    if !nest.is_empty() {
        let content_box_size = constants.content_box_size(container_border_box);
        grid.finalize_axis(tree, nest, AbstractAxis::Inline, constants, Some(content_box_size.width));
        grid.finalize_axis(tree, nest, AbstractAxis::Block, constants, Some(content_box_size.height));
    }

    container_border_box
}

/// Align the tracks, then lay out and position the children (steps 8 and 9 of `compute_grid_layout`)
fn position_grid<Tree: LayoutGridContainer>(
    tree: &mut Tree,
    node: NodeId,
    grid: PlacedGrid<Tree::CustomIdent>,
    nest: &mut Nest<Tree::CustomIdent>,
    constants: &GridContainerConstants,
    container_border_box: Size<f32>,
) -> LayoutOutput {
    let GridContainerConstants {
        direction,
        contain,
        containing_block_claims,
        padding,
        border,
        padding_border_size,
        scrollbar_gutter,
        #[cfg(feature = "content_size")]
        is_scroll_container,
        align_content,
        justify_content,
        align_items,
        justify_items,
        ..
    } = *constants;
    let PlacedGrid {
        mut items,
        mut columns,
        mut rows,
        column_counts,
        row_counts,
        name_resolver,
        mut column_line_names,
        mut row_line_names,
        subgridded_axes,
        subgrids,
        ..
    } = grid;
    let container_content_box = constants.content_box_size(container_border_box);

    // 8. Track Alignment

    // Align columns
    let inline_size_without_scrollbar = f32_max(container_border_box.width - padding_border_size.width, 0.0);
    let inline_scrollbar_gutter_for_alignment = f32_min(scrollbar_gutter.x, inline_size_without_scrollbar);
    align_tracks(
        container_content_box.get(AbstractAxis::Inline),
        Line {
            start: padding.left + if direction.is_rtl() { inline_scrollbar_gutter_for_alignment } else { 0.0 },
            end: padding.right + if direction.is_rtl() { 0.0 } else { inline_scrollbar_gutter_for_alignment },
        },
        Line { start: border.left, end: border.right },
        &mut columns,
        justify_content,
        direction.is_rtl(),
    );
    // Align rows
    align_tracks(
        container_content_box.get(AbstractAxis::Block),
        Line { start: padding.top, end: padding.bottom },
        Line { start: border.top, end: border.bottom },
        &mut rows,
        align_content,
        false,
    );

    // 9. Size, Align, and Position Grid Items

    #[cfg_attr(not(feature = "content_size"), allow(unused_mut))]
    let mut item_overflow_rect = Rect::ZERO;

    // Out-of-flow candidates in document order: direct out-of-flow children of the grid
    // interleaved with candidates bubbled from in-flow children's subtrees. These are laid out
    // by the out-of-flow positioning pass (`compute_oof_layout`), which runs after this algorithm.
    let mut oof_candidates = OofCandidates::new();

    let container_alignment_styles = InBothAbsAxis { horizontal: justify_items, vertical: align_items };

    let padding_box_inset = border
        + Rect {
            left: if direction.is_rtl() { scrollbar_gutter.x } else { 0.0 },
            right: if direction.is_rtl() { 0.0 } else { scrollbar_gutter.x },
            top: 0.0,
            bottom: scrollbar_gutter.y,
        };
    #[cfg(feature = "content_size")]
    let overflow_container = ScrollableOverflowContainer {
        parent_is_scroll_container: is_scroll_container,
        parent_size: Size { width: container_border_box.width - padding_box_inset.horizontal_axis_sum(), height: 0.0 },
        reversed: Point { x: direction.is_rtl(), y: false },
        padding,
    };

    // Position in-flow children (stored in items vector)
    let mut subgrids = subgrids.iter().peekable();
    for (index, item) in items.iter_mut().enumerate() {
        // Tracks are stored in logical order. In RTL the physical offsets are assigned
        // right-to-left, so an item's physical left edge is derived from its logical end
        // line and its physical right edge from its logical start line.
        let grid_area = Rect {
            top: rows[item.row_indexes.start as usize + 1].offset,
            bottom: rows[item.row_indexes.end as usize].offset,
            left: if direction.is_rtl() {
                columns[item.column_indexes.end as usize - 1].offset
            } else {
                columns[item.column_indexes.start as usize + 1].offset
            },
            right: if direction.is_rtl() {
                columns[item.column_indexes.start as usize].offset
            } else {
                columns[item.column_indexes.end as usize].offset
            },
        };
        #[cfg_attr(not(feature = "content_size"), allow(unused_variables))]
        let (overflow_contribution, y_position, height, baseline) = align_and_position_item(
            tree,
            item.node,
            index as u32,
            grid_area,
            Size { width: grid_area.right - grid_area.left, height: grid_area.bottom - grid_area.top }
                .map(|size| Some(f32_max(size, 0.0))),
            container_alignment_styles,
            InBothAbsAxis { horizontal: false, vertical: false },
            item.baseline_shim,
            direction,
            subgrids.next_if(|subgrid| subgrid.item_index == index).map(|subgrid| nest.context(subgrid.nest_index)),
            #[cfg(feature = "content_size")]
            padding_box_inset,
            #[cfg(feature = "content_size")]
            &overflow_container,
            &mut item.oof_candidates,
        );
        item.y_position = y_position;
        item.height = height;
        item.baseline = baseline;

        #[cfg(feature = "content_size")]
        {
            item_overflow_rect = item_overflow_rect.union(overflow_contribution);
        }
    }

    // Position hidden and absolutely positioned children, merging in the candidates bubbled out
    // of in-flow children's subtrees (`items` is sorted by `source_order`, i.e. child index)
    let mut order = items.len() as u32;
    let mut in_flow_items = items.iter_mut().peekable();
    (0..tree.child_count(node)).for_each(|index| {
        if let Some(item) = in_flow_items.next_if(|item| item.source_order as usize == index) {
            oof_candidates.append(&mut item.oof_candidates);
            return;
        }

        let child = tree.get_child_id(node, index);
        let child_style = tree.get_grid_child_style(child);

        // Position hidden child
        if child_style.box_generation_mode() == BoxGenerationMode::None {
            drop(child_style);
            tree.set_unrounded_layout(child, &Layout::with_order(order));
            tree.perform_child_layout(
                child,
                Size::NONE,
                Size::NONE,
                Size::MAX_CONTENT,
                SizingMode::InherentSize,
                Line::FALSE,
            );
            order += 1;
            return;
        }

        // Emit out-of-flow children as candidates for the out-of-flow positioning pass
        // (`compute_oof_layout`), which lays out those for which this grid is the containing
        // block after this algorithm has run (resolving their grid areas from the detailed grid
        // info recorded below).
        if child_style.position().is_out_of_flow() {
            let position = child_style.position();
            let item_direction = child_style.direction();
            let justify_self = child_style.justify_self().unwrap_or(justify_items).resolve_self_relative(
                item_direction,
                direction,
                true,
            );
            let align_self =
                child_style.align_self().unwrap_or(align_items).resolve_self_relative(item_direction, direction, false);

            // The static-position rectangle: the grid area determined by the grid-placement
            // properties when this grid is the child's containing block, and otherwise the
            // grid's content box, as if the child were the sole grid item in a grid area
            // coinciding with the grid's content edges (grid placement does not apply when the
            // grid is not the containing block).
            // https://www.w3.org/TR/css-grid-1/#static-position
            let area = if containing_block_claims.for_position(position) {
                resolve_static_position_grid_area(
                    &child_style,
                    &name_resolver,
                    row_counts,
                    column_counts,
                    &rows,
                    &columns,
                    direction,
                    border,
                    scrollbar_gutter,
                    container_border_box,
                )
            } else {
                Rect {
                    left: border.left + padding.left + if direction.is_rtl() { scrollbar_gutter.x } else { 0.0 },
                    right: container_border_box.width
                        - border.right
                        - padding.right
                        - if direction.is_rtl() { 0.0 } else { scrollbar_gutter.x },
                    top: border.top + padding.top,
                    bottom: container_border_box.height - border.bottom - padding.bottom - scrollbar_gutter.y,
                }
            };
            drop(child_style);

            oof_candidates.push(OofCandidate {
                node: child,
                order,
                position,
                static_position: Point {
                    x: AxisStaticPosition::from_alignment(
                        justify_self,
                        Line { start: area.left, end: area.right },
                        direction.is_rtl(),
                    ),
                    y: AxisStaticPosition::from_alignment(
                        align_self,
                        Line { start: area.top, end: area.bottom },
                        false,
                    ),
                },
            });

            order += 1;
        }
    });

    let absolute_position_area = container_border_box - padding_box_inset.sum_axes();
    let absolute_position_offset = Point { x: padding_box_inset.left, y: padding_box_inset.top };
    // Store the detailed grid info before the out-of-flow positioning pass so that the pass can
    // resolve the grid areas of out-of-flow boxes whose containing block is this grid
    let areas = name_resolver.populate_detailed_line_resolvers(&mut row_line_names, &mut column_line_names);
    tree.set_detailed_grid_info(
        node,
        DetailedGridInfo {
            rows: DetailedGridTracksInfo::from_grid_tracks_and_track_count(
                row_counts,
                rows,
                row_line_names,
                subgridded_axes.vertical,
            ),
            columns: DetailedGridTracksInfo::from_grid_tracks_and_track_count(
                column_counts,
                columns,
                column_line_names,
                subgridded_axes.horizontal,
            ),
            items: items.iter().map(DetailedGridItemsInfo::from_grid_item).collect(),
            areas,
        },
    );

    let oof_positioning_area =
        Some(OofPositioningArea { size: absolute_position_area, offset: absolute_position_offset });

    // If there are no in-flow items then return the container size and the overflow (no baseline)
    if items.is_empty() {
        #[cfg(feature = "content_size")]
        let mut output = {
            let client_width =
                (container_border_box.width - border.horizontal_axis_sum() - scrollbar_gutter.x).max(0.0);
            let overflow_rect = if is_scroll_container {
                item_overflow_rect.union(Rect {
                    left: if direction.is_rtl() { (client_width - padding.left).min(0.0) } else { 0.0 },
                    right: if direction.is_rtl() { client_width } else { padding.right },
                    top: 0.0,
                    bottom: padding.bottom,
                })
            } else {
                item_overflow_rect
                    .union(Rect { right: if direction.is_rtl() { client_width } else { 0.0 }, ..Rect::ZERO })
            };
            LayoutOutput::from_sizes(
                container_border_box,
                finalize_scrollable_overflow(
                    overflow_rect,
                    container_border_box
                        - border.sum_axes()
                        - Size { width: scrollbar_gutter.x, height: scrollbar_gutter.y },
                    Point { x: direction.is_rtl(), y: false },
                    is_scroll_container,
                ),
            )
        };
        #[cfg(not(feature = "content_size"))]
        let mut output = LayoutOutput::from_outer_size(container_border_box);
        output.oof_candidates = oof_candidates;
        output.oof_positioning_area = oof_positioning_area;
        return output;
    }

    // Determine the grid container baseline(s) (currently we only compute the first baseline)
    // Layout containment suppresses the box's baseline for baseline-alignment purposes
    let grid_container_baseline: Option<f32> = if contain.suppresses_baseline() {
        None
    } else {
        // Get the row index of the first row containing items
        let first_row = items.iter().map(|item| item.row_indexes.start).min().unwrap();

        // Check if any items in *this row* participate in baseline alignment
        // (items with an auto block-axis margin do not participate: https://www.w3.org/TR/css-align-3/#baseline-align-self)
        let mut first_row_items = items.iter().filter(|item| item.row_indexes.start == first_row);
        let first_item = first_row_items.next().unwrap();
        let item = if first_item.participates_in_baseline_alignment() {
            first_item
        } else {
            first_row_items.find(|item| item.participates_in_baseline_alignment()).unwrap_or(first_item)
        };

        Some(item.y_position + item.baseline.unwrap_or(item.height))
    };

    // A scroll container's own padding at the end of the content is part of its scrollable
    // overflow region, so it is included in the in-flow overflow rect. Boxes that are not
    // scroll containers do not extend their overflow region by their own padding.
    #[cfg(feature = "content_size")]
    let scrollable_overflow_rect = {
        let client_width = (container_border_box.width - border.horizontal_axis_sum() - scrollbar_gutter.x).max(0.0);
        let overflow_rect = if is_scroll_container {
            item_overflow_rect.union(Rect {
                left: if direction.is_rtl() { (client_width - padding.left).min(0.0) } else { 0.0 },
                right: if direction.is_rtl() { client_width } else { padding.right },
                top: 0.0,
                bottom: padding.bottom,
            })
        } else {
            item_overflow_rect.union(Rect { right: if direction.is_rtl() { client_width } else { 0.0 }, ..Rect::ZERO })
        };
        finalize_scrollable_overflow(
            overflow_rect,
            container_border_box - border.sum_axes() - Size { width: scrollbar_gutter.x, height: scrollbar_gutter.y },
            Point { x: direction.is_rtl(), y: false },
            is_scroll_container,
        )
    };
    #[cfg(not(feature = "content_size"))]
    let scrollable_overflow_rect = crate::tree::ScrollableOverflow::ZERO;

    let mut output = LayoutOutput::from_sizes_and_baselines(
        container_border_box,
        scrollable_overflow_rect,
        Baselines::from_first(grid_container_baseline),
    );
    output.oof_candidates = oof_candidates;
    output.oof_positioning_area = oof_positioning_area;
    output
}

/// Resolve the static-position rectangle (the grid area determined by the grid-placement
/// properties) for an out-of-flow child of a positioned grid container.
///
/// Content alignment (align-content/justify-content) may distribute free space before, between,
/// or after tracks. Grid lines used by absolutely positioned items resolve to the edges of the
/// tracks adjacent to the line rather than to the raw gutter offset:
///   - As a start edge, a line resolves to the start of the track that follows it
///   - As an end edge, a line resolves to the end of the track that precedes it
#[allow(clippy::too_many_arguments)]
fn resolve_static_position_grid_area<S: CheapCloneStr>(
    child_style: &impl GridItemStyle<CustomIdent = S>,
    name_resolver: &NamedLineResolver<S>,
    final_row_counts: TrackCounts,
    final_col_counts: TrackCounts,
    rows: &[GridTrack],
    columns: &[GridTrack],
    direction: Direction,
    border: Rect<f32>,
    scrollbar_gutter: Point<f32>,
    container_border_box: Size<f32>,
) -> Rect<f32> {
    // Convert grid-col-{start/end} into Option's of indexes into the columns vector
    // The Option is None if the style property is Auto and an unresolvable Span
    let maybe_col_indexes = name_resolver
        .resolve_column_names(&child_style.grid_column())
        .into_origin_zero(final_col_counts.explicit)
        .resolve_absolutely_positioned_grid_tracks()
        .map(|maybe_grid_line| {
            maybe_grid_line.and_then(|line: OriginZeroLine| line.try_into_track_vec_index(final_col_counts))
        });
    // Convert grid-row-{start/end} into Option's of indexes into the row vector
    // The Option is None if the style property is Auto and an unresolvable Span
    let maybe_row_indexes = name_resolver
        .resolve_row_names(&child_style.grid_row())
        .into_origin_zero(final_row_counts.explicit)
        .resolve_absolutely_positioned_grid_tracks()
        .map(|maybe_grid_line| {
            maybe_grid_line.and_then(|line: OriginZeroLine| line.try_into_track_vec_index(final_row_counts))
        });

    /// Resolve a grid line (by track vector index) used as a start edge to a position
    fn line_as_start_edge(tracks: &[GridTrack], index: usize) -> f32 {
        tracks.get(index + 1).unwrap_or(&tracks[index]).offset
    }
    /// Resolve a grid line (by track vector index) used as an end edge to a position
    fn line_as_end_edge(tracks: &[GridTrack], index: usize) -> f32 {
        if index == 0 { tracks.get(1).unwrap_or(&tracks[0]).offset } else { tracks[index].offset }
    }
    // In RTL, tracks remain in logical order but physical offsets are assigned
    // right-to-left: a line used as an inline-start edge resolves to the physical
    // *right* edge of the track that follows it (its gutter's offset), and a line
    // used as an inline-end edge resolves to the physical *left* edge (offset) of
    // the track that precedes it.
    /// Resolve a grid line used as an inline-start edge to a physical right x-position (RTL)
    fn rtl_line_as_start_edge(tracks: &[GridTrack], index: usize) -> f32 {
        if tracks.len() > index + 1 {
            // The gutter's offset is the physical right edge of the track that follows the line
            tracks[index].offset
        } else if index == 0 {
            tracks[0].offset
        } else {
            // No track follows the line: resolve to the line itself, which is the physical
            // left edge of the track that precedes it (the trailing gutter is assigned its
            // offset before any alignment offset is applied, so it cannot be used here)
            tracks[index - 1].offset
        }
    }
    /// Resolve a grid line used as an inline-end edge to a physical left x-position (RTL)
    fn rtl_line_as_end_edge(tracks: &[GridTrack], index: usize) -> f32 {
        if index == 0 { tracks[0].offset } else { tracks[index - 1].offset }
    }

    // In RTL the item's physical left edge derives from its logical end line and its
    // physical right edge from its logical start line.
    let (grid_area_left, grid_area_right) = if direction.is_rtl() {
        (
            maybe_col_indexes
                .end
                .map(|index| rtl_line_as_end_edge(columns, index))
                .unwrap_or(border.left + scrollbar_gutter.x),
            maybe_col_indexes
                .start
                .map(|index| rtl_line_as_start_edge(columns, index))
                .unwrap_or(container_border_box.width - border.right),
        )
    } else {
        (
            maybe_col_indexes.start.map(|index| line_as_start_edge(columns, index)).unwrap_or(border.left),
            maybe_col_indexes
                .end
                .map(|index| line_as_end_edge(columns, index))
                .unwrap_or(container_border_box.width - border.right - scrollbar_gutter.x),
        )
    };

    Rect {
        top: maybe_row_indexes.start.map(|index| line_as_start_edge(rows, index)).unwrap_or(border.top),
        bottom: maybe_row_indexes
            .end
            .map(|index| line_as_end_edge(rows, index))
            .unwrap_or(container_border_box.height - border.bottom - scrollbar_gutter.y),
        left: grid_area_left,
        right: grid_area_right,
    }
}

/// Information from the computation of grid
#[derive(Debug, Clone, PartialEq)]
pub struct DetailedGridInfo<S: CheapCloneStr = DefaultCheapStr> {
    /// <https://drafts.csswg.org/css-grid-1/#grid-row>
    pub rows: DetailedGridTracksInfo<S>,
    /// <https://drafts.csswg.org/css-grid-1/#grid-column>
    pub columns: DetailedGridTracksInfo<S>,
    /// <https://drafts.csswg.org/css-grid-1/#grid-items>
    pub items: Vec<DetailedGridItemsInfo>,
    /// Grid area edge lookup used to resolve the grid placements of absolutely positioned children
    areas: GridAreasMap<S>,
}

impl<S: CheapCloneStr> DetailedGridTracksInfo<S> {
    /// Resolve an absolute placement in this axis to physical start and end coordinates
    fn resolve_absolute_grid_axis(
        &self,
        placement: Line<GridPlacement<S>>,
        areas: &GridAreasMap<S>,
        axis: GridAreaAxis,
        padding_start: f32,
        padding_end: f32,
        is_reversed: bool,
    ) -> Line<f32> {
        let track_counts = TrackCounts {
            negative_implicit: self.negative_implicit_tracks,
            explicit: self.explicit_tracks,
            positive_implicit: self.positive_implicit_tracks,
        };
        let min_line = -(track_counts.negative_implicit as i16);
        let max_line = (track_counts.explicit + track_counts.positive_implicit) as i16;
        // Resolve the placement to a pair of (sorted) lines first, and only then treat lines
        // that fall outside the grid as `auto`. A placement whose lines end up swapped (e.g.
        // `grid-column: 3 / 1`, or a non-existent named line which resolves past the end of the
        // explicit grid) is normalized before the out-of-grid check, so e.g. `foo / 3` on a
        // 2-column grid resolves to the area between line 3 and the end padding edge.
        let placement = self
            .line_names
            .resolve_line_names(&placement, areas, axis, self.explicit_tracks)
            .into_origin_zero(self.explicit_tracks)
            .resolve_absolutely_positioned_grid_tracks()
            .map(|line| line.filter(|line| line.0 >= min_line && line.0 <= max_line))
            .map(|line| line.and_then(|line| line.try_into_track_vec_index(track_counts).map(|index| index / 2)));
        let start_position = placement
            .start
            .and_then(|line| {
                (line < self.positions.len())
                    .then(|| self.absolute_track_edge(line, true, is_reversed))
                    .or_else(|| self.positions.last().map(|track| if is_reversed { track.start } else { track.end }))
                    .or(self.empty_axis_line)
            })
            .unwrap_or(if is_reversed { padding_end } else { padding_start });
        let end_position = placement
            .end
            .and_then(|line| {
                line.checked_sub(1)
                    .filter(|&line| line < self.positions.len())
                    .map(|line| self.absolute_track_edge(line, false, is_reversed))
                    .or_else(|| self.positions.first().map(|track| if is_reversed { track.end } else { track.start }))
                    .or(self.empty_axis_line)
            })
            .unwrap_or(if is_reversed { padding_start } else { padding_end });

        // An area whose lines all fall within a collapsed run is zero-sized and anchored at its
        // logical start edge (as in Chrome; Gecko anchors it before the shared gutter instead).
        if is_reversed {
            Line { start: f32_min(start_position, end_position), end: start_position }
        } else {
            Line { start: start_position, end: f32_max(start_position, end_position) }
        }
    }

    /// Resolve a track edge, excluding gutters that overlap across a collapsed track run.
    fn absolute_track_edge(&self, index: usize, is_start: bool, is_reversed: bool) -> f32 {
        let range_index = self.collapsed_tracks.partition_point(|range| range.end <= index);
        let range = self.collapsed_tracks.get(range_index).filter(|range| range.contains(&index));
        let track = range
            .and_then(|range| {
                let adjacent = if is_start { Some(range.end) } else { range.start.checked_sub(1) };
                adjacent.and_then(|index| self.positions.get(index))
            })
            .unwrap_or(&self.positions[index]);
        // Collapsed gutters overlap: a start edge follows the shared gutter, while an end
        // edge precedes it.
        if is_start != is_reversed { track.start } else { track.end }
    }
}

impl<S: CheapCloneStr> DetailedGridInfo<S> {
    /// Write the used row track sizes and line names to the passed writer in the resolved value
    /// format of the `grid-template-rows` property
    /// (see <https://www.w3.org/TR/css-grid-1/#resolved-track-list>)
    /// Track sizes are divided by `zoom` (the container's effective CSS `zoom`, or `1.0`) to give unzoomed px.
    pub fn write_grid_template_rows(&self, out: &mut impl core::fmt::Write, zoom: f32) -> core::fmt::Result {
        self.rows.write_track_list(out, zoom)
    }

    /// Write the used column track sizes and line names to the passed writer in the resolved value
    /// format of the `grid-template-columns` property
    /// (see <https://www.w3.org/TR/css-grid-1/#resolved-track-list>)
    /// Track sizes are divided by `zoom` (the container's effective CSS `zoom`, or `1.0`) to give unzoomed px.
    pub fn write_grid_template_columns(&self, out: &mut impl core::fmt::Write, zoom: f32) -> core::fmt::Result {
        self.columns.write_track_list(out, zoom)
    }

    /// Serialize the used row track sizes and line names in the resolved value format of the
    /// `grid-template-rows` property (see <https://www.w3.org/TR/css-grid-1/#resolved-track-list>)
    /// Track sizes are divided by `zoom` (the container's effective CSS `zoom`, or `1.0`) to give unzoomed px.
    pub fn grid_template_rows(&self, zoom: f32) -> String {
        self.rows.to_track_list_string(zoom)
    }

    /// Serialize the used column track sizes and line names in the resolved value format of the
    /// `grid-template-columns` property (see <https://www.w3.org/TR/css-grid-1/#resolved-track-list>)
    /// Track sizes are divided by `zoom` (the container's effective CSS `zoom`, or `1.0`) to give unzoomed px.
    pub fn grid_template_columns(&self, zoom: f32) -> String {
        self.columns.to_track_list_string(zoom)
    }

    /// Resolve the physical grid area for an absolutely positioned box from its grid placement.
    /// The padding box and returned area use coordinates relative to the grid container's border box.
    pub fn resolve_absolute_grid_area(
        &self,
        grid_row: Line<GridPlacement<S>>,
        grid_column: Line<GridPlacement<S>>,
        direction: Direction,
        padding_box: Rect<f32>,
    ) -> Rect<f32> {
        let columns = self.columns.resolve_absolute_grid_axis(
            grid_column,
            &self.areas,
            GridAreaAxis::Column,
            padding_box.left,
            padding_box.right,
            direction.is_rtl(),
        );
        let rows = self.rows.resolve_absolute_grid_axis(
            grid_row,
            &self.areas,
            GridAreaAxis::Row,
            padding_box.top,
            padding_box.bottom,
            false,
        );
        Rect { left: columns.start, right: columns.end, top: rows.start, bottom: rows.end }
    }

    /// Compute the location and size of the grid area occupied by the item at `item_index` (an
    /// index into [`DetailedGridInfo::items`]), relative to the grid container's border box.
    ///
    /// The edges resolve to the edges of the tracks bounding the item's grid area (a start line
    /// resolves to the start of the track that follows it and an end line to the end of the track
    /// that precedes it), so the area excludes any gutter or content-alignment spacing around it.
    ///
    /// Returns `None` if `item_index` is out of bounds.
    pub fn item_grid_area(&self, item_index: usize) -> Option<(Point<f32>, Size<f32>)> {
        let item = self.items.get(item_index)?;
        let start_col = self.columns.positions[item.column_start as usize - 1];
        let end_col = self.columns.positions[item.column_end as usize - 2];
        let left = f32_min(start_col.start, end_col.start);
        let right = f32_max(start_col.end, end_col.end);
        let top = self.rows.positions[item.row_start as usize - 1].start;
        let bottom = self.rows.positions[item.row_end as usize - 2].end;
        Some((Point { x: left, y: top }, Size { width: right - left, height: bottom - top }))
    }
}

/// Information from the computation of grids tracks
#[derive(Debug, Clone, PartialEq)]
pub struct DetailedGridTracksInfo<S: CheapCloneStr = DefaultCheapStr> {
    /// Number of leading implicit grid tracks
    pub negative_implicit_tracks: u16,
    /// Number of explicit grid tracks
    pub explicit_tracks: u16,
    /// Number of trailing implicit grid tracks
    pub positive_implicit_tracks: u16,

    /// The start and end position of each track relative to the grid container's border box.
    /// These positions account for the container's border and padding, the `gap` property,
    /// content alignment (`align-content`/`justify-content`), and collapsed tracks.
    pub positions: Vec<Line<f32>>,

    /// Sorted, disjoint ranges of collapsed `auto-fit` tracks (indices into `positions`), whose
    /// adjacent gutters overlap when resolving absolute grid-area edges. Empty (and never
    /// allocated) unless a track collapsed.
    pub collapsed_tracks: Vec<Range<usize>>,

    /// The position of the axis' single grid line relative to the grid container's border box
    /// when the axis has no tracks (an empty grid still contains one grid line in each axis,
    /// positioned by content alignment). `None` when the axis has tracks.
    pub empty_axis_line: Option<f32>,

    /// The names of each *explicit* grid line. Stored line `i` (0-indexed) bounds the start of
    /// explicit track `i`; use [`DetailedGridTracksInfo::names_for_line`] or
    /// [`DetailedGridTracksInfo::iter_line_names`] for indices relative to the full grid
    /// (including implicit tracks). Empty if the grid has no named lines.
    pub line_names: GridLineNames<S>,

    /// Whether the tracks in this axis are adopted from the parent grid.
    /// See <https://www.w3.org/TR/css-grid-2/#subgrids>
    pub is_subgrid: bool,
}

impl<S: CheapCloneStr> DetailedGridTracksInfo<S> {
    /// Get the start and end position of each track relative to the grid container's border box,
    /// along with the index ranges of any runs of collapsed `auto-fit` tracks
    fn positions_from_grid_track_layout(grid_tracks: &[GridTrack]) -> (Vec<Line<f32>>, Vec<Range<usize>>) {
        let mut positions = Vec::with_capacity(grid_tracks.len() / 2);
        let mut collapsed_tracks: Vec<Range<usize>> = Vec::new();
        for track in grid_tracks.iter().filter(|track| track.kind == GridTrackKind::Track) {
            if track.is_collapsed {
                let index = positions.len();
                match collapsed_tracks.last_mut() {
                    Some(range) if range.end == index => range.end += 1,
                    _ => collapsed_tracks.push(index..index + 1),
                }
            }
            positions.push(Line { start: track.offset, end: track.offset + track.base_size });
        }
        (positions, collapsed_tracks)
    }

    /// Construct DetailedGridTracksInfo from TrackCounts and GridTracks
    fn from_grid_tracks_and_track_count(
        track_count: TrackCounts,
        grid_tracks: Vec<GridTrack>,
        line_names: GridLineNames<S>,
        is_subgrid: bool,
    ) -> Self {
        let (positions, collapsed_tracks) = DetailedGridTracksInfo::<S>::positions_from_grid_track_layout(&grid_tracks);
        // An axis with no tracks consists of a single gutter whose offset is where the axis'
        // single grid line was positioned by content alignment
        let empty_axis_line = if positions.is_empty() { grid_tracks.first().map(|track| track.offset) } else { None };
        DetailedGridTracksInfo {
            negative_implicit_tracks: track_count.negative_implicit,
            explicit_tracks: track_count.explicit,
            positive_implicit_tracks: track_count.positive_implicit,
            positions,
            collapsed_tracks,
            empty_axis_line,
            line_names,
            is_subgrid,
        }
    }

    /// The names of the grid line with the passed 0-indexed line index, where line `i` bounds
    /// the start of track `i` of the full grid (including implicit tracks).
    /// Returns an empty slice if the line has no names or the index is out of range.
    pub fn names_for_line(&self, line_index: usize) -> &[S] {
        match line_index.checked_sub(self.negative_implicit_tracks as usize) {
            Some(stored_index) => self.line_names.line(stored_index),
            None => &[],
        }
    }

    /// Iterate over the name group (`&[S]`) of each grid line of the full grid (including
    /// implicit tracks) in line order, yielding empty groups for unnamed (implicit) lines.
    /// Yields nothing if the grid has no named lines.
    pub fn iter_line_names(&self) -> GridLineNamesIter<'_, S> {
        if self.line_names.is_empty() {
            return self.line_names.iter();
        }
        let total_line_count = self.positions.len() + 1;
        let leading_empty = self.negative_implicit_tracks as usize;
        let trailing_empty = total_line_count.saturating_sub(leading_empty + self.line_names.line_count());
        self.line_names.iter_padded(leading_empty, trailing_empty)
    }

    /// Write the used track sizes and line names of this axis to the passed writer in the
    /// resolved value format of the `grid-template-rows`/`grid-template-columns` properties
    /// (see <https://www.w3.org/TR/css-grid-1/#resolved-track-list>)
    /// Track sizes are divided by `zoom` (the container's effective CSS `zoom`, or `1.0`) to give unzoomed px.
    pub fn write_track_list(&self, out: &mut impl core::fmt::Write, zoom: f32) -> core::fmt::Result {
        /// Write a bracketed line name group (e.g. `[foo bar]`)
        fn write_line_names<S: CheapCloneStr>(out: &mut impl core::fmt::Write, names: &[S]) -> core::fmt::Result {
            out.write_char('[')?;
            for (i, name) in names.iter().enumerate() {
                if i != 0 {
                    out.write_char(' ')?;
                }
                out.write_str(name.as_ref())?;
            }
            out.write_char(']')
        }

        // The resolved value of a subgridded axis is the `subgrid` keyword followed by the names of each of its lines
        // (see <https://www.w3.org/TR/css-grid-2/#resolved-track-list-subgrid>)
        if self.is_subgrid {
            out.write_str("subgrid")?;
            for line_index in 0..=self.positions.len() {
                out.write_char(' ')?;
                write_line_names(out, self.names_for_line(line_index))?;
            }
            return Ok(());
        }

        if self.positions.is_empty() {
            return out.write_str("none");
        }

        let mut needs_space = false;
        for (track_index, position) in self.positions.iter().enumerate() {
            let names = self.names_for_line(track_index);
            if !names.is_empty() {
                if needs_space {
                    out.write_char(' ')?;
                }
                write_line_names(out, names)?;
                needs_space = true;
            }
            if needs_space {
                out.write_char(' ')?;
            }
            write!(out, "{}px", (position.end - position.start) / zoom)?;
            needs_space = true;
        }
        let trailing_names = self.names_for_line(self.positions.len());
        if !trailing_names.is_empty() {
            out.write_char(' ')?;
            write_line_names(out, trailing_names)?;
        }
        Ok(())
    }

    /// Serialize the used track sizes and line names of this axis in the resolved value format of
    /// the `grid-template-rows`/`grid-template-columns` properties
    /// (see <https://www.w3.org/TR/css-grid-1/#resolved-track-list>)
    /// Track sizes are divided by `zoom` (the container's effective CSS `zoom`, or `1.0`) to give unzoomed px.
    pub fn to_track_list_string(&self, zoom: f32) -> String {
        let mut out = String::new();
        self.write_track_list(&mut out, zoom).expect("writing to a String cannot fail");
        out
    }
}

/// Grid area information from the placement algorithm
///
/// The values is 1-indexed grid line numbers bounding the area.
/// This matches the Chrome and Firefox's format as of 2nd Jan 2024.
#[derive(Debug, Clone, PartialEq)]
pub struct DetailedGridItemsInfo {
    /// row-start with 1-indexed grid line numbers
    pub row_start: u16,
    /// row-end with 1-indexed grid line numbers
    pub row_end: u16,
    /// column-start with 1-indexed grid line numbers
    pub column_start: u16,
    /// column-end with 1-indexed grid line numbers
    pub column_end: u16,
}

/// Grid area information from the placement algorithm
impl DetailedGridItemsInfo {
    /// Construct from GridItems
    #[inline(always)]
    fn from_grid_item(grid_item: &GridItem) -> Self {
        /// Conversion from the indexes of Vec<GridTrack> into 1-indexed grid line numbers. See [`GridItem::row_indexes`] or [`GridItem::column_indexes`]
        #[inline(always)]
        fn to_one_indexed_grid_line(grid_track_index: u16) -> u16 {
            grid_track_index / 2 + 1
        }

        DetailedGridItemsInfo {
            row_start: to_one_indexed_grid_line(grid_item.row_indexes.start),
            row_end: to_one_indexed_grid_line(grid_item.row_indexes.end),
            column_start: to_one_indexed_grid_line(grid_item.column_indexes.start),
            column_end: to_one_indexed_grid_line(grid_item.column_indexes.end),
        }
    }
}
