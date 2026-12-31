//! Support for subgrids: grids that adopt the tracks of their parent grid in one or both axes
//! <https://www.w3.org/TR/css-grid-2/#subgrids>
use super::placement::{compute_explicit_track_counts, place_grid};
use super::track_sizing::{compute_alignment_gutter_adjustment, resolve_item_baselines, track_sizing_algorithm};
use super::types::{
    GridItem, GridTrack, LiftedItem, NamedLineResolver, OriginZeroLine, PlacedGrid, SubgridLines,
    fixed_subgrid_line_count, update_item_contributions,
};
use super::{GridContainerConstants, compute_container_constants};
use crate::geometry::{AbstractAxis, InBothAbsAxis, Line, Size};
use crate::style::{
    AlignContent, AvailableSpace, CalcHandle, Contain, GenericGridLineNameComponent, GenericGridTemplate,
    OriginZeroGridPlacement,
};
use crate::sys::Vec;
use crate::tree::{
    Layout, LayoutInput, LayoutOutput, LayoutPartialTree, LayoutPartialTreeExt, NodeId, RequestedAxis, RunMode,
    SizingMode, TraversePartialTree,
};
use crate::util::sys::f32_max;
use crate::util::{MaybeMath, ResolveOrZero};
use crate::{CheapCloneStr, GridAreaAxis, GridContainerStyle, GridItemStyle, LayoutGridContainer};

/// A grid item which is a subgrid
#[derive(Debug, Clone, Copy)]
pub(super) struct SubgridItem {
    /// The index of the item in its parent grid's `items`
    pub item_index: usize,
    /// Which of the subgrid's axes are subgridded
    pub axes: InBothAbsAxis<bool>,
    /// The index of the subgrid in the nest
    pub nest_index: usize,
}

/// How a subgrid is attached to its parent grid
pub(super) struct SubgridAttachment<'a, S: CheapCloneStr> {
    /// The parent grid
    pub parent: NodeId,
    /// The parent grid's line names
    pub parent_names: &'a NamedLineResolver<S>,
    /// The lines of the parent grid that the subgrid spans, in each axis that is subgridded
    pub lines: InBothAbsAxis<Option<SubgridLines>>,
}

impl<S: CheapCloneStr> SubgridAttachment<'_, S> {
    /// The number of tracks that the subgrid adopts from its parent in each subgridded axis
    pub(super) fn adopted_track_counts(&self) -> InBothAbsAxis<Option<u16>> {
        InBothAbsAxis {
            horizontal: self.lines.horizontal.map(|lines| lines.track_count()),
            vertical: self.lines.vertical.map(|lines| lines.track_count()),
        }
    }

    /// Set up the subgrid's name resolver for its subgridded axes
    pub(super) fn inherit_line_names<Tree: LayoutGridContainer<CustomIdent = S>>(
        &self,
        tree: &Tree,
        style: &Tree::GridContainerStyle<'_>,
        name_resolver: &mut NamedLineResolver<S>,
    ) {
        let parent_style = tree.get_grid_container_style(self.parent);
        for (axis, lines) in [(GridAreaAxis::Column, self.lines.horizontal), (GridAreaAxis::Row, self.lines.vertical)] {
            if let Some(lines) = lines {
                let parent_areas = parent_style.grid_template_areas().into_iter().flatten();
                name_resolver.subgrid_axis(style, axis, lines, self.parent_names, parent_areas);
            }
        }
    }
}

/// Which axes of a grid item are subgridded.
///
/// A box that is forced to establish an independent formatting context can't be a subgrid. Out-of-flow boxes can't be
/// either, but they are never grid items here.
///
/// <https://www.w3.org/TR/css-grid-2/#subgrid-listing>
pub(super) fn subgridded_axes(style: &impl GridItemStyle) -> InBothAbsAxis<bool> {
    let horizontal = style.columns_are_subgridded();
    let vertical = style.rows_are_subgridded();
    let is_eligible = (horizontal || vertical) && !style.contain().intersects(Contain::CONTENT);
    InBothAbsAxis { horizontal: is_eligible && horizontal, vertical: is_eligible && vertical }
}

/// If a subgrid's placement in a subgridded axis doesn't specify a span, then it spans enough tracks for each of the
/// lines in its `<line-name-list>`
///
/// <https://www.w3.org/TR/css-grid-2/#subgrid-span>
pub(super) fn automatic_subgrid_span<TrackList, Names, NameSets: ExactSizeIterator>(
    placement: Line<OriginZeroGridPlacement>,
    template: GenericGridTemplate<TrackList, impl Iterator<Item = GenericGridLineNameComponent<Names, NameSets>>>,
) -> Line<OriginZeroGridPlacement> {
    use OriginZeroGridPlacement as GP;
    let GenericGridTemplate::Subgrid(names) = template else { return placement };
    let span = || {
        let track_count = fixed_subgrid_line_count(names).saturating_sub(1);
        GP::Span(track_count.clamp(1, super::MAX_GRID_TRACKS as u32) as u16)
    };
    match placement {
        Line { start: GP::Auto, end: GP::Auto } => Line { start: span(), end: GP::Auto },
        Line { start: GP::Auto, end: end @ GP::Line(_) } => Line { start: span(), end },
        Line { start: start @ GP::Line(_), end: GP::Auto } => Line { start, end: span() },
        explicit => explicit,
    }
}

/// Both axes, in the order that they are sized
const AXES: [AbstractAxis; 2] = [AbstractAxis::Inline, AbstractAxis::Block];

/// A subgrid somewhere below the outermost grid of a nest
struct NestedSubgrid<S: CheapCloneStr> {
    /// The subgrid's node
    node: NodeId,
    /// The index of the subgrid's parent in the nest, or `None` if its parent is the outermost grid
    parent: Option<usize>,
    /// The index of the subgrid in its parent grid's `items`
    item_index: usize,
    /// The lines of the parent grid that the subgrid spans, in each axis that is subgridded
    lines: InBothAbsAxis<Option<SubgridLines>>,
    /// The subgrid's box and constraints, given as much of `area` and `size` as is known
    constants: GridContainerConstants,
    /// The subgrid's placed items and its tracks
    grid: PlacedGrid<S>,
    /// The subgrid's gutters. In a subgridded axis, `None` means that it has the same gutters as its parent.
    own_gap: Size<Option<f32>>,
    /// The subgrid's used gutters, before its ancestors distribute any free space between their tracks
    gap: Size<f32>,
    /// Half of the difference between the subgrid's gutters and its parent's, in each subgridded axis
    gutter_margin: Size<f32>,
    /// The subgrid's margin, border, padding and scrollbar gutter at each edge
    edges: Size<Line<f32>>,
    /// The size of the subgrid's grid area, in each axis that has been sized
    area: Size<Option<f32>>,
    /// The subgrid's border-box size, in each axis that has been sized
    size: Size<Option<f32>>,
    /// The results of measuring the subgrid in the axis that is being sized. Only valid until the other axis changes.
    measurements: Vec<(LayoutInput, f32)>,
}

impl<S: CheapCloneStr> NestedSubgrid<S> {
    /// The lines of the parent grid that the subgrid spans, if it is subgridded in the given axis
    fn lines(&self, axis: AbstractAxis) -> Option<SubgridLines> {
        self.lines.get(axis.as_abs_naive())
    }
}

