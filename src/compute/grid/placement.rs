//! Implements resolving the explicit grid, placing items in the grid and resolving the implicit grid.
//! <https://www.w3.org/TR/css-grid-1/#placement>
use super::explicit_grid::{AutoRepeatStrategy, compute_explicit_grid_size_in_axis, initialize_grid_tracks};
use super::implicit_grid::compute_grid_size_estimate;
use super::subgrid::{SubgridAttachment, SubgridItem, automatic_subgrid_span, subgridded_axes};
use super::track_sizing::{determine_if_item_crosses_flexible_or_intrinsic_tracks, resolve_item_track_indexes};
use super::types::{CellOccupancyMatrix, CellOccupancyState, GridItem, NamedLineResolver, PlacedGrid};
use super::{GridContainerConstants, MAX_GRID_TRACKS, MAX_OZ_LINE, MIN_OZ_LINE, OriginZeroLine};
use crate::geometry::{AbsoluteAxis, InBothAbsAxis, Line, Size};
use crate::style::{GridAutoFlow, OriginZeroGridPlacement};
use crate::tree::{LayoutPartialTreeExt, NodeId};
use crate::util::MaybeMath;
use crate::util::sys::{GridTrackVec, Vec};
use crate::{BoxGenerationMode, CoreStyle, GridContainerStyle, GridItemStyle, LayoutGridContainer};

#[inline]
/// Advances the cursor by one track.
fn advance_position(position: OriginZeroLine) -> OriginZeroLine {
    OriginZeroLine(position.0.saturating_add(1))
}

#[inline]
/// Resolves an indefinite span starting at `position`.
fn resolve_indefinite_grid_span(position: OriginZeroLine, span: u16) -> Line<OriginZeroLine> {
    let position = position.0 as i32;
    let span = span as i32;
    let line = |value: i32| OriginZeroLine(value.clamp(i16::MIN as i32, i16::MAX as i32) as i16);
    Line { start: line(position), end: line(position + span) }
}

/// A grid item's `grid-row`/`grid-column` styles with named lines resolved, in origin-zero coordinates
pub(super) type ItemPlacement = InBothAbsAxis<Line<OriginZeroGridPlacement>>;

