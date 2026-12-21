//! Grid Lanes layout: <https://drafts.csswg.org/css-grid-3/>
//!
//! Tracks exist in one axis only (the "grid axis"); items are packed along the other axis (the
//! "stacking axis") by placing each one into the shortest run of tracks it can span.
//! Shares the explicit-grid, track-sizing and item-positioning machinery of [`super::compute_grid_layout`].
//!
//! Current limitation: only first baselines are supported.
use super::alignment::{align_and_position_item, align_tracks};
use super::explicit_grid::{AutoRepeatStrategy, compute_explicit_grid_size_in_axis, initialize_grid_tracks};
use super::placement::ItemPlacement;
use super::track_sizing::{
    determine_if_item_crosses_flexible_or_intrinsic_tracks, resolve_item_track_indexes, track_sizing_algorithm,
};
use super::types::{GridAreasMap, GridItem, GridTrack, NamedLineResolver, OriginZeroLine, TrackCounts};
use super::{
    DetailedGridTracksInfo, GridContainerConstants, GridLineNames, MAX_GRID_TRACKS, compute_container_constants,
};
use crate::compute::common::alignment::child_first_baseline;
#[cfg(feature = "content_size")]
use crate::compute::common::scrollable_overflow::{ScrollableOverflowContainer, finalize_scrollable_overflow};
use crate::geometry::{AbsoluteAxis, AbstractAxis, InBothAbsAxis, Line, Point, Rect, Size};
use crate::style::{AlignSelf, GridLanesDirection, OriginZeroGridPlacement};
use crate::sys::{DefaultCheapStr, String};
use crate::tree::{
    AxisStaticPosition, Baselines, IntrinsicWidthsInput, IntrinsicWidthsOutput, Layout, LayoutInput, LayoutOutput,
    LayoutPartialTreeExt, NodeId, OofCandidate, OofCandidates, OofPositioningArea, RunMode,
};
use crate::util::sys::{GridTrackVec, Vec, f32_max, f32_min};
use crate::util::{MaybeMath, MaybeResolve, ResolveOrZero};
use crate::{
    AlignContentKeyword, AlignItemsKeyword, AlignmentSafety, AvailableSpace, BoxGenerationMode, BoxSizing,
    CheapCloneStr, CoreStyle, Direction, GenericGridTemplateComponent, GenericRepetition, GridAreaAxis,
    GridContainerStyle, GridItemStyle, GridPlacement, LayoutGridContainer, LengthPercentage, MaxTrackSizingFunction,
    MinTrackSizingFunction, Overflow, RepetitionCount, RequestedAxis, style_helpers::*,
};

/// Detailed layout information from computing a Grid Lanes container.
///
/// Unlike [`super::DetailedGridInfo`], a Grid Lanes container has tracks in only one axis
/// ([`Self::grid_axis`]); the perpendicular stacking axis has no tracks or grid lines.
#[derive(Debug, Clone, PartialEq)]
pub struct DetailedGridLanesInfo<S: CheapCloneStr = DefaultCheapStr> {
    /// The axis that has grid tracks (`Horizontal` for column lanes, `Vertical` for row lanes)
    pub grid_axis: AbsoluteAxis,
    /// Computed track positions, counts, and line names along [`Self::grid_axis`]
    pub tracks: DetailedGridTracksInfo<S>,
    /// Grid-axis lane placement of each in-flow item, in document order
    pub items: Vec<DetailedGridLanesItemInfo>,
    /// Grid area edge lookup used to resolve the grid-axis placements of absolutely positioned children
    areas: GridAreasMap<S>,
}

/// Grid-axis lane placement of a single in-flow Grid Lanes item.
///
/// Values are 1-indexed grid line numbers along [`DetailedGridLanesInfo::grid_axis`],
/// matching the convention of [`super::DetailedGridItemsInfo`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetailedGridLanesItemInfo {
    /// Start line in the grid axis (1-indexed)
    pub start: u16,
    /// End line in the grid axis (1-indexed)
    pub end: u16,
}

impl DetailedGridLanesItemInfo {
    /// Construct from a placed [`GridItem`] and the container's grid axis
    #[inline(always)]
    fn from_grid_item(grid_item: &GridItem, grid_axis: AbstractAxis) -> Self {
        let indexes = grid_item.placement_indexes(grid_axis);
        Self { start: indexes.start / 2 + 1, end: indexes.end / 2 + 1 }
    }
}

impl<S: CheapCloneStr> DetailedGridLanesInfo<S> {
    /// The row tracks if this is a row-lanes container (`grid_axis == Vertical`), or `None`
    /// for a column-lanes container (whose vertical axis is the trackless stacking axis).
    pub fn rows(&self) -> Option<&DetailedGridTracksInfo<S>> {
        (self.grid_axis == AbsoluteAxis::Vertical).then_some(&self.tracks)
    }

    /// The column tracks if this is a column-lanes container (`grid_axis == Horizontal`), or `None`
    /// for a row-lanes container (whose horizontal axis is the trackless stacking axis).
    pub fn columns(&self) -> Option<&DetailedGridTracksInfo<S>> {
        (self.grid_axis == AbsoluteAxis::Horizontal).then_some(&self.tracks)
    }

    /// Write the resolved `grid-template-rows` value (the used row track list for row lanes,
    /// or `"none"` for column lanes whose vertical axis is trackless).
    /// Track sizes are divided by `zoom` (the container's effective CSS `zoom`, or `1.0`) to give unzoomed px.
    pub fn write_grid_template_rows(&self, out: &mut impl core::fmt::Write, zoom: f32) -> core::fmt::Result {
        match self.rows() {
            Some(rows) => rows.write_track_list(out, zoom),
            None => out.write_str("none"),
        }
    }

    /// Write the resolved `grid-template-columns` value (the used column track list for column lanes,
    /// or `"none"` for row lanes whose horizontal axis is trackless).
    /// Track sizes are divided by `zoom` (the container's effective CSS `zoom`, or `1.0`) to give unzoomed px.
    pub fn write_grid_template_columns(&self, out: &mut impl core::fmt::Write, zoom: f32) -> core::fmt::Result {
        match self.columns() {
            Some(columns) => columns.write_track_list(out, zoom),
            None => out.write_str("none"),
        }
    }

    /// Serialize the resolved `grid-template-rows` value.
    /// Track sizes are divided by `zoom` (the container's effective CSS `zoom`, or `1.0`) to give unzoomed px.
    pub fn grid_template_rows(&self, zoom: f32) -> String {
        match self.rows() {
            Some(rows) => rows.to_track_list_string(zoom),
            None => String::from("none"),
        }
    }

    /// Serialize the resolved `grid-template-columns` value.
    /// Track sizes are divided by `zoom` (the container's effective CSS `zoom`, or `1.0`) to give unzoomed px.
    pub fn grid_template_columns(&self, zoom: f32) -> String {
        match self.columns() {
            Some(columns) => columns.to_track_list_string(zoom),
            None => String::from("none"),
        }
    }

    /// Resolve the physical grid area for an absolutely positioned box from its grid placement
    /// (<https://drafts.csswg.org/css-grid-3/#abspos>).
    ///
    /// Placements in [`Self::grid_axis`] resolve against [`Self::tracks`]; placements in the
    /// trackless stacking axis always resolve to the container's full padding box.
    /// The padding box and returned area use coordinates relative to the container's border box.
    pub fn resolve_absolute_grid_area(
        &self,
        grid_row: Line<GridPlacement<S>>,
        grid_column: Line<GridPlacement<S>>,
        direction: Direction,
        padding_box: Rect<f32>,
    ) -> Rect<f32> {
        match self.grid_axis {
            AbsoluteAxis::Horizontal => {
                let columns = self.tracks.resolve_absolute_grid_axis(
                    grid_column,
                    &self.areas,
                    GridAreaAxis::Column,
                    padding_box.left,
                    padding_box.right,
                    direction.is_rtl(),
                );
                Rect { left: columns.start, right: columns.end, top: padding_box.top, bottom: padding_box.bottom }
            }
            AbsoluteAxis::Vertical => {
                let rows = self.tracks.resolve_absolute_grid_axis(
                    grid_row,
                    &self.areas,
                    GridAreaAxis::Row,
                    padding_box.top,
                    padding_box.bottom,
                    false,
                );
                Rect { left: padding_box.left, right: padding_box.right, top: rows.start, bottom: rows.end }
            }
        }
    }
}

/// Where an item ended up in the grid axis and the stacking axis
#[derive(Clone, Copy)]
struct LanePlacement {
    /// Index of the item's first grid-axis track
    start_track: usize,
    /// Number of grid-axis tracks spanned
    span: usize,
    /// Stacking-axis offset of the item's margin box from the container's content box start
    position: f32,
    /// Stacking-axis size of the item's margin box (floored at zero)
    outer_size: f32,
    /// Free space after the item's margin box and gutter, up to the next item in every spanned track or the
    /// content box end: the stacking-axis alignment container minus the alignment subject
    /// (<https://drafts.csswg.org/css-grid-3/#stacking-self-alignment>). Infinite until known.
    alignment_space: f32,
}

/// Largest running position among the tracks `start..start + span`
#[inline(always)]
fn max_running_position(tracks: &[TrackState], start: usize, span: usize) -> f32 {
    tracks[start..start + span].iter().map(|track| track.running_position).fold(0.0, f32_max)
}

/// Collect into `positions` each start line whose `span` tracks are all uncollapsed, along with the largest
/// running position among those tracks.
///
/// `window` is scratch space: the tracks of the current span that no later track has yet matched or exceeded,
/// so that the first of them always holds the span's largest running position. This keeps the cost linear in
/// the number of tracks however wide the span is.
fn uncollapsed_span_positions(
    tracks: &[TrackState],
    grid_axis_tracks: &[GridTrack],
    span: usize,
    positions: &mut Vec<(usize, f32)>,
    window: &mut Vec<usize>,
) {
    positions.clear();
    window.clear();
    let mut window_start = 0;
    let mut collapsed_count = 0;
    for (index, track) in tracks.iter().enumerate() {
        while window.len() > window_start && tracks[window[window.len() - 1]].running_position <= track.running_position
        {
            window.pop();
        }
        window.push(index);
        collapsed_count += grid_axis_tracks[2 * index + 1].is_collapsed as usize;
        let Some(start) = (index + 1).checked_sub(span) else { continue };
        if window[window_start] < start {
            window_start += 1;
        }
        if collapsed_count == 0 {
            positions.push((start, f32_max(0.0, tracks[window[window_start]].running_position)));
        }
        collapsed_count -= grid_axis_tracks[2 * start + 1].is_collapsed as usize;
    }
}