/// The subgrids below a grid that isn't a subgrid itself (the "outermost grid"), at any depth.
///
/// All of the grids in a nest are sized together, first the columns of every grid and then the rows. In each axis,
/// each grid either adopts its tracks from its parent or sizes its own tracks (it "owns" the axis). Items contribute
/// to the tracks of the closest ancestor that owns the axis.
///
/// The outermost grid itself is not stored in the nest, but passed to each method as `top`. Where a grid is identified
/// by an index, `None` stands for the outermost grid.
pub(super) struct Nest<S: CheapCloneStr> {
    /// The outermost grid
    top_node: NodeId,
    /// The outermost grid's gutters
    top_gap: Size<f32>,
    /// The subgrids. Each subgrid comes after its parent.
    subgrids: Vec<NestedSubgrid<S>>,
    /// The node and index of each subgrid, sorted by node
    indexes_by_node: Vec<(NodeId, usize)>,
    /// The axis that is being sized
    current_axis: AbstractAxis,
    /// Whether the tracks have been sized in each axis. If not, only the sizes of fixed tracks are known.
    is_sized: Size<bool>,
    /// The size of the outermost grid's content box that the subgrids' tracks and sizes are up to date with
    finalized_for: Size<Option<f32>>,
    /// Whether the grids' `nest_items` have been collected
    has_collected_items: bool,
    /// Set while subgrids are being placed again
    is_placing: bool,
}

impl<S: CheapCloneStr> Nest<S> {
    /// Collect every subgrid below `top`, and place their items
    pub(super) fn new<Tree: LayoutGridContainer<CustomIdent = S>>(
        tree: &Tree,
        top_node: NodeId,
        top: &mut PlacedGrid<S>,
        top_constants: &GridContainerConstants,
    ) -> Self {
        let mut subgrids = Vec::new();
        collect_children(tree, top_node, None, top, top_constants, &mut subgrids);
        let mut index = 0;
        while index < subgrids.len() {
            let mut children = Vec::new();
            let first_child = subgrids.len();
            let NestedSubgrid { node, grid, constants, .. } = &mut subgrids[index];
            collect_children(tree, *node, Some((index, first_child)), grid, constants, &mut children);
            subgrids.append(&mut children);
            index += 1;
        }

        let mut indexes_by_node: Vec<_> =
            subgrids.iter().enumerate().map(|(index, subgrid)| (subgrid.node, index)).collect();
        indexes_by_node.sort_unstable_by_key(|&(node, _)| u64::from(node));

        Self {
            top_node,
            top_gap: Size::ZERO,
            subgrids,
            indexes_by_node,
            current_axis: AbstractAxis::Inline,
            is_sized: Size { width: false, height: false },
            finalized_for: Size::NONE,
            has_collected_items: false,
            is_placing: false,
        }
    }

    /// Whether the outermost grid has no subgrids
    #[inline(always)]
    pub(super) fn is_empty(&self) -> bool {
        self.subgrids.is_empty()
    }