/// 8.5. Grid Item Placement Algorithm
/// Place items into the grid, generating new rows/column into the implicit grid as required
///
/// `items` and `placements` are parallel slices in document order: `placements[i]` holds the `grid-row`/`grid-column`
/// styles of `items[i]`, with named lines already resolved. The placement passes run over these (small) values rather
/// than re-reading the children's styles.
///
/// `adopted_track_counts` is the number of tracks in each subgridded axis. Those axes have no implicit tracks, so the
/// `placements` in them must already be clamped, and auto-placed items that don't fit go in the last track.
///
/// [Specification](https://www.w3.org/TR/css-grid-2/#auto-placement-algo)
pub(super) fn place_grid_items(
    cell_occupancy_matrix: &mut CellOccupancyMatrix,
    items: &mut [GridItem],
    placements: &[ItemPlacement],
    grid_auto_flow: GridAutoFlow,
    adopted_track_counts: InBothAbsAxis<Option<u16>>,
) {
    debug_assert_eq!(items.len(), placements.len());
    let primary_axis = grid_auto_flow.primary_axis();
    let secondary_axis = primary_axis.other_axis();

    // 1. Place children with definite positions
    for (item, &placement) in items.iter_mut().zip(placements.iter()) {
        if !(placement.horizontal.is_definite() && placement.vertical.is_definite()) {
            continue;
        }
        #[cfg(test)]
        println!("Definite Item {}\n==============", item.source_order);

        let (row_span, col_span) = place_definite_grid_item(placement, primary_axis);
        record_grid_placement(
            cell_occupancy_matrix,
            item,
            primary_axis,
            row_span,
            col_span,
            CellOccupancyState::DefinitelyPlaced,
            adopted_track_counts,
        );
    }

    // 2. Place remaining children with definite secondary axis positions
    for (item, &placement) in items.iter_mut().zip(placements.iter()) {
        if !placement.get(secondary_axis).is_definite() || placement.get(primary_axis).is_definite() {
            continue;
        }
        #[cfg(test)]
        println!("Definite Secondary Item {}\n==============", item.source_order);

        let (primary_span, secondary_span) =
            place_definite_secondary_axis_item(&*cell_occupancy_matrix, placement, grid_auto_flow);

        record_grid_placement(
            cell_occupancy_matrix,
            item,
            primary_axis,
            primary_span,
            secondary_span,
            CellOccupancyState::AutoPlaced,
            adopted_track_counts,
        );
    }

    // 3. Determine the number of columns in the implicit grid
    // By the time we get to this point in the execution, this is actually already accounted for:
    //
    // 3.1 Start with the columns from the explicit grid
    //        => Handled by grid size estimate which is used to pre-size the GridOccupancyMatrix
    //
    // 3.2 Among all the items with a definite column position (explicitly positioned items, items positioned in the previous step,
    //     and items not yet positioned but with a definite column) add columns to the beginning and end of the implicit grid as necessary
    //     to accommodate those items.
    //        => Handled by expand_to_fit_range which expands the GridOccupancyMatrix as necessary
    //            -> Called by mark_area_as
    //            -> Called by record_grid_placement
    //
    // 3.3 If the largest column span among all the items without a definite column position is larger than the width of
    //     the implicit grid, add columns to the end of the implicit grid to accommodate that column span.
    //        => Handled by grid size estimate which is used to pre-size the GridOccupancyMatrix

    // 4. Position the remaining grid items
    // (which either have definite position only in the secondary axis or indefinite positions in both axis)
    let primary_axis = grid_auto_flow.primary_axis();
    let secondary_axis = primary_axis.other_axis();
    let primary_axis_grid_start_line = cell_occupancy_matrix.track_counts(primary_axis).implicit_start_line();
    let secondary_axis_grid_start_line = cell_occupancy_matrix.track_counts(secondary_axis).implicit_start_line();
    let grid_start_position = (primary_axis_grid_start_line, secondary_axis_grid_start_line);
    let mut grid_position = grid_start_position;
    for (item, &placement) in items.iter_mut().zip(placements.iter()) {
        if placement.get(secondary_axis).is_definite() {
            continue;
        }
        #[cfg(test)]
        println!("\nAuto Item {}\n==============", item.source_order);

        // Compute placement
        let (primary_span, secondary_span) =
            place_indefinitely_positioned_item(&*cell_occupancy_matrix, placement, grid_auto_flow, grid_position);

        // Record item
        record_grid_placement(
            cell_occupancy_matrix,
            item,
            primary_axis,
            primary_span,
            secondary_span,
            CellOccupancyState::AutoPlaced,
            adopted_track_counts,
        );

        // If using the "dense" placement algorithm then reset the grid position back to grid_start_position ready for the next item
        // Otherwise set it to the position of the current item so that the next item it placed after it.
        grid_position = match grid_auto_flow.is_dense() {
            true => grid_start_position,
            false => (primary_span.end, secondary_span.start),
        };
    }
}

/// 8.5. Grid Item Placement Algorithm
/// Place a single definitely placed item into the grid
fn place_definite_grid_item(
    placement: ItemPlacement,
    primary_axis: AbsoluteAxis,
) -> (Line<OriginZeroLine>, Line<OriginZeroLine>) {
    // Resolve spans to tracks
    let primary_span = placement.get(primary_axis).resolve_definite_grid_lines();
    let secondary_span = placement.get(primary_axis.other_axis()).resolve_definite_grid_lines();

    (primary_span, secondary_span)
}

/// 8.5. Grid Item Placement Algorithm
/// Step 2. Place remaining children with definite secondary axis positions
fn place_definite_secondary_axis_item(
    cell_occupancy_matrix: &CellOccupancyMatrix,
    placement: ItemPlacement,
    auto_flow: GridAutoFlow,
) -> (Line<OriginZeroLine>, Line<OriginZeroLine>) {
    let primary_axis = auto_flow.primary_axis();
    let secondary_axis = primary_axis.other_axis();
    let primary_axis_grid_start_line = cell_occupancy_matrix.track_counts(primary_axis).implicit_start_line();

    let secondary_axis_placement = placement.get(secondary_axis).resolve_definite_grid_lines();
    let starting_position = match auto_flow.is_dense() {
        true => primary_axis_grid_start_line,
        false => cell_occupancy_matrix
            .auto_placement_cursor(primary_axis, secondary_axis_placement.start)
            .unwrap_or(primary_axis_grid_start_line),
    };
    let primary_axis_span = placement.get(primary_axis).indefinite_span();

    let mut position: OriginZeroLine = starting_position;
    loop {
        let primary_axis_placement = resolve_indefinite_grid_span(position, primary_axis_span);

        let collision = cell_occupancy_matrix.line_area_collision_jump(
            primary_axis,
            primary_axis_placement,
            secondary_axis_placement,
        );

        match collision {
            None => return (primary_axis_placement, secondary_axis_placement),
            Some(next_position) => position = next_position,
        }
    }
}