/// The total base size of the `span` tracks starting at `start` (gutters excluded, the same for every start line)
fn spanned_track_size(grid_axis_tracks: &[GridTrack], start: usize, span: usize) -> f32 {
    grid_axis_tracks[2 * start + 1..2 * (start + span)].iter().map(|track| track.base_size).sum()
}

/// The physical extent of the grid area covering the `span` aligned grid-axis tracks starting at `start`
fn grid_axis_area(grid_axis_tracks: &[GridTrack], start: usize, span: usize, reversed: bool) -> Line<f32> {
    let start_index = 2 * start;
    let end_index = 2 * (start + span);
    if reversed {
        Line { start: grid_axis_tracks[end_index - 1].offset, end: grid_axis_tracks[start_index].offset }
    } else {
        Line { start: grid_axis_tracks[start_index + 1].offset, end: grid_axis_tracks[end_index].offset }
    }
}

/// Whether the size that an item contributes to a horizontal stacking axis depends on the container's width
fn inline_size_uses_percentage(item: &GridItem) -> bool {
    item.size.width.into_raw().uses_percentage()
        || item.min_size.width.into_raw().uses_percentage()
        || item.max_size.width.into_raw().uses_percentage()
        || [item.margin.left, item.margin.right, item.margin.top, item.margin.bottom]
            .iter()
            .any(|margin| margin.into_raw().uses_percentage())
        || [item.padding.left, item.padding.right, item.padding.top, item.padding.bottom]
            .iter()
            .any(|padding| padding.into_raw().uses_percentage())
}

/// Point an auto-placed item at the `span` grid-axis tracks starting at `start`
fn set_item_grid_axis_lines(
    item: &mut GridItem,
    grid_axis: AbstractAxis,
    grid_axis_counts: TrackCounts,
    start: usize,
    span: usize,
) {
    let lines = Line {
        start: grid_axis_counts.track_to_prev_oz_line(start as u16),
        end: grid_axis_counts.track_to_prev_oz_line((start + span) as u16),
    };
    let indexes = Line { start: (2 * start) as u16, end: (2 * (start + span)) as u16 };
    match grid_axis {
        AbstractAxis::Inline => {
            item.column = lines;
            item.column_indexes = indexes;
        }
        AbstractAxis::Block => {
            item.row = lines;
            item.row_indexes = indexes;
        }
    }
}

/// A skipped space in a track and the item placed directly before it, which may align into it
/// (<https://drafts.csswg.org/css-grid-3/#stacking-self-alignment>)
#[derive(Clone, Copy)]
struct Opening {
    /// Stacking-axis range of the skipped space
    range: Line<f32>,
    /// Index of the item placed directly before the space, if it was placed by normal placement or backfilling
    item_above: Option<usize>,
    /// Index of the next skipped space in the track that is larger than this one (if any), which lets a search
    /// skip over the spaces in between once this one has proved too small
    next_larger: Option<usize>,
}

impl Opening {
    /// Stacking-axis size of the skipped space
    fn size(&self) -> f32 {
        self.range.end - self.range.start
    }
}

/// Outcome of carving a backfilled item out of a track's openings
enum OccupyOutcome {
    /// Carved out of a bounded skipped space
    Skipped {
        /// Item placed directly before the skipped space, if any
        item_above: Option<usize>,
        /// End of any remaining skipped space below the carved range (`None` if filled flush)
        below_end: Option<f32>,
    },
    /// Carved out of the track's open end
    OpenEnd {
        /// Item placed directly before the open end, if any
        item_above: Option<usize>,
    },
}

/// Per-track stacking-axis placement state (<https://drafts.csswg.org/css-grid-3/#grid-lanes-dense-packing>,
/// <https://drafts.csswg.org/css-grid-3/#grid-lanes-layout-algorithm>,
/// <https://drafts.csswg.org/css-grid-3/#stacking-self-alignment>).
///
/// The track's open end begins at `running_position`, with `last_item` holding the last item placed
/// before the open end. When `dense` packing is on, bounded skipped spaces left behind earlier
/// placements are recorded in `skipped` in stacking-axis order.
struct TrackState {
    /// Start of the open end of the track (the track's running position)
    running_position: f32,
    /// The item placed last in the track before the open end (may align into the space after it)
    last_item: Option<usize>,
    /// Bounded skipped spaces, in stacking-axis order (populated only when `dense` packing is on)
    skipped: Vec<Opening>,
    /// Indexes of the skipped spaces that have no larger one after them, in stacking-axis order. Only these
    /// can gain a `next_larger` when a space is appended, so appending need not revisit the rest.
    largest_skipped: Vec<usize>,
    /// How far dense packing has searched the spans that start at this track
    search_bounds: Vec<SearchBound>,
}

/// A span of tracks has no position before `position` at which an item of size `extent` or larger fits into an
/// opening of every track. Openings only ever shrink as items are placed, so this holds for the rest of placement.
#[derive(Copy, Clone)]
struct SearchBound {
    /// The number of tracks in the span
    span: usize,
    /// The smallest item size the bound applies to
    extent: f32,
    /// The position before which no such item fits
    position: f32,
}

impl TrackState {
    /// The lowest position at or after `position` at which an item of size `extent` fits into one of the track's
    /// openings, and whether that opening is a skipped space (rather than the track's open end)
    fn first_fit(&self, position: f32, extent: f32) -> (f32, bool) {
        let mut index = self.skipped.partition_point(|opening| opening.range.end < position);
        while let Some(opening) = self.skipped.get(index) {
            let start = f32_max(opening.range.start, position);
            if opening.range.end - start >= extent {
                return (start, true);
            }
            // A space that is large enough but begins before `position` says nothing about the ones after it
            index = if opening.size() >= extent {
                index + 1
            } else if let Some(next_larger) = opening.next_larger {
                next_larger
            } else {
                break;
            };
        }
        (f32_max(self.running_position, position), false)
    }

    /// Record a skipped space that comes after all of the others
    fn push_skipped(&mut self, range: Line<f32>, item_above: Option<usize>) {
        self.skipped.push(Opening { range, item_above, next_larger: None });
        self.link_skipped(self.skipped.len() - 1);
    }

    /// Point the skipped spaces before `index` that have no larger one after them at the space at `index`,
    /// if it is larger than them. All of the spaces before `index` must already be linked to one another.
    fn link_skipped(&mut self, index: usize) {
        let size = self.skipped[index].size();
        self.skipped[index].next_larger = None;
        while let Some(&smaller) = self.largest_skipped.last().filter(|&&last| self.skipped[last].size() < size) {
            self.skipped[smaller].next_larger = Some(index);
            self.largest_skipped.pop();
        }
        self.largest_skipped.push(index);
    }

    /// Point each skipped space at the next larger one. Must be called whenever `skipped` changes other than
    /// by appending to it.
    fn relink_skipped(&mut self) {
        self.largest_skipped.clear();
        for index in 0..self.skipped.len() {
            self.link_skipped(index);
        }
    }

    /// Record the skipped space between the track's running position and `position` (if any) when `dense` is on,
    /// advance the track's running position, and return the previous item placed at the open end
    fn place(&mut self, position: f32, new_running_position: f32, item: usize, dense: bool) -> Option<usize> {
        let previous = self.last_item;
        if dense && self.running_position < position {
            self.push_skipped(Line { start: self.running_position, end: position }, previous);
        }
        self.running_position = new_running_position;
        self.last_item = Some(item);
        previous
    }

    /// Carve the range `start..start + extent` of `item` out of the opening that contains it (skipped space or open end)
    fn occupy(&mut self, start: f32, extent: f32, item: usize) -> OccupyOutcome {
        let end = start + extent;
        let index = self.skipped.partition_point(|opening| opening.range.end < end);
        match self.skipped.get(index).copied().filter(|opening| opening.range.start <= start) {
            Some(opening) => {
                let below_end = (end < opening.range.end).then_some(opening.range.end);
                if opening.range.start < start {
                    self.skipped[index].range.end = start;
                    if let Some(below_end) = below_end {
                        let range = Line { start: end, end: below_end };
                        self.skipped.insert(index + 1, Opening { range, item_above: Some(item), next_larger: None });
                    }
                } else if below_end.is_some() {
                    self.skipped[index].range.start = end;
                    self.skipped[index].item_above = Some(item);
                } else {
                    self.skipped.remove(index);
                }
                self.relink_skipped();
                OccupyOutcome::Skipped { item_above: opening.item_above, below_end }
            }
            None => {
                let previous = self.last_item;
                debug_assert!(self.running_position <= start);
                if self.running_position < start {
                    self.push_skipped(Line { start: self.running_position, end: start }, previous);
                }
                self.running_position = end;
                self.last_item = Some(item);
                OccupyOutcome::OpenEnd { item_above: previous }
            }
        }
    }
}

/// The lowest stacking-axis position, no further than `max_position`, at which an item of size `extent` fits
/// into an opening of every one of `tracks`. Positions at which every track is at its open end do not count.
///
/// The search resumes from where an earlier search of the same span for an item no larger than this one got to,
/// so that openings which the tracks never share are not walked again for every item.
fn lowest_opening_in_span(tracks: &mut [TrackState], extent: f32, max_position: f32) -> Option<f32> {
    let span = tracks.len();
    let bound_index = tracks[0].search_bounds.iter().position(|bound| bound.span == span);
    let bound = bound_index.map(|index| tracks[0].search_bounds[index]);
    let start = bound.filter(|bound| bound.extent <= extent).map_or(0.0, |bound| bound.position);

    // Each track moves the position on to the first place the item fits in that track, until all of them agree
    let mut position = start;
    let result = loop {
        let mut next_position = position;
        let mut in_skipped_space = false;
        for track in tracks.iter() {
            let (fit_position, is_skipped_space) = track.first_fit(next_position, extent);
            next_position = fit_position;
            in_skipped_space |= is_skipped_space;
        }
        let is_settled = next_position == position;
        position = next_position;
        if position > max_position {
            break None;
        }
        if is_settled {
            break in_skipped_space.then_some(position);
        }
    };

    // A search that resumed from the bound and got no further has nothing to add to it
    if position > start || bound.is_none_or(|bound| extent < bound.extent) {
        let bound = SearchBound { span, extent, position };
        match bound_index {
            Some(index) => tracks[0].search_bounds[index] = bound,
            None => tracks[0].search_bounds.push(bound),
        }
    }
    result
}