    /// The context for the final layout of a subgrid
    pub(super) fn context(&mut self, index: usize) -> SubgridContext<'_, S> {
        SubgridContext { nest: self, index }
    }

    /// Size the outermost grid's tracks in the given axis. The subgrids' tracks are measured but not updated.
    #[inline(never)]
    pub(super) fn size_axis<Tree: LayoutGridContainer<CustomIdent = S>>(
        &mut self,
        tree: &mut Tree,
        top: &mut PlacedGrid<S>,
        axis: AbstractAxis,
        constants: &GridContainerConstants,
        inner_node_size: Size<Option<f32>>,
    ) {
        self.top_gap = resolve_gap(tree, self.top_node, inner_node_size);
        self.finalized_for.set(axis, None);
        self.start_axis(tree, top, axis, inner_node_size);
        self.size_tracks(tree, top, axis, constants, inner_node_size);
    }

    /// Size the subgrids' tracks and boxes in the given axis, now that the outermost grid's tracks have been sized
    #[inline(never)]
    pub(super) fn finalize_axis<Tree: LayoutGridContainer<CustomIdent = S>>(
        &mut self,
        tree: &mut Tree,
        top: &mut PlacedGrid<S>,
        axis: AbstractAxis,
        top_constants: &GridContainerConstants,
        top_content_box_size: Option<f32>,
    ) {
        if top_content_box_size.is_some() && self.finalized_for.get(axis) == top_content_box_size {
            return;
        }
        self.finalized_for.set(axis, top_content_box_size);
        self.is_sized.set(axis, true);
        distribute_free_space(top, axis, top_constants, top_content_box_size);
        for index in 0..self.subgrids.len() {
            self.finalize_subgrid(tree, top, index, axis);
        }
        // The rows were sized for the previous column widths
        if axis == AbstractAxis::Inline {
            self.finalized_for.height = None;
        }
    }

    /// Recompute the contributions of the items in the nest that cross intrinsically sized tracks in the given axis,
    /// now that both axes have been sized. Returns whether any of them changed.
    #[inline(never)]
    pub(super) fn update_contributions<Tree: LayoutGridContainer<CustomIdent = S>>(
        &mut self,
        tree: &mut Tree,
        top: &mut PlacedGrid<S>,
        axis: AbstractAxis,
        top_inner_node_size: Size<Option<f32>>,
    ) -> bool {
        self.current_axis = axis;
        self.subgrids.iter_mut().for_each(|subgrid| subgrid.measurements.clear());
        self.refresh_items(tree, top, axis, false);

        // Measuring a subgrid overwrites its items' contributions, so inner subgrids need to go first
        let mut any_changed = false;
        for index in (0..self.subgrids.len()).rev() {
            if self.subgrids[index].lines(axis).is_none() {
                let mut grid = core::mem::take(&mut self.subgrids[index].grid);
                let inner_node_size = self.subgrids[index].constants.inner_node_size;
                any_changed |= self.update_grid_contributions(tree, &mut grid, axis, inner_node_size);
                self.subgrids[index].grid = grid;
            }
        }
        any_changed | self.update_grid_contributions(tree, top, axis, top_inner_node_size)
    }

    /// Recompute the contributions of the items that contribute to the tracks of `grid`
    fn update_grid_contributions<Tree: LayoutGridContainer<CustomIdent = S>>(
        &mut self,
        tree: &mut Tree,
        grid: &mut PlacedGrid<S>,
        axis: AbstractAxis,
        inner_node_size: Size<Option<f32>>,
    ) -> bool {
        let mut items = core::mem::take(grid.nest_items_mut(axis));
        let any_changed = update_item_contributions(
            &mut NestTree { tree, nest: self },
            axis,
            grid.tracks(axis),
            grid.tracks(axis.other()),
            &mut items,
            inner_node_size,
        );
        *grid.nest_items_mut(axis) = items;
        any_changed
    }

    /// The outermost grid or a subgrid
    fn grid<'a>(&'a self, top: &'a PlacedGrid<S>, index: Option<usize>) -> &'a PlacedGrid<S> {
        match index {
            Some(index) => &self.subgrids[index].grid,
            None => top,
        }
    }

    /// The outermost grid or a subgrid
    fn grid_mut<'a>(&'a mut self, top: &'a mut PlacedGrid<S>, index: Option<usize>) -> &'a mut PlacedGrid<S> {
        match index {
            Some(index) => &mut self.subgrids[index].grid,
            None => top,
        }
    }

    /// The indexes of every grid in the nest
    fn grid_indexes(&self) -> impl Iterator<Item = Option<usize>> + use<S> {
        core::iter::once(None).chain((0..self.subgrids.len()).map(Some))
    }

    /// Whether a grid sizes its own tracks in the given axis
    fn owns_axis(&self, index: Option<usize>, axis: AbstractAxis) -> bool {
        index.is_none_or(|index| self.subgrids[index].lines(axis).is_none())
    }

    /// Bring everything that sizing the given axis depends on up to date
    fn start_axis<Tree: LayoutGridContainer<CustomIdent = S>>(
        &mut self,
        tree: &mut Tree,
        top: &mut PlacedGrid<S>,
        axis: AbstractAxis,
        top_inner_node_size: Size<Option<f32>>,
    ) {
        self.current_axis = axis;
        for index in 0..self.subgrids.len() {
            self.subgrids[index].size.set(axis, None);
            self.subgrids[index].measurements.clear();
            self.update_box(tree, top, index);
            if !self.is_sized.get(axis.other()) {
                self.adopt_fixed_tracks(tree, top, index, axis.other());
            }
        }
        if !self.has_collected_items {
            self.has_collected_items = true;
            for index in self.grid_indexes() {
                self.resolve_baselines(tree, top, index, top_inner_node_size);
            }
            self.collect_items(top);
        }
        self.refresh_items(tree, top, axis, true);
    }

    /// Shim the baseline-aligned items of a grid. Items are only aligned with items of the same grid.
    /// TODO: Support baseline alignment between items of different grids
    fn resolve_baselines<Tree: LayoutGridContainer<CustomIdent = S>>(
        &mut self,
        tree: &mut Tree,
        top: &mut PlacedGrid<S>,
        index: Option<usize>,
        top_inner_node_size: Size<Option<f32>>,
    ) {
        if self.grid(top, index).has_baseline_aligned_item {
            let inner_node_size =
                index.map_or(top_inner_node_size, |index| self.subgrids[index].constants.inner_node_size);
            let mut items = core::mem::take(&mut self.grid_mut(top, index).items);
            resolve_item_baselines(tree, AbstractAxis::Inline, &mut items, inner_node_size);
            self.grid_mut(top, index).items = items;
        }
    }

    /// Resolve a subgrid's box, given what is known about the size of its grid area
    fn update_box<Tree: LayoutGridContainer<CustomIdent = S>>(
        &mut self,
        tree: &mut Tree,
        top: &PlacedGrid<S>,
        index: usize,
    ) {
        let NestedSubgrid { node, parent, item_index, mut area, size, .. } = self.subgrids[index];
        let parent_grid = self.grid(top, parent);
        let item = &parent_grid.items[item_index];
        // The subgrid's aspect ratio can transfer the height of its rows to its columns, which are sized first
        if area.height.is_none() && item.subgridded_axes.vertical {
            let rows = &parent_grid.rows[item.track_range_excluding_lines(AbstractAxis::Block)];
            area.height = self.fixed_size(tree, parent, rows, AbstractAxis::Block);
        }
        let mut inputs = item.layout_input(tree, area);
        inputs.known_dimensions = size.or(inputs.known_dimensions);
        let margin = item.margin.resolve_or_zero(area.width, |val, basis| tree.calc(val, basis));
        let constants = self.compute_constants(tree, index, inputs);

        let inset = constants.content_box_inset;
        let (left, right) = (margin.left + inset.left, margin.right + inset.right);
        let edges = Size {
            width: if constants.direction.is_rtl() {
                Line { start: right, end: left }
            } else {
                Line { start: left, end: right }
            },
            height: Line { start: margin.top + inset.top, end: margin.bottom + inset.bottom },
        };

        let gap_style = tree.get_grid_container_style(node).gap();
        let gap = resolve_gap(tree, node, constants.inner_node_size);
        let parent_gap = parent.map_or(self.top_gap, |parent| self.subgrids[parent].gap);
        let subgrid = &mut self.subgrids[index];
        for axis in AXES {
            let is_adopted = subgrid.lines(axis).is_some() && gap_style.get(axis).is_none();
            let own_gap = (!is_adopted).then_some(gap.get(axis));
            let used_gap = own_gap.unwrap_or(parent_gap.get(axis));
            subgrid.own_gap.set(axis, own_gap);
            subgrid.gap.set(axis, used_gap);
            subgrid.gutter_margin.set(axis, (used_gap - parent_gap.get(axis)) / 2.0);
        }
        subgrid.edges = edges;
        subgrid.constants = constants;
    }

    /// Resolve a subgrid's styles against layout inputs, ignoring those that don't apply in its subgridded axes
    fn compute_constants<Tree: LayoutGridContainer<CustomIdent = S>>(
        &self,
        tree: &Tree,
        index: usize,
        inputs: LayoutInput,
    ) -> GridContainerConstants {
        let subgrid = &self.subgrids[index];
        let mut constants =
            compute_container_constants(tree, &tree.get_grid_container_style(subgrid.node), inputs, None);
        let inset = constants.content_box_inset.sum_axes();
        for axis in AXES {
            if subgrid.lines(axis).is_none() {
                continue;
            }
            let outer_size = inputs.known_dimensions.get(axis).maybe_max(constants.padding_border_size.get(axis));
            let inner_size = outer_size.map(|size| f32_max(size - inset.get(axis), 0.0));
            constants.min_size.set(axis, None);
            constants.max_size.set(axis, None);
            constants.preferred_size.set(axis, None);
            constants.inner_min_size.set(axis, None);
            constants.inner_max_size.set(axis, None);
            constants.outer_node_size.set(axis, outer_size);
            constants.inner_node_size.set(axis, inner_size);
            constants
                .available_grid_space
                .set(axis, inner_size.map_or(AvailableSpace::MaxContent, AvailableSpace::Definite));
            match axis {
                AbstractAxis::Inline => constants.justify_content = AlignContent::START,
                AbstractAxis::Block => constants.align_content = AlignContent::START,
            }
        }
        constants
    }

    /// Adopt whichever tracks have a fixed size, before the given axis has been sized
    fn adopt_fixed_tracks<Tree: LayoutGridContainer<CustomIdent = S>>(
        &mut self,
        tree: &Tree,
        top: &PlacedGrid<S>,
        index: usize,
        axis: AbstractAxis,
    ) {
        self.adopt_tracks(top, index, axis, |track, size| {
            fixed_track_size(track, size, &|val, basis| tree.calc(val, basis))
        });
    }

    /// Set the tracks of a subgrid in a subgridded axis from those of its parent.
    /// `track_size` is passed the parent's inner size, and returns the size of a track if it's known.
    fn adopt_tracks(
        &mut self,
        top: &PlacedGrid<S>,
        index: usize,
        axis: AbstractAxis,
        track_size: impl Fn(&GridTrack, Option<f32>) -> Option<f32>,
    ) {
        let subgrid = &self.subgrids[index];
        let Some(SubgridLines { span, reversed }) = subgrid.lines(axis) else { return };
        let parent_inner_size =
            subgrid.parent.and_then(|parent| self.subgrids[parent].constants.inner_node_size.get(axis));
        let parent = self.grid(top, subgrid.parent);
        let parent_tracks = parent.tracks(axis);
        let parent_counts = parent.track_counts(axis);

        // Tracks are visited in the subgrid's order, so in reverse if the axis is reversed
        let spanned = Line {
            start: span.start.into_track_vec_index(parent_counts),
            end: span.end.into_track_vec_index(parent_counts),
        };
        let parent_track = |offset: usize| {
            let track = &parent_tracks[if reversed { spanned.end - offset } else { spanned.start + offset }];
            track_size(track, parent_inner_size).map(|size| size + track.content_alignment_adjustment)
        };

        // Adjacent tracks each absorb half of the difference between the subgrid's gutters and its parent's, and the
        // tracks at the edges of the subgrid also contain its margin, border and padding.
        let edges = subgrid.edges.get(axis);
        let own_gap = subgrid.own_gap.get(axis);
        let last = spanned.end - spanned.start;
        let inset_at = |offset: usize| {
            if offset == 0 {
                edges.start
            } else if offset == last {
                edges.end
            } else {
                let parent_gap = parent_track(offset).unwrap_or(0.0);
                (own_gap.unwrap_or(parent_gap) - parent_gap) / 2.0
            }
        };
        let sizes: Vec<Option<f32>> = (0..=last)
            .map(|offset| {
                if offset % 2 == 1 {
                    // This can be negative, so that the lines after a track that is too small to contain its insets
                    // are still aligned with the parent's lines
                    parent_track(offset).map(|size| size - inset_at(offset - 1) - inset_at(offset + 1))
                } else if offset == 0 || offset == last {
                    Some(0.0)
                } else {
                    own_gap.or_else(|| parent_track(offset))
                }
            })
            .collect();

        for (track, size) in self.subgrids[index].grid.tracks_mut(axis).iter_mut().zip(sizes) {
            track.set_adopted_size(size);
        }
    }

    /// Gather the items that contribute to each grid's tracks in each axis, including items of subgrids
    fn collect_items(&mut self, top: &mut PlacedGrid<S>) {
        for index in self.grid_indexes() {
            self.grid_mut(top, index).nest_items = Size { width: Vec::new(), height: Vec::new() };
        }
        for axis in AXES {
            for index in self.grid_indexes() {
                let grid = self.grid(top, index);
                let mut subgrid_items = grid.subgrids.iter().peekable();
                // A subgrid acts as if it was completely empty in its subgridded axes
                let contributes = |(item_index, _): &(usize, &GridItem)| {
                    let subgrid = subgrid_items.next_if(|subgrid| subgrid.item_index == *item_index);
                    !subgrid.is_some_and(|subgrid| subgrid.axes.get(axis.as_abs_naive()))
                };
                let items: Vec<GridItem> =
                    grid.items.iter().enumerate().filter(contributes).map(|(_, item)| item.clone()).collect();

                let Some(subgrid_index) = index.filter(|_| !self.owns_axis(index, axis)) else {
                    self.grid_mut(top, index).nest_items_mut(axis).extend(items);
                    continue;
                };

                for item in items {
                    let lines = item.placement(axis);
                    self.lift_item(top, item, subgrid_index, lines, axis);
                }
            }
        }
    }

    /// Add an item of a subgrid to the items of the grid whose tracks it contributes to
    fn lift_item(
        &mut self,
        top: &mut PlacedGrid<S>,
        mut item: GridItem,
        subgrid: usize,
        lines: Line<OriginZeroLine>,
        axis: AbstractAxis,
    ) {
        let EdgeMargins { owner, owner_lines, .. } = self.edge_margins(subgrid, lines, Line::TRUE, axis);
        let grid = self.grid_mut(top, owner);
        item.lifted = Some(LiftedItem { subgrid, lines, extra_margin: 0.0, other_axis_area_size: None });
        match axis {
            AbstractAxis::Inline => item.set_column(owner_lines, grid.column_counts, &grid.columns),
            AbstractAxis::Block => item.set_row(owner_lines, grid.row_counts, &grid.rows),
        }
        grid.nest_items_mut(axis).push(item);
    }

    /// Update the lifted items that contribute to the given axis with the current sizes of the subgrids in the nest
    fn refresh_items<Tree: LayoutGridContainer<CustomIdent = S>>(
        &mut self,
        tree: &Tree,
        top: &mut PlacedGrid<S>,
        axis: AbstractAxis,
        clear_caches: bool,
    ) {
        for index in self.grid_indexes() {
            let mut items = core::mem::take(self.grid_mut(top, index).nest_items_mut(axis));
            for item in items.iter_mut() {
                if clear_caches {
                    item.clear_size_caches();
                }
                let Some(lifted) = item.lifted else { continue };
                item.lifted = Some(LiftedItem {
                    extra_margin: self.edge_margins(lifted.subgrid, lifted.lines, Line::TRUE, axis).margin,
                    other_axis_area_size: self.spanned_size(tree, lifted.subgrid, item, axis.other()),
                    ..lifted
                });
            }
            let grid = self.grid_mut(top, index);
            *grid.nest_items_mut(axis) = items;
            grid.tracks_mut(axis).iter_mut().for_each(|track| track.subgrid_edge_margin = 0.0);
        }

        // A subgrid might not have any items at its edges, but its margin, border and padding still apply there
        for index in 0..self.subgrids.len() {
            let Some(subgrid_lines) = self.subgrids[index].lines(axis) else { continue };
            let last_track = subgrid_lines.track_count() as i16 - 1;
            for (track, is_start) in [(0, true), (last_track, false)] {
                let lines = Line { start: OriginZeroLine(track), end: OriginZeroLine(track + 1) };
                let edges = if last_track == 0 { Line::TRUE } else { Line { start: is_start, end: !is_start } };
                let EdgeMargins { margin, owner, owner_lines } = self.edge_margins(index, lines, edges, axis);
                let grid = self.grid_mut(top, owner);
                let counts = grid.track_counts(axis);
                let track = &mut grid.tracks_mut(axis)[owner_lines.start.into_track_vec_index(counts) + 1];
                track.subgrid_edge_margin = f32_max(track.subgrid_edge_margin, margin);
            }
        }
    }

    /// The margins that a grid area in a subgrid has in the grid that owns its tracks: the margin, border and padding
    /// of each subgrid in between whose edge it touches, and half of the difference between their gutters otherwise.
    /// `edges` are the edges of the area to include the margins of.
    fn edge_margins(
        &self,
        subgrid: usize,
        mut lines: Line<OriginZeroLine>,
        mut edges: Line<bool>,
        axis: AbstractAxis,
    ) -> EdgeMargins {
        let mut margin = 0.0;
        let mut owner = Some(subgrid);
        while let Some(subgrid) = owner.map(|index| &self.subgrids[index]) {
            let Some(subgrid_lines) = subgrid.lines(axis) else { break };
            let subgrid_edges = subgrid.edges.get(axis);
            let gutter_margin = subgrid.gutter_margin.get(axis);
            if edges.start {
                margin += if lines.start.0 == 0 { subgrid_edges.start } else { gutter_margin };
            }
            if edges.end {
                let is_at_end = lines.end.0 as u16 == subgrid_lines.track_count();
                margin += if is_at_end { subgrid_edges.end } else { gutter_margin };
            }
            lines = subgrid_lines.to_parent_lines(lines);
            if subgrid_lines.reversed {
                edges = Line { start: edges.end, end: edges.start };
            }
            owner = subgrid.parent;
        }
        EdgeMargins { margin, owner, owner_lines: lines }
    }

    /// The size of the tracks that an item of a subgrid spans, if they are known
    fn spanned_size<Tree: LayoutGridContainer<CustomIdent = S>>(
        &self,
        tree: &Tree,
        subgrid: usize,
        item: &GridItem,
        axis: AbstractAxis,
    ) -> Option<f32> {
        let tracks = &self.subgrids[subgrid].grid.tracks(axis)[item.track_range_excluding_lines(axis)];
        if self.is_sized.get(axis) {
            return Some(spanned_base_size(tracks));
        }
        self.fixed_size(tree, Some(subgrid), tracks, axis)
    }

    /// The size of some tracks of a grid that haven't been sized yet, if they all have a fixed size
    fn fixed_size<Tree: LayoutGridContainer<CustomIdent = S>>(
        &self,
        tree: &Tree,
        grid: Option<usize>,
        tracks: &[GridTrack],
        axis: AbstractAxis,
    ) -> Option<f32> {
        let inner_size = grid.and_then(|index| self.subgrids[index].constants.inner_node_size.get(axis));
        tracks.iter().map(|track| fixed_track_size(track, inner_size, &|val, basis| tree.calc(val, basis))).sum()
    }

    /// Size the tracks of a grid that owns the given axis
    fn size_tracks<Tree: LayoutGridContainer<CustomIdent = S>>(
        &mut self,
        tree: &mut Tree,
        grid: &mut PlacedGrid<S>,
        axis: AbstractAxis,
        constants: &GridContainerConstants,
        inner_node_size: Size<Option<f32>>,
    ) {
        #[cfg(all(test, feature = "taffy_tree", feature = "std"))]
        tests::TRACK_SIZING_RUNS.with(|runs| runs.set(runs.get() + 1));

        let GridContainerConstants { align_content, justify_content, .. } = *constants;
        let (axis_alignment, other_axis_alignment) = match axis {
            AbstractAxis::Inline => (justify_content, align_content),
            AbstractAxis::Block => (align_content, justify_content),
        };
        let mut items = core::mem::take(grid.nest_items_mut(axis));
        items.iter_mut().for_each(|item| item.clear_size_caches());
        let (axis_tracks, other_axis_tracks) = match axis {
            AbstractAxis::Inline => (&mut grid.columns, &mut grid.rows),
            AbstractAxis::Block => (&mut grid.rows, &mut grid.columns),
        };
        let is_other_axis_sized = self.is_sized.get(axis.other());
        track_sizing_algorithm(
            &mut NestTree { tree, nest: self },
            axis,
            constants.inner_min_size.get(axis),
            constants.inner_max_size.get(axis),
            axis_alignment,
            other_axis_alignment,
            constants.available_grid_space,
            inner_node_size,
            axis_tracks,
            other_axis_tracks,
            &mut items,
            if is_other_axis_sized {
                |track, _, _| Some(track.base_size)
            } else {
                |track, size, tree: &NestTree<'_, Tree>| {
                    fixed_track_size(track, size, &|val, basis| tree.calc(val, basis))
                }
            },
            // Baselines are resolved by `resolve_baselines`
            false,
        );
        *grid.nest_items_mut(axis) = items;
    }

    /// Size a subgrid in the given axis now that its parent's tracks have been sized
    fn finalize_subgrid<Tree: LayoutGridContainer<CustomIdent = S>>(
        &mut self,
        tree: &mut Tree,
        top: &mut PlacedGrid<S>,
        index: usize,
        axis: AbstractAxis,
    ) {
        let NestedSubgrid { parent, item_index, .. } = self.subgrids[index];
        let parent_grid = self.grid(top, parent);
        let spanned_tracks = parent_grid.items[item_index].track_range_excluding_lines(axis);
        let area_size = spanned_base_size(&parent_grid.tracks(axis)[spanned_tracks]);
        self.subgrids[index].area.set(axis, Some(area_size));
        self.subgrids[index].size.set(axis, None);
        self.update_box(tree, top, index);

        if self.subgrids[index].lines(axis).is_some() {
            self.adopt_tracks(top, index, axis, |track, _| Some(track.base_size));
            let subgrid = &mut self.subgrids[index];
            subgrid.size.set(axis, subgrid.constants.outer_node_size.get(axis));
            return;
        }

        self.update_auto_repetitions(tree, top, index, axis);

        let mut constants = self.subgrids[index].constants;
        let inset = constants.content_box_inset.sum_axes().get(axis);
        let mut grid = core::mem::take(&mut self.subgrids[index].grid);
        self.size_tracks(tree, &mut grid, axis, &constants, constants.inner_node_size);
        let size = constants
            .outer_node_size
            .get(axis)
            .unwrap_or_else(|| clamp_outer_size(&constants, axis, grid.track_sum(axis) + inset));
        let content_box_size = Some(f32_max(size - inset, 0.0));
        let was_indefinite = constants.inner_node_size.get(axis).is_none();
        constants.outer_node_size.set(axis, Some(size));
        constants.inner_node_size.set(axis, content_box_size);
        let was_clamped = size != grid.track_sum(axis) + inset;
        if was_indefinite && (was_clamped || grid.tracks(axis).iter().any(|track| track.uses_percentage())) {
            constants.available_grid_space.set(axis, AvailableSpace::Definite(f32_max(size - inset, 0.0)));
            self.size_tracks(tree, &mut grid, axis, &constants, constants.inner_node_size);
        }
        distribute_free_space(&mut grid, axis, &constants, content_box_size);

        let subgrid = &mut self.subgrids[index];
        subgrid.grid = grid;
        subgrid.constants = constants;
        subgrid.size.set(axis, Some(size));
    }

    /// The number of `auto-fill`/`auto-fit` repetitions depends on the size of the subgrid, which wasn't known when
    /// its items were placed. If the number has changed then place the items of the subgrid, and of the subgrids nested
    /// within it, again.
    fn update_auto_repetitions<Tree: LayoutGridContainer<CustomIdent = S>>(
        &mut self,
        tree: &mut Tree,
        top: &mut PlacedGrid<S>,
        index: usize,
        axis: AbstractAxis,
    ) {
        let NestedSubgrid { node, ref constants, ref grid, .. } = self.subgrids[index];
        let track_counts = compute_explicit_track_counts(tree, &tree.get_grid_container_style(node), constants);
        let abs_axis = axis.as_abs_naive();
        if self.is_placing || track_counts.get(abs_axis).0 == grid.auto_repetition_counts.get(abs_axis) {
            return;
        }

        self.is_placing = true;
        let mut is_affected: Vec<bool> = (0..self.subgrids.len()).map(|i| i == index).collect();
        for i in index..self.subgrids.len() {
            let NestedSubgrid { node, parent, item_index, mut lines, .. } = self.subgrids[i];
            if i != index {
                if !parent.is_some_and(|parent| is_affected[parent]) {
                    continue;
                }
                is_affected[i] = true;
                let item = &self.grid(top, parent).items[item_index];
                lines.horizontal = lines.horizontal.map(|lines| SubgridLines { span: item.column, ..lines });
                lines.vertical = lines.vertical.map(|lines| SubgridLines { span: item.row, ..lines });
            }
            let attachment = SubgridAttachment {
                parent: parent.map_or(self.top_node, |parent| self.subgrids[parent].node),
                parent_names: &self.grid(top, parent).name_resolver,
                lines,
            };
            let style = tree.get_grid_container_style(node);
            let mut grid = place_grid(tree, node, style, &self.subgrids[i].constants, Some(attachment));
            let subgrid = &mut self.subgrids[i];
            for (new, old) in grid.subgrids.iter_mut().zip(&subgrid.grid.subgrids) {
                new.nest_index = old.nest_index;
            }
            subgrid.lines = lines;
            subgrid.grid = grid;
            self.resolve_baselines(tree, top, Some(i), Size::NONE);
        }
        self.collect_items(top);

        // The tracks of the subgrids that were placed again have been reset in both axes. Those in the current axis are
        // sized after this, but those in the other axis need to be sized again if they have been already.
        let other_axis = axis.other();
        if self.is_sized.get(other_axis) {
            self.current_axis = other_axis;
            self.subgrids.iter_mut().for_each(|subgrid| subgrid.measurements.clear());
            self.refresh_items(tree, top, other_axis, true);
            for i in 0..self.subgrids.len() {
                self.finalize_subgrid(tree, top, i, other_axis);
            }
            self.current_axis = axis;
        } else {
            for i in 0..self.subgrids.len() {
                self.adopt_fixed_tracks(tree, top, i, other_axis);
            }
        }
        self.subgrids.iter_mut().for_each(|subgrid| subgrid.measurements.clear());
        self.refresh_items(tree, top, axis, true);
        self.is_placing = false;
    }

    /// Measure a subgrid as an item of the grid that owns the axis that is being sized
    fn measure<Tree: LayoutGridContainer<CustomIdent = S>>(
        &mut self,
        tree: &mut Tree,
        index: usize,
        inputs: LayoutInput,
    ) -> Size<f32> {
        let constants = self.compute_constants(tree, index, inputs);
        let mut size = Size::ZERO;
        for axis in AXES {
            let is_requested = match axis {
                AbstractAxis::Inline => inputs.axis != RequestedAxis::Vertical,
                AbstractAxis::Block => inputs.axis != RequestedAxis::Horizontal,
            };
            if !is_requested {
                continue;
            }
            let subgrid = &self.subgrids[index];
            let axis_size = match constants.outer_node_size.get(axis).or(subgrid.size.get(axis)) {
                Some(size) => size,
                None if self.current_axis == axis && subgrid.lines(axis).is_none() => {
                    self.measure_tracks(tree, index, axis, &constants, inputs)
                }
                None => subgrid.grid.track_sum(axis) + constants.content_box_inset.sum_axes().get(axis),
            };
            size.set(axis, axis_size);
        }
        size
    }

    /// The size that a subgrid's own tracks give it under the constraints in `inputs`
    fn measure_tracks<Tree: LayoutGridContainer<CustomIdent = S>>(
        &mut self,
        tree: &mut Tree,
        index: usize,
        axis: AbstractAxis,
        constants: &GridContainerConstants,
        inputs: LayoutInput,
    ) -> f32 {
        let measurements = &self.subgrids[index].measurements;
        if let Some((_, size)) = measurements.iter().find(|(measured_inputs, _)| *measured_inputs == inputs) {
            return *size;
        }

        let mut grid = core::mem::take(&mut self.subgrids[index].grid);
        let tracks = grid.tracks(axis).clone();
        self.size_tracks(tree, &mut grid, axis, constants, constants.inner_node_size);
        let inset = constants.content_box_inset.sum_axes().get(axis);
        let size = clamp_outer_size(constants, axis, grid.track_sum(axis) + inset);
        *grid.tracks_mut(axis) = tracks;
        self.subgrids[index].grid = grid;
        self.subgrids[index].measurements.push((inputs, size));
        size
    }
}