/// 8.5. Grid Item Placement Algorithm
/// Step 4. Position the remaining grid items.
fn place_indefinitely_positioned_item(
    cell_occupancy_matrix: &CellOccupancyMatrix,
    placement: ItemPlacement,
    auto_flow: GridAutoFlow,
    grid_position: (OriginZeroLine, OriginZeroLine),
) -> (Line<OriginZeroLine>, Line<OriginZeroLine>) {
    let primary_axis = auto_flow.primary_axis();
    let secondary_axis = primary_axis.other_axis();

    let primary_placement_style = placement.get(primary_axis);
    let secondary_placement_style = placement.get(secondary_axis);

    let secondary_span = secondary_placement_style.indefinite_span();
    let has_definite_primary_axis_position = primary_placement_style.is_definite();
    let primary_axis_grid_start_line = cell_occupancy_matrix.track_counts(primary_axis).implicit_start_line();
    let primary_axis_grid_end_line = cell_occupancy_matrix.track_counts(primary_axis).implicit_end_line();
    let secondary_axis_grid_start_line = cell_occupancy_matrix.track_counts(secondary_axis).implicit_start_line();

    let (mut primary_idx, mut secondary_idx) = grid_position;

    if has_definite_primary_axis_position {
        let primary_span = primary_placement_style.resolve_definite_grid_lines();

        // Compute secondary axis starting position for search
        secondary_idx = match auto_flow.is_dense() {
            // If auto-flow is dense then we always search from the first track
            true => secondary_axis_grid_start_line,
            false => {
                if primary_span.start < primary_idx {
                    advance_position(secondary_idx)
                } else {
                    secondary_idx
                }
            }
        };

        // Item has fixed primary axis position: so we simply increment the secondary axis position
        // until we find a space that the item fits in
        loop {
            let secondary_span = resolve_indefinite_grid_span(secondary_idx, secondary_span);

            // If area is occupied, jump the index past the collision and try again
            let collision =
                cell_occupancy_matrix.line_area_collision_jump(secondary_axis, secondary_span, primary_span);
            if let Some(next_position) = collision {
                secondary_idx = next_position;
                continue;
            }

            // Once we find a free space, return that position
            return (primary_span, secondary_span);
        }
    } else {
        let primary_span = primary_placement_style.indefinite_span();

        // Whether the item spans every track in the primary axis. Such an item can only be
        // placed at the primary axis grid start, in a stripe of entirely unoccupied tracks.
        let spans_all_primary_tracks = primary_span as usize >= cell_occupancy_matrix.track_counts(primary_axis).len();

        // Item does not have any fixed axis, so we search along the primary axis until we hit the end of the already
        // existent tracks, and then we reset the primary axis back to zero and increment the secondary axis index.
        // We continue in this vein until we find a space that the item fits in.
        loop {
            let primary_span = resolve_indefinite_grid_span(primary_idx, primary_span);
            let secondary_span = resolve_indefinite_grid_span(secondary_idx, secondary_span);

            // If the primary index is out of bounds, then increment the secondary index and reset the primary
            // index back to the start of the grid
            let primary_out_of_bounds = primary_span.end > primary_axis_grid_end_line;
            if primary_out_of_bounds {
                // If the span is out of bounds even at the search start position then it can never fit,
                // as searching only ever moves the span further away from the start of the grid. Bail out
                // and let `record_grid_placement` clamp the placement into the limited grid
                if primary_idx == primary_axis_grid_start_line {
                    return (primary_span, secondary_span);
                }
                secondary_idx = advance_position(secondary_idx);
                primary_idx = primary_axis_grid_start_line;
                continue;
            }

            // If the item spans every primary axis track, it fits if and only if all of the
            // secondary axis tracks it spans are entirely unoccupied. Jump the secondary index
            // past any non-empty tracks in the spanned stripe.
            if spans_all_primary_tracks {
                match cell_occupancy_matrix.occupied_track_jump(secondary_axis, secondary_span) {
                    Some(next_position) => {
                        secondary_idx = next_position;
                        primary_idx = primary_axis_grid_start_line;
                        continue;
                    }
                    None => return (primary_span, secondary_span),
                }
            }

            // If area is occupied, jump the primary index past the collision and try again
            let collision = cell_occupancy_matrix.line_area_collision_jump(primary_axis, primary_span, secondary_span);
            if let Some(next_position) = collision {
                primary_idx = next_position;
                continue;
            }

            // Once we find a free space that's in bounds, return that position
            return (primary_span, secondary_span);
        }
    }
}