/// Step 4 of <https://drafts.csswg.org/css-grid-3/#grid-lanes-layout-algorithm>: the highest skipped space the item fits into whose tracks have the same total size as its
/// normal placement, preferring the start-most of those within the tie threshold. Returns the start track and position.
///
/// `openings` is scratch space, passed in so that its allocation is reused from one item to the next.
#[allow(clippy::too_many_arguments)]
fn find_dense_placement(
    tracks: &mut [TrackState],
    grid_axis_tracks: &[GridTrack],
    normal_start: usize,
    span: usize,
    is_definite: bool,
    extent: f32,
    normal_position: f32,
    tie_threshold: f32,
    openings: &mut Vec<(usize, f32)>,
) -> Option<(usize, f32)> {
    let normal_track_size = spanned_track_size(grid_axis_tracks, normal_start, span);
    let candidate_starts = if is_definite { normal_start..=normal_start } else { 0..=tracks.len() - span };
    // Only openings that improve on the normal placement are of interest, so the search stops there
    openings.clear();
    openings.extend(candidate_starts.filter_map(|start| {
        if !is_definite && (start..start + span).any(|track| grid_axis_tracks[2 * track + 1].is_collapsed) {
            return None;
        }
        if spanned_track_size(grid_axis_tracks, start, span) != normal_track_size {
            return None;
        }
        let position = lowest_opening_in_span(&mut tracks[start..start + span], extent, normal_position)?;
        Some((start, position))
    }));
    let highest = openings.iter().map(|&(_, position)| position).fold(f32::INFINITY, f32_min);
    openings.iter().copied().find(|&(start, position)| {
        position <= highest + tie_threshold
            && (position < normal_position || (position == normal_position && start < normal_start))
    })
}

/// An item placed at `position` bounds the stacking-axis alignment container of the item placed before it
fn close_alignment_space(
    lane_placements: &mut [LanePlacement],
    previous: Option<usize>,
    position: f32,
    stacking_gap: f32,
) {
    if let Some(previous) = previous {
        let previous = &mut lane_placements[previous];
        let space = position - stacking_gap - (previous.position + previous.outer_size);
        previous.alignment_space = f32_min(previous.alignment_space, space);
    }
}

/// Measure the first baseline of each item that is baseline-aligned in the block axis, as the distance from the
/// top of its margin box. Items without a baseline use their bottom border edge.
fn measure_margin_box_baselines(
    tree: &mut impl LayoutGridContainer,
    items: &[GridItem],
    inner_node_size: Size<Option<f32>>,
) -> Vec<Option<f32>> {
    let mut baselines = Vec::with_capacity(items.len());
    for item in items.iter() {
        baselines.push(item.participates_in_baseline_alignment().then(|| {
            let output =
                tree.perform_child_layout(item.node, Size::NONE, inner_node_size, Size::MAX_CONTENT, Line::FALSE);
            let height = output.size.height;
            child_first_baseline(output.baselines.first, height, item.overflow.y).unwrap_or(height)
                + item.margin.top.resolve_or_zero(inner_node_size.width, |val, basis| tree.calc(val, basis))
        }));
    }
    baselines
}

/// Shim the baseline-aligned items so that the baselines of those starting in the same track line up.
/// `start_track` returns `None` for an item that has not been placed yet: track sizing assumes such items
/// are in every track, so they are shimmed to the largest baseline of any track, and the items of each track
/// to the larger of their track's baseline and that of the unplaced items.
fn shim_baseline_aligned_items(
    items: &mut [GridItem],
    margin_box_baselines: &[Option<f32>],
    track_count: usize,
    start_track: impl Fn(&GridItem, usize) -> Option<usize>,
) {
    let mut unplaced_baseline = f32::NEG_INFINITY;
    let mut track_baselines: Vec<f32> = Vec::with_capacity(track_count);
    track_baselines.resize(track_count, f32::NEG_INFINITY);
    for (index, baseline) in margin_box_baselines.iter().enumerate() {
        let Some(baseline) = *baseline else { continue };
        let group_baseline = match start_track(&items[index], index) {
            Some(track) => &mut track_baselines[track],
            None => &mut unplaced_baseline,
        };
        *group_baseline = f32_max(*group_baseline, baseline);
    }
    let any_track_baseline = track_baselines.iter().copied().fold(unplaced_baseline, f32_max);
    for (index, baseline) in margin_box_baselines.iter().enumerate() {
        let Some(baseline) = *baseline else { continue };
        let item = &mut items[index];
        let group_baseline = match start_track(item, index) {
            Some(track) => f32_max(track_baselines[track], unplaced_baseline),
            None => any_track_baseline,
        };
        item.baseline_shim = group_baseline - baseline;
        item.known_dimensions_cache = None;
    }
}

/// Exchange the first `count` items with the last `count` items, keeping the order within each of the two runs
fn swap_leading_and_trailing_items(items: &mut [GridItem], count: usize) {
    let (leading, trailing) = items.split_at_mut(items.len() - count);
    leading[..count].swap_with_slice(trailing);
}

/// The largest grid-axis size contributions (margins included) of the auto-placed items sharing a span. One virtual
/// item per possible start line stands in for the group during track sizing
/// (<https://drafts.csswg.org/css-grid-3/#track-sizing-performance>).
struct ItemGroup {
    /// Node of one of the group's items. Never laid out: the virtual items' contribution caches are pre-filled.
    node: NodeId,
    /// Grid-axis span shared by the items
    span: u16,
    /// Largest min-content contribution
    min_content: f32,
    /// Largest max-content contribution. Zero if track sizing does not use it.
    max_content: f32,
    /// Largest minimum contribution among items whose minimum does not depend on the spanned tracks
    /// (definite preferred or minimum size, or scroll containers)
    explicit_minimum: f32,
    /// Largest content-based automatic minimum among items whose minimum depends on the spanned tracks
    content_minimum: Option<ContentMinimum>,
}

impl ItemGroup {
    /// Resolve the group's automatic minimum contribution for a virtual item spanning `item`'s tracks under the
    /// current `inner_node_size` (<https://www.w3.org/TR/css-grid-1/#min-size-auto>).
    fn resolve_minimum(
        &self,
        tree: &impl LayoutGridContainer,
        item: &mut GridItem,
        grid_axis: AbstractAxis,
        grid_axis_tracks: &[GridTrack],
        inner_node_size: Size<Option<f32>>,
    ) -> f32 {
        let spanned_tracks = &grid_axis_tracks[item.track_range_excluding_lines(grid_axis)];
        let spans_auto_min_track = spanned_tracks
            .iter()
            .any(|track| track.min_track_sizing_function.behaves_as_auto(inner_node_size.get(grid_axis)));
        let use_content_based_minimum = spans_auto_min_track
            && (spanned_tracks.len() == 1
                || !spanned_tracks.iter().any(|track| track.max_track_sizing_function.is_fr()));
        match self.content_minimum {
            Some(ContentMinimum { outer_contribution, outer_floor }) if use_content_based_minimum => {
                let limit = item.spanned_fixed_track_limit(
                    grid_axis,
                    grid_axis_tracks,
                    inner_node_size.get(grid_axis),
                    &|val, basis| tree.resolve_calc_value(val, basis),
                );
                let clamped = match limit {
                    Some(limit) => f32_min(outer_contribution, f32_max(limit, outer_floor)),
                    None => outer_contribution,
                };
                f32_max(self.explicit_minimum, clamped)
            }
            _ => self.explicit_minimum,
        }
    }

    /// Synthesize the group's virtual item for the grid-axis tracks `grid_axis_lines` (step 3 of
    /// <https://drafts.csswg.org/css-grid-3/#track-sizing-performance>). The item has no styles of its own: the
    /// contribution caches are pre-filled, so track sizing never reaches the tree.
    #[allow(clippy::too_many_arguments)]
    fn virtual_item(
        &self,
        tree: &impl LayoutGridContainer,
        grid_axis: AbstractAxis,
        grid_axis_tracks: &[GridTrack],
        grid_axis_lines: Line<OriginZeroLine>,
        grid_axis_indexes: Line<u16>,
        stacking_axis_lines: Line<OriginZeroLine>,
        inner_node_size: Size<Option<f32>>,
    ) -> GridItem {
        let stacking_axis_indexes = Line { start: 0, end: 2 };
        let (row, column, row_indexes, column_indexes) = match grid_axis {
            AbstractAxis::Inline => (stacking_axis_lines, grid_axis_lines, stacking_axis_indexes, grid_axis_indexes),
            AbstractAxis::Block => (grid_axis_lines, stacking_axis_lines, grid_axis_indexes, stacking_axis_indexes),
        };
        let mut item = GridItem {
            node: self.node,
            source_order: u32::MAX,
            row,
            column,
            is_compressible_replaced: false,
            is_replaced: false,
            overflow: Point { x: Overflow::Visible, y: Overflow::Visible },
            box_sizing: BoxSizing::BorderBox,
            size: Size::auto(),
            min_size: Size::auto(),
            max_size: Size::auto(),
            aspect_ratio: None,
            padding: Rect::zero(),
            border: Rect::zero(),
            margin: Rect::zero(),
            align_self: AlignSelf::START,
            justify_self: AlignSelf::START,
            baseline: None,
            baseline_shim: 0.0,
            row_indexes,
            column_indexes,
            crosses_flexible_row: false,
            crosses_flexible_column: false,
            crosses_intrinsic_row: false,
            crosses_intrinsic_column: false,
            grid_area_size_cache: None,
            known_dimensions_cache: None,
            min_content_contribution_cache: Size::NONE.with(grid_axis, Some(self.min_content)),
            minimum_contribution_cache: Size::NONE,
            max_content_contribution_cache: Size::NONE.with(grid_axis, Some(self.max_content)),
            y_position: 0.0,
            height: 0.0,
            oof_candidates: OofCandidates::NONE,
        };

        let minimum = self.resolve_minimum(tree, &mut item, grid_axis, grid_axis_tracks, inner_node_size);
        item.minimum_contribution_cache.set(grid_axis, Some(minimum));
        item
    }
}

/// Aggregated content-based automatic minimum for a span group before the fixed-track limit clamp.
///
/// For any individual item with content-based minimum `c`, margin `m`, and padding+border `pb`, the
/// clamped outer minimum for a fixed-track limit `L` is `min(c + m, max(L, min(c, pb) + m))`. Because
/// `min(c, pb) + m <= c + m` always holds, the maximum of this clamped expression across all items in
/// the group equals `min(max(c + m), max(L, max(min(c, pb) + m)))` for every `L`.
#[derive(Copy, Clone)]
struct ContentMinimum {
    /// Largest outer content-based minimum (`content_minimum + margin`)
    outer_contribution: f32,
    /// Largest effective clamp floor (`min(content_minimum, padding_border) + margin`)
    outer_floor: f32,
}

/// Whether sizing the grid-axis tracks uses the items' max-content contributions. Tracks with a fixed or flexible
/// maximum are sized from minimum and min-content contributions alone unless they have a max-content minimum, the
/// container is sized under a max-content constraint, or its grid-axis size is indefinite.
fn track_sizing_uses_max_content_contributions(
    grid_axis_tracks: &[GridTrack],
    axis_available_grid_space: AvailableSpace,
    axis_inner_node_size: Option<f32>,
) -> bool {
    let size_indefinite = axis_inner_node_size.is_none();
    let max_content_constraint = axis_available_grid_space == AvailableSpace::MaxContent;
    grid_axis_tracks.iter().any(|track| {
        track.min_track_sizing_function.is_max_content()
            || track.max_track_sizing_function.is_max_content_alike()
            || (max_content_constraint && track.min_track_sizing_function.is_auto())
            || (size_indefinite && (track.uses_percentage() || track.is_flexible()))
    })
}