/// The result of [`Nest::edge_margins`]
struct EdgeMargins {
    /// The sum of the margins
    margin: f32,
    /// The grid that owns the tracks
    owner: Option<usize>,
    /// The lines of the owner that the grid area spans
    owner_lines: Line<OriginZeroLine>,
}

/// Place the items of each subgrid that is an item of `parent_grid`, and add them to `subgrids`.
/// `parent` is the parent's index and the index that its first subgrid will have.
fn collect_children<Tree: LayoutGridContainer>(
    tree: &Tree,
    parent_node: NodeId,
    parent: Option<(usize, usize)>,
    parent_grid: &mut PlacedGrid<Tree::CustomIdent>,
    parent_constants: &GridContainerConstants,
    subgrids: &mut Vec<NestedSubgrid<Tree::CustomIdent>>,
) {
    let first_index = parent.map_or(0, |(_, first_index)| first_index);
    for (offset, subgrid) in parent_grid.subgrids.iter_mut().enumerate() {
        subgrid.nest_index = first_index + offset;
        let SubgridItem { item_index, axes, .. } = *subgrid;
        let item = &parent_grid.items[item_index];
        let style = tree.get_grid_container_style(item.node);
        let constants = compute_container_constants(tree, &style, UNSIZED, None);
        let lines = InBothAbsAxis {
            horizontal: axes.horizontal.then(|| SubgridLines {
                span: item.column,
                reversed: constants.direction != parent_constants.direction,
            }),
            vertical: axes.vertical.then_some(SubgridLines { span: item.row, reversed: false }),
        };
        let attachment = SubgridAttachment { parent: parent_node, parent_names: &parent_grid.name_resolver, lines };
        let grid = place_grid(tree, item.node, style, &constants, Some(attachment));
        subgrids.push(NestedSubgrid {
            node: item.node,
            parent: parent.map(|(index, _)| index),
            item_index,
            lines,
            constants,
            grid,
            own_gap: Size::NONE,
            gap: Size::ZERO,
            gutter_margin: Size::ZERO,
            edges: Size { width: Line { start: 0.0, end: 0.0 }, height: Line { start: 0.0, end: 0.0 } },
            area: Size::NONE,
            size: Size::NONE,
            measurements: Vec::new(),
        });
    }
}

