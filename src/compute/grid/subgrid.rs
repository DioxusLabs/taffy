//! Support for subgrids: grids that adopt the tracks of their parent grid in one or both axes
//! <https://www.w3.org/TR/css-grid-2/#subgrids>
use super::types::{NamedLineResolver, SubgridLines, fixed_subgrid_line_count};
use super::{GridContainerConstants, PlacedGrid, compute_container_constants, place_grid};
use crate::geometry::{InBothAbsAxis, Line, Size};
use crate::style::{
    AvailableSpace, Contain, GenericGridLineNameComponent, GenericGridTemplate, OriginZeroGridPlacement,
};
use crate::sys::Vec;
use crate::tree::{LayoutInput, NodeId, RequestedAxis, RunMode, SizingMode};
use crate::{CheapCloneStr, GridAreaAxis, GridContainerStyle, LayoutGridContainer};

/// A grid item which is a subgrid
#[derive(Debug, Clone, Copy)]
pub(super) struct SubgridItem {
    /// The index of the item in its parent grid's `items`
    pub item_index: usize,
    /// Which of the subgrid's axes are subgridded
    pub axes: InBothAbsAxis<bool>,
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

/// Which axes of a grid item that is itself a grid container are subgridded.
///
/// A box that is forced to establish an independent formatting context can't be a subgrid. Out-of-flow boxes can't be
/// either, but they are never grid items here.
///
/// <https://www.w3.org/TR/css-grid-2/#subgrid-listing>
pub(super) fn subgridded_axes(style: &impl GridContainerStyle) -> InBothAbsAxis<bool> {
    let horizontal = matches!(style.grid_template_columns(), GenericGridTemplate::Subgrid(_));
    let vertical = matches!(style.grid_template_rows(), GenericGridTemplate::Subgrid(_));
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

/// A subgrid somewhere below the outermost grid of a nest
pub(super) struct NestedSubgrid<S: CheapCloneStr> {
    /// The subgrid's node
    pub node: NodeId,
    /// The index of the subgrid's parent in the nest, or `None` if its parent is the outermost grid
    pub parent: Option<usize>,
    /// The index of the subgrid in its parent grid's `items`
    pub item_index: usize,
    /// The lines of the parent grid that the subgrid spans, in each axis that is subgridded
    pub lines: InBothAbsAxis<Option<SubgridLines>>,
    /// The subgrid's box and constraints. Percentages are unresolved, as its grid area isn't known yet.
    pub constants: GridContainerConstants,
    /// The subgrid's placed items. The tracks in subgridded axes only have the right count.
    pub grid: PlacedGrid<S>,
}

/// Place the items of every subgrid below `top_grid`. Each subgrid comes after its parent in the returned list.
pub(super) fn collect_subgrids<Tree: LayoutGridContainer>(
    tree: &Tree,
    top_node: NodeId,
    top_grid: &PlacedGrid<Tree::CustomIdent>,
    top_constants: &GridContainerConstants,
) -> Vec<NestedSubgrid<Tree::CustomIdent>> {
    let mut nest = Vec::new();
    collect_children(tree, top_node, None, top_grid, top_constants, &mut nest);
    let mut index = 0;
    while index < nest.len() {
        let mut children = Vec::new();
        let NestedSubgrid { node, ref grid, ref constants, .. } = nest[index];
        collect_children(tree, node, Some(index), grid, constants, &mut children);
        nest.append(&mut children);
        index += 1;
    }
    nest
}

/// Place the items of each subgrid that is an item of `parent_grid`, and add them to `nest`
fn collect_children<Tree: LayoutGridContainer>(
    tree: &Tree,
    parent_node: NodeId,
    parent: Option<usize>,
    parent_grid: &PlacedGrid<Tree::CustomIdent>,
    parent_constants: &GridContainerConstants,
    nest: &mut Vec<NestedSubgrid<Tree::CustomIdent>>,
) {
    for &SubgridItem { item_index, axes } in &parent_grid.subgrids {
        let item = &parent_grid.items[item_index];
        let style = tree.get_grid_container_style(item.node);
        let constants = compute_container_constants(tree, &style, UNSIZED);
        let lines = InBothAbsAxis {
            horizontal: axes.horizontal.then(|| SubgridLines {
                span: item.column,
                reversed: constants.direction != parent_constants.direction,
            }),
            vertical: axes.vertical.then_some(SubgridLines { span: item.row, reversed: false }),
        };
        let attachment = SubgridAttachment { parent: parent_node, parent_names: &parent_grid.name_resolver, lines };
        let grid = place_grid(tree, item.node, style, &constants, Some(attachment));
        nest.push(NestedSubgrid { node: item.node, parent, item_index, lines, constants, grid });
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

#[cfg(all(test, feature = "taffy_tree", feature = "std"))]
mod tests {
    use super::*;
    use crate::compute::compute_leaf_layout;
    use crate::compute::grid::OriginZeroLine;
    use crate::style::{Direction, Display, Style};
    use crate::style_helpers::{TaffyGridLine, TaffyGridSpan, length, line, span};
    use crate::tree::TaffyView;
    use crate::{GridTemplate, TaffyTree};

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
        let constants = compute_container_constants(&tree, &style, UNSIZED);
        let grid = place_grid(&tree, root, style, &constants, None);
        collect_subgrids(&tree, root, &grid, &constants)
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
}