/// Group the auto-placed items by span and measure their grid-axis contributions (steps 1 and 2 of
/// <https://drafts.csswg.org/css-grid-3/#track-sizing-performance>). Items are measured with an indefinite grid
/// area, as they would be when contributing to intrinsic tracks.
fn collect_item_groups(
    tree: &mut impl LayoutGridContainer,
    items: &mut [GridItem],
    grid_axis: AbstractAxis,
    inner_node_size: Size<Option<f32>>,
    measure_max_content: bool,
) -> Vec<ItemGroup> {
    let mut groups: Vec<ItemGroup> = Vec::new();
    // Contributions are measured under min-/max-content in the grid axis, as in the shared track sizing, and at
    // the stacking-axis content-box size when it is definite, as the definitely placed items are
    let grid_area_size = inner_node_size.with(grid_axis, None);
    for item in items.iter_mut() {
        let span = item.span(grid_axis);
        let margin = item.margins_axis_sums_with_baseline_shims(grid_area_size.width, tree).get(grid_axis);
        let min_content = item.min_content_contribution_cached(grid_axis, tree, grid_area_size, grid_area_size);
        let max_content = if measure_max_content {
            item.max_content_contribution_cached(grid_axis, tree, grid_area_size, grid_area_size) + margin
        } else {
            0.0
        };
        let padding_border = item.padding_border_size(tree, grid_area_size);
        let explicit_minimum = item.explicit_minimum_contribution(tree, grid_axis, grid_area_size, padding_border);
        let content_minimum = if explicit_minimum.is_some() {
            None
        } else {
            // Compressible replaced elements cap their content-based minimum at their definite preferred and
            // maximum sizes, with indefinite percentages resolved against zero
            let mut content_minimum = min_content;
            if item.is_compressible_replaced {
                let size = item.size.get(grid_axis).maybe_resolve(Some(0.0), |val, basis| tree.calc(val, basis));
                let max_size =
                    item.max_size.get(grid_axis).maybe_resolve(Some(0.0), |val, basis| tree.calc(val, basis));
                content_minimum = content_minimum.maybe_min(size).maybe_min(max_size);
            }
            Some(ContentMinimum {
                outer_contribution: content_minimum + margin,
                outer_floor: f32_min(content_minimum, padding_border.get(grid_axis)) + margin,
            })
        };

        let group = match groups.iter_mut().position(|group| group.span == span) {
            Some(index) => &mut groups[index],
            None => {
                groups.push(ItemGroup {
                    node: item.node,
                    span,
                    min_content: 0.0,
                    max_content: 0.0,
                    explicit_minimum: 0.0,
                    content_minimum: None,
                });
                groups.last_mut().unwrap()
            }
        };
        group.min_content = f32_max(group.min_content, min_content + margin);
        group.max_content = f32_max(group.max_content, max_content);
        if let Some(explicit_minimum) = explicit_minimum {
            group.explicit_minimum = f32_max(group.explicit_minimum, explicit_minimum + margin);
        }
        if let Some(content_minimum) = content_minimum {
            group.content_minimum = Some(match group.content_minimum {
                Some(largest) => ContentMinimum {
                    outer_contribution: f32_max(largest.outer_contribution, content_minimum.outer_contribution),
                    outer_floor: f32_max(largest.outer_floor, content_minimum.outer_floor),
                },
                None => content_minimum,
            });
        }
    }
    groups
}

/// Create the resolver for the line names of the grid axis, along with the number of explicit tracks in that axis
fn grid_axis_line_resolver<Style: GridContainerStyle>(
    style: &Style,
    grid_axis: AbstractAxis,
    auto_repetition_count: u16,
    template_track_count: u16,
) -> (NamedLineResolver<Style::CustomIdent>, u16) {
    let (col_auto_repetition_count, row_auto_repetition_count) = match grid_axis {
        AbstractAxis::Inline => (auto_repetition_count, 0),
        AbstractAxis::Block => (0, auto_repetition_count),
    };
    let mut name_resolver = NamedLineResolver::new(style, col_auto_repetition_count, row_auto_repetition_count);
    let explicit_track_count = match grid_axis {
        AbstractAxis::Inline => template_track_count.max(name_resolver.area_column_count()),
        AbstractAxis::Block => template_track_count.max(name_resolver.area_row_count()),
    }
    .min(MAX_GRID_TRACKS);
    match grid_axis {
        AbstractAxis::Inline => name_resolver.set_explicit_column_count(explicit_track_count),
        AbstractAxis::Block => name_resolver.set_explicit_row_count(explicit_track_count),
    }
    (name_resolver, explicit_track_count)
}

/// Resolve the hypothetical size of each track of an auto-repeat that has intrinsically sized tracks, from which
/// the number of repetitions is computed (<https://drafts.csswg.org/css-grid-3/#intrinsic-auto-repeat>).
///
/// Which tracks an item ends up in is not known until the number of repetitions is, so the tracks are sized as
/// if every item were auto-placed, with the repeat expanded far enough to hold each item at each of its possible
/// positions relative to the repeated tracks. The sizes are indexed by the track's position within the repeat.
fn intrinsic_auto_repeat_track_sizes<Tree: LayoutGridContainer>(
    tree: &mut Tree,
    node: NodeId,
    constants: &GridContainerConstants,
    grid_axis: AbstractAxis,
    single_repetition_track_count: u16,
) -> Vec<f32> {
    let style = tree.get_grid_container_style(node);
    let inner_node_size = constants.inner_node_size;

    let template = match grid_axis {
        AbstractAxis::Inline => style.grid_template_columns(),
        AbstractAxis::Block => style.grid_template_rows(),
    };
    let mut tracks_before_repeat = 0usize;
    let mut repeat_track_count = 0usize;
    for track_def in template.into_iter().flatten() {
        match track_def {
            GenericGridTemplateComponent::Single(_) => tracks_before_repeat += 1,
            GenericGridTemplateComponent::Repeat(repeat) => match repeat.count() {
                RepetitionCount::Count(count) => tracks_before_repeat += count as usize * repeat.track_count() as usize,
                RepetitionCount::AutoFit | RepetitionCount::AutoFill => {
                    repeat_track_count = repeat.track_count() as usize;
                    break;
                }
            },
        }
    }

    // The largest span decides the number of repetitions, but a span between named lines can itself depend on
    // that number. Such spans are counted as a single track here.
    let grid_placement = |child_style: &Tree::GridItemStyle<'_>| match grid_axis {
        AbstractAxis::Inline => child_style.grid_column(),
        AbstractAxis::Block => child_style.grid_row(),
    };
    let span_of = |placement: Line<OriginZeroGridPlacement>| match placement.is_definite() {
        true => placement.resolve_definite_grid_lines().span(),
        false => placement.indefinite_span(),
    };
    let is_in_flow = |child_style: &Tree::GridItemStyle<'_>| {
        child_style.box_generation_mode() != BoxGenerationMode::None && !child_style.position().is_out_of_flow()
    };
    let largest_span = tree
        .child_ids(node)
        .map(|child_node| tree.get_grid_child_style(child_node))
        .filter(is_in_flow)
        .map(|child_style| {
            span_of(grid_placement(&child_style).into_origin_zero_ignoring_named(single_repetition_track_count))
        })
        .max()
        .unwrap_or(0) as usize;
    let repetition_count = 2 + largest_span.saturating_sub(2) / repeat_track_count;
    let track_count = (single_repetition_track_count as usize + (repetition_count - 1) * repeat_track_count)
        .min(MAX_GRID_TRACKS as usize);

    let (name_resolver, _) = grid_axis_line_resolver(&style, grid_axis, repetition_count as u16, track_count as u16);
    let grid_axis_counts = TrackCounts::from_raw(0, track_count as u16, 0);
    let stacking_axis_lines = Line { start: OriginZeroLine(0), end: OriginZeroLine(1) };
    let mut items: Vec<GridItem> = Vec::new();
    for (index, child_node) in tree.child_ids(node).enumerate() {
        let child_style = tree.get_grid_child_style(child_node);
        if !is_in_flow(&child_style) {
            continue;
        }
        let placement = match grid_axis {
            AbstractAxis::Inline => name_resolver.resolve_column_names(&grid_placement(&child_style)),
            AbstractAxis::Block => name_resolver.resolve_row_names(&grid_placement(&child_style)),
        }
        .into_origin_zero(track_count as u16);
        let span = span_of(placement).min(track_count as u16);
        let mut item = GridItem::new_with_style_and_order(
            child_node,
            child_style,
            constants.align_items,
            constants.justify_items,
            index as u32,
        );
        let grid_axis_lines = Line { start: OriginZeroLine(0), end: OriginZeroLine(span as i16) };
        let stacking_self_alignment = match grid_axis {
            AbstractAxis::Inline => {
                item.column = grid_axis_lines;
                item.row = stacking_axis_lines;
                &mut item.align_self
            }
            AbstractAxis::Block => {
                item.row = grid_axis_lines;
                item.column = stacking_axis_lines;
                &mut item.justify_self
            }
        };
        if stacking_self_alignment.is_stretch_or_normal() {
            *stacking_self_alignment = AlignSelf::START;
        }
        items.push(item);
    }

    let mut grid_axis_tracks = GridTrackVec::new();
    initialize_grid_tracks(
        &mut grid_axis_tracks,
        grid_axis_counts,
        &style,
        grid_axis.as_abs_naive(),
        repetition_count as u16,
        |_| true,
    );
    drop(name_resolver);
    drop(style);

    let measure_max_content = track_sizing_uses_max_content_contributions(
        &grid_axis_tracks,
        constants.available_grid_space.get(grid_axis),
        inner_node_size.get(grid_axis),
    );
    let groups = collect_item_groups(tree, &mut items, grid_axis, inner_node_size, measure_max_content);
    items.clear();
    for group in groups.iter() {
        let span = group.span as usize;
        for start in 0..=track_count - span {
            let grid_axis_lines = Line {
                start: grid_axis_counts.track_to_prev_oz_line(start as u16),
                end: grid_axis_counts.track_to_prev_oz_line((start + span) as u16),
            };
            let grid_axis_indexes = Line { start: (2 * start) as u16, end: (2 * (start + span)) as u16 };
            items.push(group.virtual_item(
                tree,
                grid_axis,
                &grid_axis_tracks,
                grid_axis_lines,
                grid_axis_indexes,
                stacking_axis_lines,
                inner_node_size,
            ));
        }
    }

    let mut stacking_axis_tracks = [
        GridTrack::gutter(LengthPercentage::ZERO),
        GridTrack::new(MinTrackSizingFunction::AUTO, MaxTrackSizingFunction::AUTO),
        GridTrack::gutter(LengthPercentage::ZERO),
    ];
    match grid_axis {
        AbstractAxis::Inline => {
            determine_if_item_crosses_flexible_or_intrinsic_tracks(&mut items, &grid_axis_tracks, &stacking_axis_tracks)
        }
        AbstractAxis::Block => {
            determine_if_item_crosses_flexible_or_intrinsic_tracks(&mut items, &stacking_axis_tracks, &grid_axis_tracks)
        }
    }
    let (grid_axis_alignment, stacking_axis_alignment) = match grid_axis {
        AbstractAxis::Inline => (constants.justify_content, constants.align_content),
        AbstractAxis::Block => (constants.align_content, constants.justify_content),
    };
    track_sizing_algorithm(
        tree,
        grid_axis,
        constants.inner_min_size.get(grid_axis),
        constants.inner_max_size.get(grid_axis),
        grid_axis_alignment,
        stacking_axis_alignment,
        constants.available_grid_space,
        inner_node_size,
        &mut grid_axis_tracks,
        &mut stacking_axis_tracks,
        &mut items,
        |_, _, _| None,
        false,
    );

    // The size of a track of the repeat is the largest growth limit among its repetitions. Sizes are floored so
    // that zero-sized tracks cannot repeat without limit.
    let repeat_tracks = || grid_axis_tracks.iter().skip(1).step_by(2).skip(tracks_before_repeat);
    (0..repeat_track_count)
        .map(|index| {
            repeat_tracks()
                .take(repeat_track_count * repetition_count)
                .skip(index)
                .step_by(repeat_track_count)
                .map(|track| track.fit_content_limited_growth_limit())
                .fold(1.0, f32_max)
        })
        .collect()
}