/// The layout input for a subgrid whose grid area hasn't been sized yet
const UNSIZED: LayoutInput = LayoutInput {
    run_mode: RunMode::PerformLayout,
    sizing_mode: SizingMode::InherentSize,
    axis: RequestedAxis::Both,
    known_dimensions: Size::NONE,
    known_dimensions_are_definite: Size { width: false, height: false },
    parent_size: Size::NONE,
    available_space: Size { width: AvailableSpace::MaxContent, height: AvailableSpace::MaxContent },
    vertical_margins_are_collapsible: Line::FALSE,
};

/// Resolve the `gap` of a grid in a nest
fn resolve_gap<Tree: LayoutGridContainer>(tree: &Tree, node: NodeId, inner_node_size: Size<Option<f32>>) -> Size<f32> {
    tree.get_grid_container_style(node).gap().resolve_or_zero(inner_node_size, |val, basis| tree.calc(val, basis))
}

/// The size of a track that hasn't been sized yet, if it has a fixed size
fn fixed_track_size(
    track: &GridTrack,
    inner_size: Option<f32>,
    resolve_calc_value: &dyn Fn(CalcHandle, f32) -> f32,
) -> Option<f32> {
    track.max_track_sizing_function.definite_value(inner_size, resolve_calc_value)
}