/// Clamp a placement into the limited grid, preserving a span of at least 1 track.
/// Items placed outside of the limited grid are clamped into it.
///
/// See: <https://www.w3.org/TR/css-grid-1/#overlarge-grids>
fn clamp_span_to_limited_grid(span: Line<OriginZeroLine>) -> Line<OriginZeroLine> {
    let start = span.start.0.clamp(MIN_OZ_LINE, MAX_OZ_LINE - 1);
    let end = span.end.0.clamp(start + 1, MAX_OZ_LINE);
    Line { start: OriginZeroLine(start), end: OriginZeroLine(end) }
}

/// Record the grid item's placement in both the CellOccupancyMatrix and the item itself
/// once a definite placement has been determined
fn record_grid_placement(
    cell_occupancy_matrix: &mut CellOccupancyMatrix,
    item: &mut GridItem,
    primary_axis: AbsoluteAxis,
    primary_span: Line<OriginZeroLine>,
    secondary_span: Line<OriginZeroLine>,
    placement_type: CellOccupancyState,
    adopted_track_counts: InBothAbsAxis<Option<u16>>,
) {
    #[cfg(test)]
    println!("BEFORE placement:");
    #[cfg(test)]
    println!("{cell_occupancy_matrix:?}");

    // Clamp placements into the limited grid to prevent arithmetic overflow when growing the
    // implicit grid (https://www.w3.org/TR/css-grid-1/#overlarge-grids)
    let clamp_span = |span: Line<OriginZeroLine>, axis: AbsoluteAxis| match adopted_track_counts.get(axis) {
        Some(track_count) => span.clamp_to_adopted_tracks(track_count),
        None => clamp_span_to_limited_grid(span),
    };
    let primary_span = clamp_span(primary_span, primary_axis);
    let secondary_span = clamp_span(secondary_span, primary_axis.other_axis());

    // Mark area of grid as occupied
    cell_occupancy_matrix.mark_area_as(primary_axis, primary_span, secondary_span, placement_type);

    // Record placement on the item
    let (col_span, row_span) = match primary_axis {
        AbsoluteAxis::Horizontal => (primary_span, secondary_span),
        AbsoluteAxis::Vertical => (secondary_span, primary_span),
    };
    item.column = col_span;
    item.row = row_span;

    #[cfg(test)]
    println!("AFTER placement:");
    #[cfg(test)]
    println!("{cell_occupancy_matrix:?}");
    #[cfg(test)]
    println!("\n");
}