/// Grid Lanes layout algorithm
pub fn compute_grid_lanes_layout<Tree: LayoutGridContainer>(
    tree: &mut Tree,
    node: NodeId,
    inputs: LayoutInput,
) -> LayoutOutput {
    compute_grid_lanes::<Tree, false, false>(tree, node, inputs)
}

/// Measure the content-box intrinsic widths of a grid lanes container.
pub fn compute_grid_lanes_intrinsic_widths<Tree: LayoutGridContainer>(
    tree: &mut Tree,
    node: NodeId,
    inputs: IntrinsicWidthsInput,
) -> IntrinsicWidthsOutput {
    let min =
        compute_grid_lanes::<Tree, true, false>(tree, node, inputs.layout_input(AvailableSpace::MinContent)).size.width;
    let max =
        compute_grid_lanes::<Tree, true, false>(tree, node, inputs.layout_input(AvailableSpace::MaxContent)).size.width;
    crate::compute::intrinsic::widths(min, max, true)
}

/// Shared grid lanes placement and track sizing for layout and intrinsic measurement.
pub(crate) fn compute_grid_lanes<Tree: LayoutGridContainer, const INTRINSIC: bool, const FLEX_ITEM: bool>(
    tree: &mut Tree,
    node: NodeId,
    inputs: LayoutInput,
) -> LayoutOutput {
    let LayoutInput { known_dimensions, run_mode, .. } = inputs;
    let mut style = tree.get_grid_container_style(node);
    let constants = compute_container_constants(tree, &style, inputs, INTRINSIC, FLEX_ITEM);
    let GridContainerConstants {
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
        mut inner_node_size,
    } = constants;

    let grid_axis = match style.grid_lanes_direction() {
        GridLanesDirection::Row => AbstractAxis::Block,
        GridLanesDirection::Column => AbstractAxis::Inline,
        GridLanesDirection::Normal => {
            let has_tracks = |template: Option<_>| template.into_iter().flatten().next().is_some();
            if !has_tracks(style.grid_template_columns()) && has_tracks(style.grid_template_rows()) {
                AbstractAxis::Block
            } else {
                AbstractAxis::Inline
            }
        }
    };
    let stacking_axis = grid_axis.other();
    let fit_tolerance = style.fit_tolerance();
    let dense = style.grid_auto_flow().is_dense();
    let stacking_gap_style = style.gap().get(stacking_axis);
    let (grid_axis_alignment, stacking_axis_alignment) = match grid_axis {
        AbstractAxis::Inline => (justify_content, align_content),
        AbstractAxis::Block => (align_content, justify_content),
    };

    if run_mode == RunMode::ComputeSize {
        if let Size { width: Some(width), height: Some(height) } = outer_node_size {
            return LayoutOutput::from_outer_size(Size { width, height });
        }
        match inputs.axis {
            RequestedAxis::Horizontal => {
                if let Some(width) = outer_node_size.width {
                    return LayoutOutput::from_outer_size(Size { width, height: 0.0 });
                }
            }
            RequestedAxis::Vertical => {
                if let Some(height) = outer_node_size.height {
                    return LayoutOutput::from_outer_size(Size { width: 0.0, height });
                }
            }
            RequestedAxis::Both => {}
        }
    }

    // 1. Resolve the explicit grid in the grid axis
    // The stacking axis has a single implicit track.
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

    let (mut auto_repetition_count, mut template_track_count) = compute_explicit_grid_size_in_axis(
        &style,
        auto_fit_container_size.get(grid_axis),
        auto_repeat_fit_strategy.get(grid_axis),
        |val, basis| tree.calc(val, basis),
        grid_axis.as_abs_naive(),
        None,
    );
    // A template that is only valid if its auto-repeat may have intrinsically sized tracks repeats as many times
    // as fit once those tracks are given hypothetical sizes
    if template_track_count == 0 {
        let (is_intrinsic_auto_repeat, single_repetition_track_count) = compute_explicit_grid_size_in_axis(
            &style,
            None,
            auto_repeat_fit_strategy.get(grid_axis),
            |val, basis| tree.calc(val, basis),
            grid_axis.as_abs_naive(),
            Some(&[]),
        );
        if is_intrinsic_auto_repeat == 1 {
            drop(style);
            // The track list repeats once when there is no size to fill, whatever the size of its tracks
            let track_sizes = match auto_fit_container_size.get(grid_axis) {
                Some(_) => {
                    intrinsic_auto_repeat_track_sizes(tree, node, &constants, grid_axis, single_repetition_track_count)
                }
                None => Vec::new(),
            };
            style = tree.get_grid_container_style(node);
            (auto_repetition_count, template_track_count) = compute_explicit_grid_size_in_axis(
                &style,
                auto_fit_container_size.get(grid_axis),
                auto_repeat_fit_strategy.get(grid_axis),
                |val, basis| tree.calc(val, basis),
                grid_axis.as_abs_naive(),
                Some(&track_sizes),
            );
        }
    }
    let (name_resolver, explicit_track_count) =
        grid_axis_line_resolver(&style, grid_axis, auto_repetition_count, template_track_count);

    // 2. Create the grid items
    // Items with a definite grid-axis position come first so that they alone can be passed to the track sizing
    // algorithm. They are collected separately and moved to the front once every child has been visited.
    let child_count = tree.child_count(node);
    let mut items: Vec<GridItem> = Vec::with_capacity(child_count);
    let mut placements: Vec<ItemPlacement> = Vec::with_capacity(child_count);
    let mut definite_items: Vec<GridItem> = Vec::new();
    let mut definite_placements: Vec<ItemPlacement> = Vec::new();
    for (index, child_node) in tree.child_ids(node).enumerate() {
        let child_style = tree.get_grid_child_style(child_node);
        if child_style.box_generation_mode() == BoxGenerationMode::None || child_style.position().is_out_of_flow() {
            continue;
        }
        let grid_axis_placement = match grid_axis {
            AbstractAxis::Inline => name_resolver.resolve_column_names(&child_style.grid_column()),
            AbstractAxis::Block => name_resolver.resolve_row_names(&child_style.grid_row()),
        }
        .into_origin_zero(explicit_track_count);
        let stacking_axis_placement = Line { start: OriginZeroGridPlacement::Auto, end: OriginZeroGridPlacement::Auto };
        let placement = match grid_axis {
            AbstractAxis::Inline => {
                InBothAbsAxis { horizontal: grid_axis_placement, vertical: stacking_axis_placement }
            }
            AbstractAxis::Block => InBothAbsAxis { horizontal: stacking_axis_placement, vertical: grid_axis_placement },
        };
        let mut item =
            GridItem::new_with_style_and_order(child_node, child_style, align_items, justify_items, index as u32);
        // Items are not stretched in the stacking axis when measured: they take their max-content size
        let stacking_self_alignment = match stacking_axis {
            AbstractAxis::Inline => &mut item.justify_self,
            AbstractAxis::Block => &mut item.align_self,
        };
        if stacking_self_alignment.is_stretch_or_normal() {
            *stacking_self_alignment = AlignSelf::START;
        }
        if grid_axis_placement.is_definite() {
            definite_items.push(item);
            definite_placements.push(placement);
        } else {
            items.push(item);
            placements.push(placement);
        }
    }
    let definite_count = definite_items.len();
    items.splice(0..0, definite_items);
    placements.splice(0..0, definite_placements);

    // 3. Estimate grid-axis track counts
    // Definitely placed items and auto-placed items whose span exceeds the current grid size may create implicit
    // tracks.
    let mut min_line: i16 = 0;
    let mut max_line: i16 = explicit_track_count as i16;
    for placement in placements[..definite_count].iter() {
        let lines = placement.get(grid_axis.as_abs_naive()).resolve_definite_grid_lines();
        min_line = min_line.min(lines.start.0);
        max_line = max_line.max(lines.end.0);
    }
    let mut max_auto_span: usize = 0;
    let mut auto_span_sum: usize = 0;
    for placement in placements[definite_count..].iter() {
        let span =
            (placement.get(grid_axis.as_abs_naive()).indefinite_span().max(1) as usize).min(MAX_GRID_TRACKS as usize);
        max_auto_span = max_auto_span.max(span);
        auto_span_sum = auto_span_sum.saturating_add(span);
    }
    if max_auto_span > 0 {
        let required_end = min_line.saturating_add(max_auto_span as i16);
        max_line = max_line.max(required_end);
    }
    let grid_axis_counts = TrackCounts::from_raw(
        (-min_line) as u16,
        explicit_track_count,
        (max_line - explicit_track_count as i16) as u16,
    );
    let stacking_axis_counts = TrackCounts::from_raw(0, 1, 0);
    let track_count =
        (grid_axis_counts.negative_implicit + grid_axis_counts.explicit + grid_axis_counts.positive_implicit) as usize;
    let (col_counts, row_counts) = match grid_axis {
        AbstractAxis::Inline => (grid_axis_counts, stacking_axis_counts),
        AbstractAxis::Block => (stacking_axis_counts, grid_axis_counts),
    };

    // 4. Initialize tracks
    // The stacking axis gets one auto track so that items see an indefinite stacking-axis grid area during track
    // sizing. For `auto-fit` collapsing (https://drafts.csswg.org/css-grid-3/#repeat-auto-fit), tracks occupied
    // by definitely placed items plus the first `auto_span_sum` tracks are considered occupied; remaining
    // `auto-fit` tracks collapse.
    let mut occupied_tracks: Vec<bool> = Vec::new();
    if auto_repetition_count > 0 && track_count > 0 {
        occupied_tracks.resize(track_count, false);
        for slot in occupied_tracks.iter_mut().take(auto_span_sum) {
            *slot = true;
        }
        for placement in placements[..definite_count].iter() {
            let lines = placement.get(grid_axis.as_abs_naive()).resolve_definite_grid_lines();
            let start = (lines.start.0 - min_line) as usize;
            let end = (lines.end.0 - min_line) as usize;
            for slot in occupied_tracks[start..end].iter_mut() {
                *slot = true;
            }
        }
    }
    let mut grid_axis_tracks = GridTrackVec::new();
    initialize_grid_tracks(
        &mut grid_axis_tracks,
        grid_axis_counts,
        &style,
        grid_axis.as_abs_naive(),
        auto_repetition_count,
        |track_index| occupied_tracks.get(track_index).copied().unwrap_or(true),
    );
    let mut stacking_axis_tracks: GridTrackVec<GridTrack> = GridTrackVec::new();
    stacking_axis_tracks.push(GridTrack::gutter(LengthPercentage::ZERO));
    stacking_axis_tracks.push(GridTrack::new(MinTrackSizingFunction::AUTO, MaxTrackSizingFunction::AUTO));
    stacking_axis_tracks.push(GridTrack::gutter(LengthPercentage::ZERO));

    drop(style);

    // Definite items get their resolved grid-axis lines; auto items get a provisional placement at the first
    // line (overwritten once they are placed below) so that track indexes can be resolved for every item.
    for (item, placement) in items.iter_mut().zip(placements.iter()) {
        let grid_axis_placement = placement.get(grid_axis.as_abs_naive());
        let grid_axis_lines = if grid_axis_placement.is_definite() {
            grid_axis_placement.resolve_definite_grid_lines()
        } else {
            let span = (grid_axis_placement.indefinite_span() as usize).clamp(1, track_count.max(1)) as u16;
            Line { start: grid_axis_counts.track_to_prev_oz_line(0), end: grid_axis_counts.track_to_prev_oz_line(span) }
        };
        let stacking_axis_lines = Line {
            start: stacking_axis_counts.track_to_prev_oz_line(0),
            end: stacking_axis_counts.track_to_prev_oz_line(1),
        };
        match grid_axis {
            AbstractAxis::Inline => {
                item.column = grid_axis_lines;
                item.row = stacking_axis_lines;
            }
            AbstractAxis::Block => {
                item.row = grid_axis_lines;
                item.column = stacking_axis_lines;
            }
        }
    }
    drop(placements);

    // Baseline alignment works in the grid axis as it does in a grid
    // (https://drafts.csswg.org/css-grid-3/#grid-lanes-baseline-alignment), and Taffy only has horizontal
    // baselines. The shims go in before track sizing so that the tracks grow to fit the aligned items.
    let mut margin_box_baselines: Vec<Option<f32>> = Vec::new();
    if grid_axis == AbstractAxis::Block
        && items.iter().any(|item| item.align_self.keyword == AlignItemsKeyword::Baseline)
    {
        // Whether an item participates depends on whether it crosses an intrinsic or flexible track
        resolve_item_track_indexes(&mut items, col_counts, row_counts);
        determine_if_item_crosses_flexible_or_intrinsic_tracks(&mut items, &stacking_axis_tracks, &grid_axis_tracks);
        margin_box_baselines = measure_margin_box_baselines(tree, &items, inner_node_size);
        shim_baseline_aligned_items(&mut items, &margin_box_baselines, track_count, |item, index| {
            (index < definite_count).then_some((item.row_indexes.start / 2) as usize)
        });
    }

    // Auto-placed items are assumed to be placed at every possible start line for track sizing
    // (https://drafts.csswg.org/css-grid-3/#track-sizing). Rather than copying every item, one virtual item per
    // span group stands in for the group at each start line
    // (https://drafts.csswg.org/css-grid-3/#track-sizing-performance). Virtual items matter if some grid-axis
    // track is intrinsically sized, or while the container's grid-axis size is indefinite if any track uses
    // percentages (treated as auto) or flex units (sized from item contributions in step 5 of track sizing).
    let stacking_axis_lines = Line {
        start: stacking_axis_counts.track_to_prev_oz_line(0),
        end: stacking_axis_counts.track_to_prev_oz_line(1),
    };
    let auto_placed_count = items.len() - definite_count;
    let mut virtual_groups: Vec<ItemGroup> = Vec::new();
    let mut virtual_group_indexes: Vec<usize> = Vec::new();
    let grid_axis_size_indefinite = inner_node_size.get(grid_axis).is_none();
    if track_count > 0
        && grid_axis_tracks.iter().any(|track| {
            track.has_intrinsic_sizing_function()
                || (grid_axis_size_indefinite && (track.uses_percentage() || track.is_flexible()))
        })
    {
        let measure_max_content = track_sizing_uses_max_content_contributions(
            &grid_axis_tracks,
            available_grid_space.get(grid_axis),
            inner_node_size.get(grid_axis),
        );
        virtual_groups =
            collect_item_groups(tree, &mut items[definite_count..], grid_axis, inner_node_size, measure_max_content);
        let mut virtual_items: Vec<GridItem> = Vec::new();
        for (group_index, group) in virtual_groups.iter().enumerate() {
            let span = (group.span as usize).clamp(1, track_count);
            for start in 0..=track_count.saturating_sub(span) {
                if !(start..start + span).all(|track| !grid_axis_tracks[2 * track + 1].is_collapsed) {
                    continue;
                }
                let grid_axis_lines = Line {
                    start: grid_axis_counts.track_to_prev_oz_line(start as u16),
                    end: grid_axis_counts.track_to_prev_oz_line((start + span) as u16),
                };
                let grid_axis_indexes = Line { start: (2 * start) as u16, end: (2 * (start + span)) as u16 };
                virtual_items.push(group.virtual_item(
                    tree,
                    grid_axis,
                    &grid_axis_tracks,
                    grid_axis_lines,
                    grid_axis_indexes,
                    stacking_axis_lines,
                    inner_node_size,
                ));
                virtual_group_indexes.push(group_index);
            }
        }
        // Track sizing takes the definitely placed items and the virtual items as one slice. The virtual items are
        // appended and then exchanged with the auto-placed items that follow the definitely placed ones, which
        // moves as many items as there are virtual items rather than every auto-placed item.
        let virtual_count = virtual_items.len();
        items.reserve_exact(virtual_count);
        items.extend(virtual_items);
        if auto_placed_count >= virtual_count {
            swap_leading_and_trailing_items(&mut items[definite_count..], virtual_count);
        } else {
            // The two runs overlap, and a swap would reorder the virtual items
            items[definite_count..].rotate_left(auto_placed_count);
        }
    }
    let virtual_count = virtual_group_indexes.len();
    let sizing_count = definite_count + virtual_count;

    resolve_item_track_indexes(&mut items, col_counts, row_counts);
    match grid_axis {
        AbstractAxis::Inline => {
            determine_if_item_crosses_flexible_or_intrinsic_tracks(&mut items, &grid_axis_tracks, &stacking_axis_tracks)
        }
        AbstractAxis::Block => {
            determine_if_item_crosses_flexible_or_intrinsic_tracks(&mut items, &stacking_axis_tracks, &grid_axis_tracks)
        }
    }

    // 5. Size the grid-axis tracks from the definitely placed items and the virtual items
    // Items are measured at the stacking-axis content-box size when it is definite, as grid items are measured at
    // their column sizes once those are known
    let stacking_axis_inner_size = inner_node_size.get(stacking_axis);
    let stacking_track_size_estimate: fn(&GridTrack, Option<f32>, &Tree) -> Option<f32> = match stacking_axis_inner_size
    {
        Some(size) => {
            stacking_axis_tracks[1].base_size = size;
            |track, _, _| Some(track.base_size)
        }
        None => |track, parent_size, tree| {
            track.max_track_sizing_function.definite_value(parent_size, |val, basis| tree.calc(val, basis))
        },
    };
    track_sizing_algorithm(
        tree,
        grid_axis,
        inner_min_size.get(grid_axis),
        inner_max_size.get(grid_axis),
        grid_axis_alignment,
        stacking_axis_alignment,
        available_grid_space,
        inner_node_size,
        &mut grid_axis_tracks,
        &mut stacking_axis_tracks,
        &mut items[..sizing_count],
        stacking_track_size_estimate,
        false,
    );
    let track_size_sum = grid_axis_tracks.iter().map(|track| track.base_size).sum::<f32>();

    // The container's grid-axis size is now final
    let resolved_style_size = known_dimensions.or(preferred_size);
    let grid_axis_border_box = resolved_style_size
        .get(grid_axis)
        .unwrap_or(track_size_sum + content_box_inset.grid_axis_sum(grid_axis.as_abs_naive()))
        .maybe_clamp(min_size.get(grid_axis), max_size.get(grid_axis))
        .max(padding_border_size.get(grid_axis));
    let grid_axis_content_box =
        f32_max(0.0, grid_axis_border_box - content_box_inset.grid_axis_sum(grid_axis.as_abs_naive()));
    inner_node_size.set(grid_axis, Some(grid_axis_content_box));

    // Percentage track sizes and gaps resolve against the now-definite content box, so track sizing is re-run once
    // when the container's grid-axis size was indefinite, as the grid algorithm does.
    // Flexible tracks whose flex factors sum to less than one fill only that fraction of the content box, which is
    // narrower than the space they were sized from, so they are also re-run.
    let grid_axis_size_was_indefinite = outer_node_size.get(grid_axis).is_none();
    let has_percentage_track = grid_axis_tracks.iter().any(|track| track.uses_percentage());
    let flex_factor_sum: f32 =
        grid_axis_tracks.iter().filter(|track| track.is_flexible()).map(|track| track.flex_factor()).sum();
    let flexible_tracks_underfill = flex_factor_sum > 0.0 && flex_factor_sum < 1.0;
    if grid_axis_size_was_indefinite && (has_percentage_track || flexible_tracks_underfill) {
        for item in items[..definite_count].iter_mut() {
            item.grid_area_size_cache = None;
            item.min_content_contribution_cache.set(grid_axis, None);
            item.max_content_contribution_cache.set(grid_axis, None);
            item.minimum_contribution_cache.set(grid_axis, None);
        }
        for (item, &group_index) in items[definite_count..sizing_count].iter_mut().zip(virtual_group_indexes.iter()) {
            item.grid_area_size_cache = None;
            let minimum =
                virtual_groups[group_index].resolve_minimum(tree, item, grid_axis, &grid_axis_tracks, inner_node_size);
            item.minimum_contribution_cache.set(grid_axis, Some(minimum));
        }
        track_sizing_algorithm(
            tree,
            grid_axis,
            inner_min_size.get(grid_axis),
            inner_max_size.get(grid_axis),
            grid_axis_alignment,
            stacking_axis_alignment,
            available_grid_space,
            inner_node_size,
            &mut grid_axis_tracks,
            &mut stacking_axis_tracks,
            &mut items[..sizing_count],
            stacking_track_size_estimate,
            false,
        );
    }
    // Only the order of the auto-placed items needs restoring: the virtual items are discarded
    swap_leading_and_trailing_items(&mut items[definite_count..], auto_placed_count.min(virtual_count));
    items.truncate(definite_count + auto_placed_count);
    drop(virtual_groups);
    drop(virtual_group_indexes);

    let only_grid_axis_requested = matches!(
        (inputs.axis, grid_axis),
        (RequestedAxis::Horizontal, AbstractAxis::Inline) | (RequestedAxis::Vertical, AbstractAxis::Block)
    );
    if run_mode == RunMode::ComputeSize && only_grid_axis_requested {
        let mut size = Size::ZERO;
        size.set(grid_axis, grid_axis_border_box);
        return LayoutOutput::from_outer_size(size);
    }

    // Content distribution widens the gutters, and so the grid areas of spanning items, so the tracks are
    // aligned before the items are measured against their grid areas.
    let inline_size_without_scrollbar = f32_max(grid_axis_border_box - padding_border_size.width, 0.0);
    let inline_scrollbar_gutter_for_alignment = f32_min(scrollbar_gutter.x, inline_size_without_scrollbar);
    match grid_axis {
        AbstractAxis::Inline => align_tracks(
            grid_axis_content_box,
            Line {
                start: padding.left + if direction.is_rtl() { inline_scrollbar_gutter_for_alignment } else { 0.0 },
                end: padding.right + if direction.is_rtl() { 0.0 } else { inline_scrollbar_gutter_for_alignment },
            },
            Line { start: border.left, end: border.right },
            &mut grid_axis_tracks,
            grid_axis_alignment,
            direction.is_rtl(),
        ),
        AbstractAxis::Block => align_tracks(
            grid_axis_content_box,
            Line { start: padding.top, end: padding.bottom },
            Line { start: border.top, end: border.bottom },
            &mut grid_axis_tracks,
            grid_axis_alignment,
            false,
        ),
    }

    // 6. Place items along the stacking axis
    // Each item is measured as it is placed: https://drafts.csswg.org/css-grid-3/#grid-lanes-layout-algorithm
    let tie_threshold = fit_tolerance.resolve_or_zero(Some(grid_axis_content_box), |val, basis| tree.calc(val, basis));
    let grid_axis_reversed = grid_axis == AbstractAxis::Inline && direction.is_rtl();
    let mut track_states: Vec<TrackState> = Vec::with_capacity(track_count);
    let mut dense_openings: Vec<(usize, f32)> = Vec::new();
    let mut span_positions: Vec<(usize, f32)> = Vec::new();
    let mut span_window: Vec<usize> = Vec::new();
    let mut lane_placements: Vec<LanePlacement> = Vec::with_capacity(items.len());
    // Items are placed in document order (the definite-first order of `items` only serves track sizing)
    let mut document_order: Vec<usize> = (0..items.len()).collect();
    document_order.sort_unstable_by_key(|&index| items[index].source_order);
    // Percentages that resolve against the container's width are treated as `auto` while that width is being
    // determined from the items, and then resolve against it. So if any item has such a percentage, the items
    // are placed a second time once a horizontal stacking axis has been sized. (A percentage of an indefinite
    // height stays `auto`.)
    let stacking_axis_size_was_indefinite = inner_node_size.get(stacking_axis).is_none();
    let mut resolved_container_size: Option<(Size<f32>, f32)> = None;
    let (stacking_range_end, container_border_box, stacking_axis_content_box) = loop {
        let stacking_gap =
            stacking_gap_style.resolve_or_zero(inner_node_size.get(stacking_axis), |val, basis| tree.calc(val, basis));
        track_states.clear();
        track_states.resize_with(track_count, || TrackState {
            running_position: 0.0,
            last_item: None,
            skipped: Vec::new(),
            largest_skipped: Vec::new(),
            search_bounds: Vec::new(),
        });
        dense_openings.clear();
        lane_placements.clear();
        lane_placements.resize(
            items.len(),
            LanePlacement { start_track: 0, span: 0, position: 0.0, outer_size: 0.0, alignment_space: f32::INFINITY },
        );
        let mut cursor: usize = 0;
        let mut stacking_range_end: f32 = 0.0;
        for &index in document_order.iter() {
            let item = &mut items[index];
            let is_definite = index < definite_count;
            let indexes = item.placement_indexes(grid_axis);
            let span = ((indexes.end - indexes.start) / 2) as usize;
            let mut start_track = if is_definite {
                (indexes.start / 2) as usize
            } else {
                // Candidate start lines are those within the tie threshold of the lowest running position
                // whose tracks are not collapsed; the first candidate at or after the cursor wins,
                // otherwise the first candidate.
                uncollapsed_span_positions(
                    &track_states,
                    &grid_axis_tracks,
                    span,
                    &mut span_positions,
                    &mut span_window,
                );
                let lowest = span_positions.iter().map(|&(_, position)| position).fold(f32::INFINITY, f32_min);
                let mut candidates = span_positions
                    .iter()
                    .filter(|&&(_, position)| position <= lowest + tie_threshold)
                    .map(|&(start, _)| start);
                let first_candidate = candidates.next().unwrap_or(0);
                let start = if first_candidate >= cursor {
                    first_candidate
                } else {
                    candidates.find(|&start| start >= cursor).unwrap_or(first_candidate)
                };
                set_item_grid_axis_lines(item, grid_axis, grid_axis_counts, start, span);
                start
            };
            let mut position = max_running_position(&track_states, start_track, span);

            // The item's containing block is its grid area in the grid axis and the container's content box in the stacking axis
            let mut grid_area_size = inner_node_size;
            let grid_axis_area = grid_axis_area(&grid_axis_tracks, start_track, span, grid_axis_reversed);
            grid_area_size.set(grid_axis, Some(grid_axis_area.end - grid_axis_area.start));
            let margins = item.margins_axis_sums_with_baseline_shims(grid_area_size.width, tree);
            let margin_box_size = item.max_content_contribution(stacking_axis, tree, grid_area_size, grid_area_size)
                + margins.get(stacking_axis);
            let outer_size = f32_max(0.0, margin_box_size);
            // A negative margin box eats into the gap that follows it, as in Chrome. (The spec floors the outer
            // size at zero before adding the gap.)
            let extent = f32_max(0.0, margin_box_size + stacking_gap);

            // Dense packing backfills a skipped space of the same track size instead, leaving the cursor as it
            // was while updating any open-end track's running position (step 4 of
            // https://drafts.csswg.org/css-grid-3/#grid-lanes-layout-algorithm)
            let backfill = if dense {
                find_dense_placement(
                    &mut track_states,
                    &grid_axis_tracks,
                    start_track,
                    span,
                    is_definite,
                    extent,
                    position,
                    tie_threshold,
                    &mut dense_openings,
                )
            } else {
                None
            };
            let mut alignment_space = f32::INFINITY;
            match backfill {
                Some((dense_start, dense_position)) => {
                    if dense_start != start_track {
                        set_item_grid_axis_lines(item, grid_axis, grid_axis_counts, dense_start, span);
                    }
                    for track in &mut track_states[dense_start..dense_start + span] {
                        match track.occupy(dense_position, extent, index) {
                            OccupyOutcome::Skipped { item_above, below_end } => {
                                close_alignment_space(&mut lane_placements, item_above, dense_position, stacking_gap);
                                let space =
                                    below_end.map_or(0.0, |end| end - stacking_gap - (dense_position + outer_size));
                                alignment_space = f32_min(alignment_space, space);
                            }
                            OccupyOutcome::OpenEnd { item_above } => {
                                close_alignment_space(&mut lane_placements, item_above, dense_position, stacking_gap);
                            }
                        }
                    }
                    start_track = dense_start;
                    position = dense_position;
                }
                None => {
                    if !is_definite {
                        cursor = start_track + span;
                    }
                    let new_position = position + extent;
                    for track in &mut track_states[start_track..start_track + span] {
                        let previous = track.place(position, new_position, index, dense);
                        close_alignment_space(&mut lane_placements, previous, position, stacking_gap);
                    }
                }
            }
            stacking_range_end = f32_max(stacking_range_end, position + outer_size);
            lane_placements[index] = LanePlacement { start_track, span, position, outer_size, alignment_space };
        }

        if let Some((container_border_box, stacking_axis_content_box)) = resolved_container_size {
            break (stacking_range_end, container_border_box, stacking_axis_content_box);
        }

        // 7. Resolve the container's stacking-axis size
        // When indefinite, this is the stacking range: https://drafts.csswg.org/css-grid-3/#intrinsic-sizes
        let stacking_axis_border_box = resolved_style_size
            .get(stacking_axis)
            .unwrap_or(stacking_range_end + content_box_inset.grid_axis_sum(stacking_axis.as_abs_naive()))
            .maybe_clamp(min_size.get(stacking_axis), max_size.get(stacking_axis))
            .max(padding_border_size.get(stacking_axis));
        let mut container_border_box = Size::ZERO;
        container_border_box.set(grid_axis, grid_axis_border_box);
        container_border_box.set(stacking_axis, stacking_axis_border_box);
        if run_mode == RunMode::ComputeSize {
            return LayoutOutput::from_outer_size(container_border_box);
        }
        let stacking_axis_content_box =
            f32_max(0.0, stacking_axis_border_box - content_box_inset.grid_axis_sum(stacking_axis.as_abs_naive()));

        let needs_second_pass = stacking_axis_size_was_indefinite
            && stacking_axis == AbstractAxis::Inline
            && (stacking_gap_style.into_raw().uses_percentage() || items.iter().any(inline_size_uses_percentage));
        if !needs_second_pass {
            break (stacking_range_end, container_border_box, stacking_axis_content_box);
        }
        resolved_container_size = Some((container_border_box, stacking_axis_content_box));
        inner_node_size.set(stacking_axis, Some(stacking_axis_content_box));
    };
    inner_node_size.set(stacking_axis, Some(stacking_axis_content_box));
    // The last item in each track may align into the space up to the content box end
    // (https://drafts.csswg.org/css-grid-3/#stacking-self-alignment)
    for item_index in track_states.into_iter().filter_map(|track| track.last_item) {
        let lane = &mut lane_placements[item_index];
        lane.alignment_space =
            f32_min(lane.alignment_space, stacking_axis_content_box - (lane.position + lane.outer_size));
    }
    // Now that every item has a track, its baseline is shared with the items of that track only
    if !margin_box_baselines.is_empty() {
        shim_baseline_aligned_items(&mut items, &margin_box_baselines, track_count, |_, index| {
            Some(lane_placements[index].start_track)
        });
    }
    // Content distribution moves the stacking range as a whole
    // (https://drafts.csswg.org/css-grid-3/#stacking-content-alignment)
    let stacking_free_space = stacking_axis_content_box - stacking_range_end;
    let stacking_free_space = if stacking_axis_alignment.safety == AlignmentSafety::Safe {
        f32_max(0.0, stacking_free_space)
    } else {
        stacking_free_space
    };
    let stacking_content_offset = match stacking_axis_alignment.keyword {
        AlignContentKeyword::Center | AlignContentKeyword::SpaceAround | AlignContentKeyword::SpaceEvenly => {
            stacking_free_space / 2.0
        }
        AlignContentKeyword::End | AlignContentKeyword::FlexEnd => stacking_free_space,
        AlignContentKeyword::Normal
        | AlignContentKeyword::Start
        | AlignContentKeyword::FlexStart
        | AlignContentKeyword::Stretch
        | AlignContentKeyword::SpaceBetween => 0.0,
    };

    // 8. Position the items
    // Items stack from the content box's start edge; a horizontal stacking axis follows the container's direction.
    // In RTL, Taffy places the vertical scrollbar gutter on the physical left, so the physical right content
    // edge is `width - border.right - padding.right`.
    let stacking_reversed = stacking_axis == AbstractAxis::Inline && direction.is_rtl();
    let stacking_origin = match stacking_axis {
        AbstractAxis::Block => border.top + padding.top + stacking_content_offset,
        AbstractAxis::Inline if stacking_reversed => {
            container_border_box.width - border.right - padding.right - stacking_content_offset
        }
        AbstractAxis::Inline => border.left + padding.left + stacking_content_offset,
    };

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

    #[cfg_attr(not(feature = "content_size"), allow(unused_mut))]
    let mut item_overflow_rect = Rect::ZERO;
    let mut oof_candidates = OofCandidates::new();
    let container_alignment_styles = InBothAbsAxis { horizontal: justify_items, vertical: align_items };
    // `normal` self-alignment behaves as `start` in the stacking axis
    // (https://drafts.csswg.org/css-grid-3/#stacking-self-alignment), not as `stretch`
    let normal_as_start = InBothAbsAxis {
        horizontal: stacking_axis == AbstractAxis::Inline,
        vertical: stacking_axis == AbstractAxis::Block,
    };
    let stacking_containing_block_size = if stacking_axis == AbstractAxis::Block && stacking_axis_size_was_indefinite {
        None
    } else {
        Some(stacking_axis_content_box)
    };
    for (order, &index) in document_order.iter().enumerate() {
        let item = &mut items[index];
        let lane = &lane_placements[index];
        let grid_axis_area = grid_axis_area(&grid_axis_tracks, lane.start_track, lane.span, grid_axis_reversed);
        // The stacking-axis alignment container is the item's margin box plus the free space after it
        // (https://drafts.csswg.org/css-grid-3/#stacking-self-alignment)
        let stacking_extent = lane.outer_size + f32_max(0.0, lane.alignment_space);
        let stacking_axis_area = if stacking_reversed {
            Line { start: stacking_origin - lane.position - stacking_extent, end: stacking_origin - lane.position }
        } else {
            Line { start: stacking_origin + lane.position, end: stacking_origin + lane.position + stacking_extent }
        };
        // The item's containing block is its grid area in the grid axis and the container's content box in the stacking axis
        let mut containing_block_size = Size::NONE;
        containing_block_size.set(grid_axis, Some(grid_axis_area.end - grid_axis_area.start));
        containing_block_size.set(stacking_axis, stacking_containing_block_size);
        let grid_area = match grid_axis {
            AbstractAxis::Inline => Rect {
                left: grid_axis_area.start,
                right: grid_axis_area.end,
                top: stacking_axis_area.start,
                bottom: stacking_axis_area.end,
            },
            AbstractAxis::Block => Rect {
                left: stacking_axis_area.start,
                right: stacking_axis_area.end,
                top: grid_axis_area.start,
                bottom: grid_axis_area.end,
            },
        };
        #[cfg_attr(not(feature = "content_size"), allow(unused_variables))]
        let (overflow_contribution, y_position, height, baseline) = align_and_position_item(
            tree,
            item.node,
            order as u32,
            grid_area,
            containing_block_size,
            container_alignment_styles,
            normal_as_start,
            item.baseline_shim,
            direction,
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

    // 9. Build detailed grid lanes info and collect hidden and absolutely positioned children
    let (tracks, areas) = match grid_axis {
        AbstractAxis::Inline => {
            let mut detailed_column_line_names = name_resolver.detailed_line_names(AbsoluteAxis::Horizontal);
            let mut unused_row_line_names = GridLineNames::default();
            let areas = name_resolver
                .populate_detailed_line_resolvers(&mut unused_row_line_names, &mut detailed_column_line_names);
            (
                DetailedGridTracksInfo::from_grid_tracks_and_track_count(
                    grid_axis_counts,
                    grid_axis_tracks,
                    detailed_column_line_names,
                ),
                areas,
            )
        }
        AbstractAxis::Block => {
            let mut detailed_row_line_names = name_resolver.detailed_line_names(AbsoluteAxis::Vertical);
            let mut unused_column_line_names = GridLineNames::default();
            let areas = name_resolver
                .populate_detailed_line_resolvers(&mut detailed_row_line_names, &mut unused_column_line_names);
            (
                DetailedGridTracksInfo::from_grid_tracks_and_track_count(
                    grid_axis_counts,
                    grid_axis_tracks,
                    detailed_row_line_names,
                ),
                areas,
            )
        }
    };
    let detailed_grid_lanes_info = DetailedGridLanesInfo {
        grid_axis: grid_axis.as_abs_naive(),
        tracks,
        items: document_order
            .iter()
            .map(|&index| DetailedGridLanesItemInfo::from_grid_item(&items[index], grid_axis))
            .collect(),
        areas,
    };
    let padding_box = Rect {
        left: padding_box_inset.left,
        right: container_border_box.width - padding_box_inset.right,
        top: padding_box_inset.top,
        bottom: container_border_box.height - padding_box_inset.bottom,
    };

    let mut order = items.len() as u32;
    let mut in_flow_sources = document_order.iter().copied().peekable();
    (0..child_count).for_each(|index| {
        if let Some(item_index) = in_flow_sources.next_if(|&i| items[i].source_order as usize == index) {
            oof_candidates.append(&mut items[item_index].oof_candidates);
            return;
        }

        let child = tree.get_child_id(node, index);
        let child_style = tree.get_grid_child_style(child);

        if child_style.box_generation_mode() == BoxGenerationMode::None {
            drop(child_style);
            tree.set_unrounded_layout(child, &Layout::with_order(order));
            tree.perform_child_layout(child, Size::NONE, Size::NONE, Size::MAX_CONTENT, Line::FALSE);
            order += 1;
            return;
        }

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

            let area = if containing_block_claims.for_position(position) {
                detailed_grid_lanes_info.resolve_absolute_grid_area(
                    child_style.grid_row(),
                    child_style.grid_column(),
                    direction,
                    padding_box,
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

    // Store the detailed grid lanes info before the out-of-flow positioning pass so that the pass can
    // resolve the grid areas of out-of-flow boxes whose containing block is this container
    tree.set_detailed_grid_lanes_info(node, detailed_grid_lanes_info);

    let absolute_position_area = container_border_box - padding_box_inset.sum_axes();
    let absolute_position_offset = Point { x: padding_box_inset.left, y: padding_box_inset.top };
    let oof_positioning_area =
        Some(OofPositioningArea { size: absolute_position_area, offset: absolute_position_offset });

    #[cfg(feature = "content_size")]
    let scrollable_overflow_rect = {
        let client_width = f32_max(container_border_box.width - border.horizontal_axis_sum() - scrollbar_gutter.x, 0.0);
        let overflow_rect = if is_scroll_container {
            item_overflow_rect.union(Rect {
                left: if direction.is_rtl() { f32_min(client_width - padding.left, 0.0) } else { 0.0 },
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

    // https://drafts.csswg.org/css-grid-3/#grid-lanes-baseline-alignment
    let container_baseline = if contain.suppresses_baseline() || items.is_empty() {
        None
    } else if grid_axis == AbstractAxis::Block {
        // As for a grid: a baseline-aligned item of the first occupied row, or else that row's first item
        let first_row = items.iter().map(|item| item.row_indexes.start).min().unwrap();
        let mut first_row_items =
            document_order.iter().map(|&index| &items[index]).filter(|item| item.row_indexes.start == first_row);
        let first_item = first_row_items.next().unwrap();
        let item = if first_item.participates_in_baseline_alignment() {
            first_item
        } else {
            first_row_items.find(|item| item.participates_in_baseline_alignment()).unwrap_or(first_item)
        };
        Some(item.y_position + item.baseline.unwrap_or(item.height))
    } else {
        // The highest baseline among the items placed first in each track. Only if none of those items has
        // a baseline is one synthesized from their bottom edges.
        let mut first_items: Vec<Option<usize>> = Vec::with_capacity(track_count);
        first_items.resize(track_count, None);
        for &index in document_order.iter() {
            let lane = &lane_placements[index];
            for first_item in &mut first_items[lane.start_track..lane.start_track + lane.span] {
                if first_item.is_none_or(|first| lane.position < lane_placements[first].position) {
                    *first_item = Some(index);
                }
            }
        }
        let mut baseline = f32::INFINITY;
        let mut synthesized_baseline = f32::INFINITY;
        for item in first_items.into_iter().flatten().map(|index| &items[index]) {
            match item.baseline {
                Some(item_baseline) => baseline = f32_min(baseline, item.y_position + item_baseline),
                None => synthesized_baseline = f32_min(synthesized_baseline, item.y_position + item.height),
            }
        }
        Some(if baseline.is_finite() { baseline } else { synthesized_baseline })
    };

    let mut output = LayoutOutput::from_sizes_and_baselines(
        container_border_box,
        scrollable_overflow_rect,
        Baselines::from_first(container_baseline),
    );
    output.oof_candidates = oof_candidates;
    output.oof_positioning_area = oof_positioning_area;
    output
}