/// The size of the tracks spanned by an item, including the space distributed between them by content alignment
fn spanned_base_size(tracks: &[GridTrack]) -> f32 {
    let size: f32 = tracks.iter().map(|track| track.base_size + track.content_alignment_adjustment).sum();
    f32_max(size, 0.0)
}

/// Record the space that content alignment distributes between a grid's tracks, now that they have been sized
fn distribute_free_space<S: CheapCloneStr>(
    grid: &mut PlacedGrid<S>,
    axis: AbstractAxis,
    constants: &GridContainerConstants,
    content_box_size: Option<f32>,
) {
    let alignment = match axis {
        AbstractAxis::Inline => constants.justify_content,
        AbstractAxis::Block => constants.align_content,
    };
    let tracks = grid.tracks_mut(axis);
    let adjustment =
        compute_alignment_gutter_adjustment(alignment, content_box_size, |track, _| Some(track.base_size), tracks);
    tracks.iter_mut().skip(2).step_by(2).for_each(|gutter| gutter.content_alignment_adjustment = adjustment);
}

/// Clamp the size that a grid's tracks give it by its minimum and maximum sizes
fn clamp_outer_size(constants: &GridContainerConstants, axis: AbstractAxis, size: f32) -> f32 {
    size.maybe_clamp(constants.min_size.get(axis), constants.max_size.get(axis))
        .max(constants.padding_border_size.get(axis))
}

