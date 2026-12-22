//! Contains PlacedGrid used to represent a grid whose items have been placed
use super::{GridItem, GridLineNames, GridTrack, NamedLineResolver, TrackCounts};
use crate::compute::grid::GridContainerConstants;
use crate::compute::grid::subgrid::SubgridItem;
use crate::compute::grid::track_sizing::track_sizing_algorithm;
use crate::geometry::{AbstractAxis, Size};
use crate::tree::LayoutPartialTreeExt;
use crate::util::sys::{GridTrackVec, Vec};
use crate::{CheapCloneStr, LayoutGridContainer};

/// A grid whose items have been placed, along with its tracks
pub(in super::super) struct PlacedGrid<S: CheapCloneStr> {
    /// The in-flow items, in document order
    pub items: Vec<GridItem>,
    /// The column tracks and gutters
    pub columns: GridTrackVec<GridTrack>,
    /// The row tracks and gutters
    pub rows: GridTrackVec<GridTrack>,
    /// The number of explicit and implicit columns
    pub column_counts: TrackCounts,
    /// The number of explicit and implicit rows
    pub row_counts: TrackCounts,
    /// Resolves the line and area names used by out-of-flow children
    pub name_resolver: NamedLineResolver<S>,
    /// The names of each column line in the explicit grid
    pub column_line_names: GridLineNames<S>,
    /// The names of each row line in the explicit grid
    pub row_line_names: GridLineNames<S>,
    /// Whether any item participates in baseline alignment
    pub has_baseline_aligned_item: bool,
    /// The items that are subgrids of this grid
    pub subgrids: Vec<SubgridItem>,
}

impl<S: CheapCloneStr> PlacedGrid<S> {
    /// The sum of the base sizes of the tracks (and gutters) in the given axis
    pub fn track_sum(&self, axis: AbstractAxis) -> f32 {
        let tracks = match axis {
            AbstractAxis::Inline => &self.columns,
            AbstractAxis::Block => &self.rows,
        };
        tracks.iter().map(|track| track.base_size).sum()
    }

    /// Run the track sizing algorithm in the given axis
    #[inline(always)]
    pub fn size_axis<Tree: LayoutGridContainer>(
        &mut self,
        tree: &mut Tree,
        axis: AbstractAxis,
        constants: &GridContainerConstants,
        inner_node_size: Size<Option<f32>>,
        get_track_size_estimate: fn(&GridTrack, Option<f32>, &Tree) -> Option<f32>,
    ) {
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

    /// Clear the items' cached intrinsic contributions in the given axis
    pub fn clear_contributions(&mut self, axis: AbstractAxis) {
        for item in self.items.iter_mut() {
            item.grid_area_size_cache = None;
            item.min_content_contribution_cache.set(axis, None);
            item.max_content_contribution_cache.set(axis, None);
            item.minimum_contribution_cache.set(axis, None);
        }
    }

    /// Recompute the min-content contribution of each item that crosses an intrinsically sized track in the
    /// given axis, now that both axes have been sized. Returns whether any of the contributions changed.
    pub fn update_contributions(
        &mut self,
        tree: &mut impl LayoutGridContainer,
        axis: AbstractAxis,
        inner_node_size: Size<Option<f32>>,
    ) -> bool {
        let (axis_tracks, other_axis_tracks) = match axis {
            AbstractAxis::Inline => (&self.columns, &self.rows),
            AbstractAxis::Block => (&self.rows, &self.columns),
        };
        let mut any_changed = false;
        for item in self.items.iter_mut().filter(|item| item.crosses_intrinsic_track(axis)) {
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
}