/// The number of `auto-fill`/`auto-fit` repetitions and the total number of tracks in the `grid-template-columns` and
/// `grid-template-rows` of a grid container
pub(super) fn compute_explicit_track_counts(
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
pub(super) fn place_grid<Tree: LayoutGridContainer>(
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

        let axes = if Tree::SUPPORTS_SUBGRID {
            subgridded_axes(&child_style)
        } else {
            InBothAbsAxis { horizontal: false, vertical: false }
        };

        let mut item =
            GridItem::new_with_style_and_order(child_node, child_style, align_items, justify_items, index as u32);

        if axes.horizontal || axes.vertical {
            let subgrid_style = tree.get_grid_container_style(child_node);
            if axes.horizontal {
                placement.horizontal =
                    automatic_subgrid_span(placement.horizontal, subgrid_style.grid_template_columns());
            }
            if axes.vertical {
                placement.vertical = automatic_subgrid_span(placement.vertical, subgrid_style.grid_template_rows());
            }
            item.stretch_subgridded_axes(axes);
            subgrids.push(SubgridItem { item_index: items.len(), axes, nest_index: 0 });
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

#[cfg(test)]
mod tests {
    use super::*;

    mod test_placement_algorithm {
        use crate::compute::grid::NamedLineResolver;
        use crate::compute::grid::OriginZeroLine;
        use crate::compute::grid::implicit_grid::compute_grid_size_estimate;
        use crate::compute::grid::types::{CellOccupancyMatrix, TrackCounts};
        use crate::compute::grid::util::test_helpers::{grid_items, resolve_named_lines};
        use crate::compute::grid::util::*;
        use crate::prelude::*;
        use crate::style::GridAutoFlow;

        use super::super::place_grid_items;

        type ExpectedPlacement = (i16, i16, i16, i16);

        fn placement_test_runner(
            explicit_col_count: u16,
            explicit_row_count: u16,
            children: Vec<(usize, Style, ExpectedPlacement)>,
            expected_col_counts: TrackCounts,
            expected_row_counts: TrackCounts,
            flow: GridAutoFlow,
        ) {
            // Setup test
            let mut name_resolver = NamedLineResolver::new(&Style::DEFAULT, 0, 0);
            name_resolver.set_explicit_column_count(explicit_col_count);
            name_resolver.set_explicit_row_count(explicit_row_count);
            let mut items = grid_items(children.iter().map(|(index, style, _)| (*index, style)));
            let placements = resolve_named_lines(
                children.iter().map(|(_, style, _)| style),
                &name_resolver,
                explicit_col_count,
                explicit_row_count,
            );
            let estimated_sizes = compute_grid_size_estimate(explicit_col_count, explicit_row_count, &placements);
            let mut cell_occupancy_matrix =
                CellOccupancyMatrix::with_track_counts(estimated_sizes.0, estimated_sizes.1);

            // Run placement algorithm
            place_grid_items(
                &mut cell_occupancy_matrix,
                &mut items,
                &placements,
                flow,
                crate::geometry::InBothAbsAxis { horizontal: None, vertical: None },
            );

            // Assert that each item has been placed in the right location (items are in the same order as children)
            assert_eq!(items.len(), children.len());
            for (idx, ((id, _style, expected_placement), item)) in children.iter().zip(items.iter()).enumerate() {
                assert_eq!(item.node, NodeId::from(*id));
                let actual_placement = (item.column.start, item.column.end, item.row.start, item.row.end);
                assert_eq!(actual_placement, (*expected_placement).into_oz(), "Item {idx} (0-indexed)");
            }

            // Assert that the correct number of implicit rows have been generated
            let actual_row_counts = *cell_occupancy_matrix.track_counts(crate::geometry::AbsoluteAxis::Vertical);
            assert_eq!(actual_row_counts, expected_row_counts, "row track counts");
            let actual_col_counts = *cell_occupancy_matrix.track_counts(crate::geometry::AbsoluteAxis::Horizontal);
            assert_eq!(actual_col_counts, expected_col_counts, "column track counts");
        }

        #[test]
        fn test_only_fixed_placement() {
            let flow = GridAutoFlow::Row;
            let explicit_col_count = 2;
            let explicit_row_count = 2;
            let children = {
                vec![
                    // node, style (grid coords), expected_placement (oz coords)
                    (1, (line(1), auto(), line(1), auto()).into_grid_child(), (0, 1, 0, 1)),
                    (2, (line(-4), auto(), line(-3), auto()).into_grid_child(), (-1, 0, 0, 1)),
                    (3, (line(-3), auto(), line(-4), auto()).into_grid_child(), (0, 1, -1, 0)),
                    (4, (line(3), span(2), line(5), auto()).into_grid_child(), (2, 4, 4, 5)),
                ]
            };
            let expected_cols = TrackCounts { negative_implicit: 1, explicit: 2, positive_implicit: 2 };
            let expected_rows = TrackCounts { negative_implicit: 1, explicit: 2, positive_implicit: 3 };
            placement_test_runner(explicit_col_count, explicit_row_count, children, expected_cols, expected_rows, flow);
        }

        #[test]
        fn test_placement_spanning_origin() {
            let flow = GridAutoFlow::Row;
            let explicit_col_count = 2;
            let explicit_row_count = 2;
            let children = {
                vec![
                    // node, style (grid coords), expected_placement (oz coords)
                    (1, (line(-1), line(-1), line(-1), line(-1)).into_grid_child(), (2, 3, 2, 3)),
                    (2, (line(-1), span(2), line(-1), span(2)).into_grid_child(), (2, 4, 2, 4)),
                    (3, (line(-4), line(-4), line(-4), line(-4)).into_grid_child(), (-1, 0, -1, 0)),
                    (4, (line(-4), span(2), line(-4), span(2)).into_grid_child(), (-1, 1, -1, 1)),
                ]
            };
            let expected_cols = TrackCounts { negative_implicit: 1, explicit: 2, positive_implicit: 2 };
            let expected_rows = TrackCounts { negative_implicit: 1, explicit: 2, positive_implicit: 2 };
            placement_test_runner(explicit_col_count, explicit_row_count, children, expected_cols, expected_rows, flow);
        }

        #[test]
        fn test_only_auto_placement_row_flow() {
            let flow = GridAutoFlow::Row;
            let explicit_col_count = 2;
            let explicit_row_count = 2;
            let children = {
                let auto_child = (auto(), auto(), auto(), auto()).into_grid_child();
                vec![
                    // output order, node, style (grid coords), expected_placement (oz coords)
                    (1, auto_child.clone(), (0, 1, 0, 1)),
                    (2, auto_child.clone(), (1, 2, 0, 1)),
                    (3, auto_child.clone(), (0, 1, 1, 2)),
                    (4, auto_child.clone(), (1, 2, 1, 2)),
                    (5, auto_child.clone(), (0, 1, 2, 3)),
                    (6, auto_child.clone(), (1, 2, 2, 3)),
                    (7, auto_child.clone(), (0, 1, 3, 4)),
                    (8, auto_child.clone(), (1, 2, 3, 4)),
                ]
            };
            let expected_cols = TrackCounts { negative_implicit: 0, explicit: 2, positive_implicit: 0 };
            let expected_rows = TrackCounts { negative_implicit: 0, explicit: 2, positive_implicit: 2 };
            placement_test_runner(explicit_col_count, explicit_row_count, children, expected_cols, expected_rows, flow);
        }

        #[test]
        fn test_only_auto_placement_column_flow() {
            let flow = GridAutoFlow::Column;
            let explicit_col_count = 2;
            let explicit_row_count = 2;
            let children = {
                let auto_child = (auto(), auto(), auto(), auto()).into_grid_child();
                vec![
                    // output order, node, style (grid coords), expected_placement (oz coords)
                    (1, auto_child.clone(), (0, 1, 0, 1)),
                    (2, auto_child.clone(), (0, 1, 1, 2)),
                    (3, auto_child.clone(), (1, 2, 0, 1)),
                    (4, auto_child.clone(), (1, 2, 1, 2)),
                    (5, auto_child.clone(), (2, 3, 0, 1)),
                    (6, auto_child.clone(), (2, 3, 1, 2)),
                    (7, auto_child.clone(), (3, 4, 0, 1)),
                    (8, auto_child.clone(), (3, 4, 1, 2)),
                ]
            };
            let expected_cols = TrackCounts { negative_implicit: 0, explicit: 2, positive_implicit: 2 };
            let expected_rows = TrackCounts { negative_implicit: 0, explicit: 2, positive_implicit: 0 };
            placement_test_runner(explicit_col_count, explicit_row_count, children, expected_cols, expected_rows, flow);
        }

        #[test]
        fn test_oversized_item() {
            let flow = GridAutoFlow::Row;
            let explicit_col_count = 2;
            let explicit_row_count = 2;
            let children = {
                vec![
                    // output order, node, style (grid coords), expected_placement (oz coords)
                    (1, (span(5), auto(), auto(), auto()).into_grid_child(), (0, 5, 0, 1)),
                ]
            };
            let expected_cols = TrackCounts { negative_implicit: 0, explicit: 2, positive_implicit: 3 };
            let expected_rows = TrackCounts { negative_implicit: 0, explicit: 2, positive_implicit: 0 };
            placement_test_runner(explicit_col_count, explicit_row_count, children, expected_cols, expected_rows, flow);
        }

        #[test]
        fn test_fixed_in_secondary_axis() {
            let flow = GridAutoFlow::Row;
            let explicit_col_count = 2;
            let explicit_row_count = 2;
            let children = {
                vec![
                    // output order, node, style (grid coords), expected_placement (oz coords)
                    (1, (span(2), auto(), line(1), auto()).into_grid_child(), (0, 2, 0, 1)),
                    (2, (auto(), auto(), line(2), auto()).into_grid_child(), (0, 1, 1, 2)),
                    (3, (auto(), auto(), line(1), auto()).into_grid_child(), (2, 3, 0, 1)),
                    (4, (auto(), auto(), line(4), auto()).into_grid_child(), (0, 1, 3, 4)),
                ]
            };
            let expected_cols = TrackCounts { negative_implicit: 0, explicit: 2, positive_implicit: 1 };
            let expected_rows = TrackCounts { negative_implicit: 0, explicit: 2, positive_implicit: 2 };
            placement_test_runner(explicit_col_count, explicit_row_count, children, expected_cols, expected_rows, flow);
        }

        #[test]
        fn test_definite_in_secondary_axis_with_fully_definite_negative() {
            let flow = GridAutoFlow::Row;
            let explicit_col_count = 2;
            let explicit_row_count = 2;
            let children = {
                vec![
                    // output order, node, style (grid coords), expected_placement (oz coords)
                    (2, (auto(), auto(), line(2), auto()).into_grid_child(), (0, 1, 1, 2)),
                    (1, (line(-4), auto(), line(2), auto()).into_grid_child(), (-1, 0, 1, 2)),
                    (3, (auto(), auto(), line(1), auto()).into_grid_child(), (-1, 0, 0, 1)),
                ]
            };
            let expected_cols = TrackCounts { negative_implicit: 1, explicit: 2, positive_implicit: 0 };
            let expected_rows = TrackCounts { negative_implicit: 0, explicit: 2, positive_implicit: 0 };
            placement_test_runner(explicit_col_count, explicit_row_count, children, expected_cols, expected_rows, flow);
        }

        #[test]
        fn test_dense_packing_algorithm() {
            let flow = GridAutoFlow::RowDense;
            let explicit_col_count = 4;
            let explicit_row_count = 4;
            let children = {
                vec![
                    // output order, node, style (grid coords), expected_placement (oz coords)
                    (1, (line(2), auto(), line(1), auto()).into_grid_child(), (1, 2, 0, 1)), // Definitely positioned in column 2
                    (2, (span(2), auto(), auto(), auto()).into_grid_child(), (2, 4, 0, 1)), // Spans 2 columns, so positioned after item 1
                    (3, (auto(), auto(), auto(), auto()).into_grid_child(), (0, 1, 0, 1)), // Spans 1 column, so should be positioned before item 1
                ]
            };
            let expected_cols = TrackCounts { negative_implicit: 0, explicit: 4, positive_implicit: 0 };
            let expected_rows = TrackCounts { negative_implicit: 0, explicit: 4, positive_implicit: 0 };
            placement_test_runner(explicit_col_count, explicit_row_count, children, expected_cols, expected_rows, flow);
        }

        #[test]
        fn test_sparse_packing_algorithm() {
            let flow = GridAutoFlow::Row;
            let explicit_col_count = 4;
            let explicit_row_count = 4;
            let children = {
                vec![
                    // output order, node, style (grid coords), expected_placement (oz coords)
                    (1, (auto(), span(3), auto(), auto()).into_grid_child(), (0, 3, 0, 1)), // Width 3
                    (2, (auto(), span(3), auto(), auto()).into_grid_child(), (0, 3, 1, 2)), // Width 3 (wraps to next row)
                    (3, (auto(), span(1), auto(), auto()).into_grid_child(), (3, 4, 1, 2)), // Width 1 (uses second row as we're already on it)
                ]
            };
            let expected_cols = TrackCounts { negative_implicit: 0, explicit: 4, positive_implicit: 0 };
            let expected_rows = TrackCounts { negative_implicit: 0, explicit: 4, positive_implicit: 0 };
            placement_test_runner(explicit_col_count, explicit_row_count, children, expected_cols, expected_rows, flow);
        }

        #[test]
        fn test_auto_placement_in_negative_tracks() {
            let flow = GridAutoFlow::RowDense;
            let explicit_col_count = 2;
            let explicit_row_count = 2;
            let children = {
                vec![
                    // output order, node, style (grid coords), expected_placement (oz coords)
                    (1, (line(-5), auto(), line(1), auto()).into_grid_child(), (-2, -1, 0, 1)), // Row 1. Definitely positioned in column -2
                    (2, (auto(), auto(), line(2), auto()).into_grid_child(), (-2, -1, 1, 2)), // Row 2. Auto positioned in column -2
                    (3, (auto(), auto(), auto(), auto()).into_grid_child(), (-1, 0, 0, 1)), // Row 1. Auto positioned in column -1
                ]
            };
            let expected_cols = TrackCounts { negative_implicit: 2, explicit: 2, positive_implicit: 0 };
            let expected_rows = TrackCounts { negative_implicit: 0, explicit: 2, positive_implicit: 0 };
            placement_test_runner(explicit_col_count, explicit_row_count, children, expected_cols, expected_rows, flow);
        }

        #[test]
        fn test_overlarge_placement_is_clamped() {
            let explicit_col_count = 9_000;
            let explicit_row_count = 0;
            let style = (line(-19_005), auto(), auto(), auto()).into_grid_child();
            let children = [(0usize, style)];
            let mut name_resolver = NamedLineResolver::new(&Style::DEFAULT, 0, 0);
            name_resolver.set_explicit_column_count(explicit_col_count);
            name_resolver.set_explicit_row_count(explicit_row_count);
            let mut items = grid_items(children.iter().map(|(index, style)| (*index, style)));
            let placements = resolve_named_lines(
                children.iter().map(|(_, style)| style),
                &name_resolver,
                explicit_col_count,
                explicit_row_count,
            );
            let estimated_sizes = compute_grid_size_estimate(explicit_col_count, explicit_row_count, &placements);
            let mut cell_occupancy_matrix =
                CellOccupancyMatrix::with_track_counts(estimated_sizes.0, estimated_sizes.1);
            place_grid_items(
                &mut cell_occupancy_matrix,
                &mut items,
                &placements,
                GridAutoFlow::Row,
                crate::geometry::InBothAbsAxis { horizontal: None, vertical: None },
            );
            assert_eq!(items[0].column, Line { start: OriginZeroLine(-10_000), end: OriginZeroLine(-9_999) });
        }
    }

    #[test]
    fn auto_placement_cursor_saturates_at_integer_bounds() {
        assert_eq!(advance_position(OriginZeroLine(i16::MAX)), OriginZeroLine(i16::MAX));
    }

    #[test]
    fn placements_are_clamped_to_adopted_tracks() {
        use crate::style::GenericGridPlacement::{Auto, Line as At, Span};
        let oz = OriginZeroLine;
        for (placement, expected) in [
            (Line { start: At(oz(1)), end: Auto }, Line { start: At(oz(1)), end: At(oz(2)) }),
            (Line { start: At(oz(1)), end: Span(9) }, Line { start: At(oz(1)), end: At(oz(3)) }),
            (Line { start: At(oz(7)), end: At(oz(9)) }, Line { start: At(oz(2)), end: At(oz(3)) }),
            (Line { start: At(oz(-5)), end: At(oz(-2)) }, Line { start: At(oz(0)), end: At(oz(1)) }),
            (Line { start: At(oz(-5)), end: At(oz(9)) }, Line { start: At(oz(0)), end: At(oz(3)) }),
            (Line { start: Span(9), end: Auto }, Line { start: Span(3), end: Auto }),
            (Line { start: Auto, end: Auto }, Line { start: Span(1), end: Auto }),
        ] {
            assert_eq!(placement.clamp_to_adopted_tracks(3), expected, "{placement:?}");
        }
    }

    #[test]
    fn indefinite_spans_saturate_at_integer_bounds() {
        assert_eq!(
            resolve_indefinite_grid_span(OriginZeroLine(i16::MAX), 1),
            Line { start: OriginZeroLine(i16::MAX), end: OriginZeroLine(i16::MAX) }
        );
    }
}