/// Everything that the layout of a subgrid needs to know about the grids around it.
///
/// Passed to [`LayoutGridContainer::compute_subgrid_child_layout`], which should pass it on to
/// [`compute_subgrid_layout`](crate::compute_subgrid_layout).
pub struct SubgridContext<'a, S: CheapCloneStr> {
    /// The nest that the subgrid is part of, which has been sized
    nest: &'a mut Nest<S>,
    /// The index of the subgrid in the nest
    index: usize,
}

impl<'a, S: CheapCloneStr> SubgridContext<'a, S> {
    /// The subgrid's border-box size
    pub(super) fn size(&self) -> Size<f32> {
        self.nest.subgrids[self.index].size.map(|size| size.unwrap_or(0.0))
    }

    /// Take the subgrid out of the nest: its tracks, its box, its border-box size and the nest
    pub(super) fn into_sized_grid(self) -> (PlacedGrid<S>, GridContainerConstants, Size<f32>, &'a mut Nest<S>) {
        let size = self.size();
        let subgrid = &mut self.nest.subgrids[self.index];
        (core::mem::take(&mut subgrid.grid), subgrid.constants, size, self.nest)
    }
}

/// A layout tree for sizing the tracks of one of the grids in a nest. Items that are subgrids are measured as part of
/// the nest. Other items are measured by the underlying tree.
struct NestTree<'a, Tree: LayoutGridContainer> {
    /// The underlying tree
    tree: &'a mut Tree,
    /// The nest
    nest: &'a mut Nest<Tree::CustomIdent>,
}

impl<Tree: LayoutGridContainer> TraversePartialTree for NestTree<'_, Tree> {
    type ChildIter<'a>
        = Tree::ChildIter<'a>
    where
        Self: 'a;

    fn child_ids(&self, parent_node_id: NodeId) -> Self::ChildIter<'_> {
        self.tree.child_ids(parent_node_id)
    }

    fn child_count(&self, parent_node_id: NodeId) -> usize {
        self.tree.child_count(parent_node_id)
    }

    fn get_child_id(&self, parent_node_id: NodeId, child_index: usize) -> NodeId {
        self.tree.get_child_id(parent_node_id, child_index)
    }
}

impl<Tree: LayoutGridContainer> LayoutPartialTree for NestTree<'_, Tree> {
    type CoreContainerStyle<'a>
        = Tree::CoreContainerStyle<'a>
    where
        Self: 'a;

    type CustomIdent = Tree::CustomIdent;

    fn get_core_container_style(&self, node_id: NodeId) -> Self::CoreContainerStyle<'_> {
        self.tree.get_core_container_style(node_id)
    }

    #[inline(always)]
    fn resolve_calc_value(&self, val: CalcHandle, basis: f32) -> f32 {
        self.tree.resolve_calc_value(val, basis)
    }

    fn set_unrounded_layout(&mut self, node_id: NodeId, layout: &Layout) {
        self.tree.set_unrounded_layout(node_id, layout)
    }

    fn compute_child_layout(&mut self, node_id: NodeId, inputs: LayoutInput) -> LayoutOutput {
        let indexes = &self.nest.indexes_by_node;
        match indexes.binary_search_by_key(&u64::from(node_id), |&(node, _)| u64::from(node)) {
            Ok(position) => {
                let index = indexes[position].1;
                LayoutOutput::from_outer_size(self.nest.measure(self.tree, index, inputs))
            }
            Err(_) => self.tree.compute_child_layout(node_id, inputs),
        }
    }
}

#[cfg(all(test, feature = "taffy_tree", feature = "std"))]
mod tests {
    use super::*;
    use crate::compute::compute_leaf_layout;
    use crate::style::{Direction, Display, Style};
    use crate::style_helpers::{TaffyGridLine, TaffyGridSpan, length, line, span};
    use crate::tree::TaffyView;
    use crate::{GridTemplate, TaffyTree};

    std::thread_local! {
        /// The number of times that the track sizing algorithm has been run for a grid in a nest
        pub(super) static TRACK_SIZING_RUNS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
    }

    fn grid(columns: GridTemplate, rows: GridTemplate) -> Style {
        Style { display: Display::Grid, grid_template_columns: columns, grid_template_rows: rows, ..Style::DEFAULT }
    }

    fn tracks(count: usize) -> GridTemplate {
        vec![length(10.0); count].into()
    }

    fn subgrid() -> GridTemplate {
        GridTemplate::Subgrid([].into())
    }

    fn at<T: TaffyGridLine + TaffyGridSpan>(start: i16, count: u16) -> Line<T> {
        Line { start: line(start), end: span(count) }
    }

    /// The nest below `root`
    fn nest(taffy: &mut TaffyTree<()>, root: NodeId) -> Vec<NestedSubgrid<String>> {
        let tree = TaffyView {
            taffy,
            measure_function: |inputs, _, _: Option<&mut ()>, style: &Style| {
                compute_leaf_layout(inputs, style, |_, _| 0.0, |_, _| Size::ZERO)
            },
        };
        let style = tree.get_grid_container_style(root);
        let constants = compute_container_constants(&tree, &style, UNSIZED, None);
        let mut grid = place_grid(&tree, root, style, &constants, None);
        Nest::new(&tree, root, &mut grid, &constants).subgrids
    }

    fn lines(start: i16, end: i16) -> Line<OriginZeroLine> {
        Line { start: OriginZeroLine(start), end: OriginZeroLine(end) }
    }

    #[test]
    fn alternating_axis_nest_keeps_each_axis_separate() {
        let mut taffy: TaffyTree<()> = TaffyTree::new();
        let leaf = taffy.new_leaf(Style::DEFAULT).unwrap();
        let inner_style = Style { grid_row: at(2, 2), ..grid(tracks(2), subgrid()) };
        let inner = taffy.new_with_children(inner_style, &[leaf]).unwrap();
        let outer_style = Style { grid_column: at(2, 3), ..grid(subgrid(), tracks(4)) };
        let outer = taffy.new_with_children(outer_style, &[inner]).unwrap();
        let root = taffy.new_with_children(grid(tracks(5), tracks(1)), &[outer]).unwrap();

        let nest = nest(&mut taffy, root);
        assert_eq!(
            nest.iter().map(|entry| (entry.node, entry.parent)).collect::<Vec<_>>(),
            [(outer, None), (inner, Some(0))]
        );
        assert_eq!(nest[0].lines.horizontal, Some(SubgridLines { span: lines(1, 4), reversed: false }));
        assert_eq!(nest[0].lines.vertical, None);
        assert_eq!((nest[0].grid.column_counts.len(), nest[0].grid.row_counts.len()), (3, 4));
        assert_eq!(nest[1].lines.horizontal, None);
        assert_eq!(nest[1].lines.vertical, Some(SubgridLines { span: lines(1, 3), reversed: false }));
        assert_eq!((nest[1].grid.column_counts.len(), nest[1].grid.row_counts.len()), (2, 2));
    }

    #[test]
    fn subgridded_axes_have_no_implicit_tracks() {
        let mut taffy: TaffyTree<()> = TaffyTree::new();
        // Wraps after the 2 adopted columns, and overflows the last of the 2 adopted rows
        let mut children: Vec<_> = (0..5).map(|_| taffy.new_leaf(Style::DEFAULT).unwrap()).collect();
        children.push(taffy.new_leaf(Style { grid_column: at(9, 3), grid_row: at(1, 1), ..Style::DEFAULT }).unwrap());
        let style = Style { grid_column: at(1, 2), grid_row: at(1, 2), ..grid(subgrid(), subgrid()) };
        let node = taffy.new_with_children(style, &children).unwrap();
        let root = taffy.new_with_children(grid(tracks(4), tracks(4)), &[node]).unwrap();

        let nest = nest(&mut taffy, root);
        let grid = &nest[0].grid;
        assert_eq!((grid.column_counts.len(), grid.row_counts.len()), (2, 2));
        let areas: Vec<_> = grid.items.iter().map(|item| (item.column.start.0, item.row.start.0)).collect();
        assert_eq!(areas, [(0, 0), (0, 1), (1, 1), (0, 1), (1, 1), (1, 0)]);
    }

    #[test]
    fn mixed_direction_reverses_relative_to_the_parent() {
        let mut taffy: TaffyTree<()> = TaffyTree::new();
        let inner = taffy.new_leaf(Style { direction: Direction::Rtl, ..grid(subgrid(), tracks(1)) }).unwrap();
        let outer_style = Style { direction: Direction::Rtl, grid_column: at(1, 2), ..grid(subgrid(), tracks(1)) };
        let outer = taffy.new_with_children(outer_style, &[inner]).unwrap();
        let root = taffy.new_with_children(grid(tracks(2), tracks(1)), &[outer]).unwrap();

        let reversed: Vec<_> =
            nest(&mut taffy, root).iter().map(|entry| entry.lines.horizontal.unwrap().reversed).collect();
        assert_eq!(reversed, [true, false]);
    }

    #[test]
    fn automatic_span_comes_from_the_line_name_list() {
        let mut taffy: TaffyTree<()> = TaffyTree::new();
        let names = |count| GridTemplate::Subgrid(vec![crate::GridLineNameComponent::Names(vec![]); count].into());
        let automatic = taffy.new_leaf(grid(names(4), tracks(1))).unwrap();
        let explicit = taffy.new_leaf(Style { grid_column: at(1, 2), ..grid(names(4), tracks(1)) }).unwrap();
        let unnamed = taffy.new_leaf(grid(subgrid(), tracks(1))).unwrap();
        let contained = taffy.new_leaf(Style { contain: Contain::LAYOUT, ..grid(names(4), tracks(1)) }).unwrap();
        let root =
            taffy.new_with_children(grid(tracks(4), tracks(1)), &[automatic, explicit, unnamed, contained]).unwrap();

        let spans: Vec<_> =
            nest(&mut taffy, root).iter().map(|entry| (entry.node, entry.grid.column_counts.len())).collect();
        assert_eq!(spans, [(automatic, 3), (explicit, 2), (unnamed, 1)]);
    }

    /// The number of track sizing runs needed to lay out a chain of nested subgrids that each have 2 text-like items.
    /// `is_column_subgrid` is given the depth of each subgrid.
    fn track_sizing_runs(depth: usize, is_column_subgrid: fn(usize) -> bool) -> usize {
        let mut taffy: TaffyTree<()> = TaffyTree::new();
        let auto = || GridTemplate::from(vec![crate::style_helpers::auto(); 2]);
        let mut node = None;
        for level in (0..=depth).rev() {
            let mut children: Vec<_> =
                (0..2).map(|_| taffy.new_leaf_with_context(Style::DEFAULT, ()).unwrap()).collect();
            children.extend(node);
            let style = match (level, is_column_subgrid(level)) {
                (0, _) => grid(auto(), auto()),
                (_, true) => Style { grid_column: at(1, 2), ..grid(subgrid(), auto()) },
                (_, false) => Style { grid_row: at(1, 2), ..grid(auto(), subgrid()) },
            };
            node = Some(taffy.new_with_children(style, &children).unwrap());
        }

        TRACK_SIZING_RUNS.with(|runs| runs.set(0));
        let available_space = Size { width: AvailableSpace::Definite(500.0), height: AvailableSpace::MaxContent };
        taffy
            .compute_layout_with_measure(node.unwrap(), available_space, |inputs, _, _, style| {
                compute_leaf_layout(
                    inputs,
                    style,
                    |_, _| 0.0,
                    |known, available| {
                        let width = known.width.unwrap_or(match available.width {
                            AvailableSpace::MinContent => 20.0,
                            AvailableSpace::MaxContent => 80.0,
                            AvailableSpace::Definite(width) => width.clamp(20.0, 80.0),
                        });
                        Size { width, height: known.height.unwrap_or((80.0 / width).ceil() * 10.0) }
                    },
                )
            })
            .unwrap();
        TRACK_SIZING_RUNS.with(|runs| runs.get())
    }

    #[test]
    fn cost_is_linear_in_the_depth_of_the_nest() {
        let is_column_subgrid: [fn(usize) -> bool; 3] = [|_| true, |_| false, |level| level % 2 == 0];
        for is_column_subgrid in is_column_subgrid {
            let runs = [4, 8, 16].map(|depth| track_sizing_runs(depth, is_column_subgrid));
            assert!(runs[2] - runs[1] <= 2 * (runs[1] - runs[0]) + 2, "{runs:?}");
        }
    }
}
