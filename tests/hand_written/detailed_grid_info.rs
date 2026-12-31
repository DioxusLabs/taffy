//! Tests for the detailed grid info exposed behind the `detailed_layout_info` feature:
//! per-track positions, per-line names, and resolved track list serialization.
#[cfg(all(feature = "detailed_layout_info", feature = "grid"))]
mod detailed_grid_info {
    #[cfg(feature = "grid_lanes")]
    use taffy::geometry::AbsoluteAxis;
    use taffy::prelude::*;
    use taffy::style::{GridTemplateArea, GridTemplateAreas, GridTemplateComponent, GridTemplateRepetition};
    use taffy::tree::DetailedLayoutInfo;
    use taffy::{Direction, Point, RepetitionCount};
    use taffy_test_helpers::new_test_tree;

    fn definite(width: f32, height: f32) -> Size<AvailableSpace> {
        Size { width: AvailableSpace::Definite(width), height: AvailableSpace::Definite(height) }
    }

    fn get_detailed_grid_info(
        tree: &TaffyTree<taffy_test_helpers::TestNodeContext>,
        node: NodeId,
    ) -> &taffy::DetailedGridInfo {
        match tree.detailed_layout_info(node) {
            DetailedLayoutInfo::Grid(info) => info,
            _ => panic!("expected detailed grid info"),
        }
    }

    #[test]
    fn no_line_names() {
        let mut tree = new_test_tree();
        let child = tree.new_leaf(Style::default()).unwrap();
        let root = tree
            .new_with_children(
                Style {
                    display: Display::Grid,
                    size: Size { width: Dimension::from_length(100.0), height: Dimension::from_length(50.0) },
                    grid_template_columns: vec![length(40.0), length(60.0)].into(),
                    grid_template_rows: vec![length(50.0)].into(),
                    ..Default::default()
                },
                &[child],
            )
            .unwrap();
        tree.compute_layout(root, definite(100.0, 50.0)).unwrap();

        let info = get_detailed_grid_info(&tree, root);
        assert!(info.columns.line_names.is_empty());
        assert!(info.rows.line_names.is_empty());
        assert_eq!(info.columns.iter_line_names().count(), 0);
        assert_eq!(info.grid_template_columns(1.0), "40px 60px");
        assert_eq!(info.grid_template_rows(1.0), "50px");
    }

    #[test]
    fn zoomed_track_list() {
        let mut tree = new_test_tree();
        let child = tree.new_leaf(Style::default()).unwrap();
        let root = tree
            .new_with_children(
                Style {
                    display: Display::Grid,
                    grid_template_columns: vec![length(80.0), length(120.0)].into(),
                    grid_template_rows: vec![length(100.0)].into(),
                    ..Default::default()
                },
                &[child],
            )
            .unwrap();
        tree.compute_layout(root, definite(200.0, 100.0)).unwrap();

        let info = get_detailed_grid_info(&tree, root);
        assert_eq!(info.grid_template_columns(2.0), "40px 60px");
        assert_eq!(info.grid_template_rows(2.0), "50px");
    }

    #[test]
    fn template_and_area_line_names() {
        let mut tree = new_test_tree();
        let child = tree.new_leaf(Style::default()).unwrap();
        let root = tree
            .new_with_children(
                Style {
                    display: Display::Grid,
                    size: Size { width: Dimension::from_length(100.0), height: Dimension::from_length(50.0) },
                    grid_template_columns: vec![length(40.0), length(60.0)].into(),
                    grid_template_column_names: vec![
                        vec!["full-start".into()],
                        vec!["main-start".into()],
                        vec!["main-end".into(), "full-end".into()],
                    ],
                    grid_template_rows: vec![length(50.0)].into(),
                    grid_template_areas: Some(GridTemplateAreas {
                        areas: vec![GridTemplateArea {
                            name: "hero".into(),
                            row_start: 1,
                            row_end: 2,
                            column_start: 1,
                            column_end: 3,
                        }],
                        row_count: 1,
                        column_count: 2,
                    }),
                    ..Default::default()
                },
                &[child],
            )
            .unwrap();
        tree.compute_layout(root, definite(100.0, 50.0)).unwrap();

        let info = get_detailed_grid_info(&tree, root);
        let column_lines: Vec<&[String]> = info.columns.iter_line_names().collect();
        assert_eq!(column_lines.len(), 3);
        assert_eq!(column_lines[0], ["full-start".to_string()]);
        assert_eq!(column_lines[1], ["main-start".to_string()]);
        assert_eq!(column_lines[2], ["main-end".to_string(), "full-end".to_string()]);
        assert_eq!(info.columns.names_for_line(1), ["main-start".to_string()]);

        // Implicit `<area>-start`/`<area>-end` names are not part of the resolved track list
        assert_eq!(info.rows.iter_line_names().count(), 0);

        assert_eq!(info.grid_template_columns(1.0), "[full-start] 40px [main-start] 60px [main-end full-end]");
        assert_eq!(info.grid_template_rows(1.0), "50px");

        // ...but they still resolve for placement
        assert_eq!(
            info.resolve_absolute_grid_area(
                Line { start: GridPlacement::from_line_index(1), end: GridPlacement::from_line_index(2) },
                Line {
                    start: GridPlacement::NamedLine("hero-start".into(), 1),
                    end: GridPlacement::NamedLine("hero-end".into(), 1),
                },
                Direction::Ltr,
                Rect { left: 0.0, right: 100.0, top: 0.0, bottom: 50.0 },
            ),
            Rect { left: 0.0, right: 100.0, top: 0.0, bottom: 50.0 }
        );
    }

    #[test]
    fn repeat_expansion_line_names() {
        let mut tree = new_test_tree();
        let child = tree.new_leaf(Style::default()).unwrap();
        let root = tree
            .new_with_children(
                Style {
                    display: Display::Grid,
                    size: Size { width: Dimension::from_length(100.0), height: Dimension::from_length(50.0) },
                    grid_template_columns: vec![GridTemplateComponent::Repeat(GridTemplateRepetition {
                        count: RepetitionCount::Count(2),
                        tracks: vec![length(50.0)],
                        line_names: vec![vec!["col-start".into()], vec!["col-end".into()]],
                    })]
                    .into(),
                    grid_template_column_names: vec![vec!["outer-start".into()], vec!["outer-end".into()]],
                    grid_template_rows: vec![length(50.0)].into(),
                    ..Default::default()
                },
                &[child],
            )
            .unwrap();
        tree.compute_layout(root, definite(100.0, 50.0)).unwrap();

        let info = get_detailed_grid_info(&tree, root);
        let column_lines: Vec<&[String]> = info.columns.iter_line_names().collect();
        assert_eq!(column_lines.len(), 3);
        // First repetition's end line collapses with the second repetition's start line,
        // and the last repetition's end line collapses with the following template name set
        assert_eq!(column_lines[0], ["outer-start".to_string(), "col-start".to_string()]);
        assert_eq!(column_lines[1], ["col-end".to_string(), "col-start".to_string()]);
        assert_eq!(column_lines[2], ["col-end".to_string(), "outer-end".to_string()]);

        assert_eq!(
            info.grid_template_columns(1.0),
            "[outer-start col-start] 50px [col-end col-start] 50px [col-end outer-end]"
        );
    }

    #[test]
    fn implicit_tracks_shift_line_names() {
        let mut tree = new_test_tree();
        let child = tree
            .new_leaf(Style {
                grid_column: Line { start: GridPlacement::from_line_index(-3), end: GridPlacement::Auto },
                ..Default::default()
            })
            .unwrap();
        let root = tree
            .new_with_children(
                Style {
                    display: Display::Grid,
                    size: Size { width: Dimension::from_length(100.0), height: Dimension::from_length(50.0) },
                    grid_template_columns: vec![length(50.0)].into(),
                    grid_template_column_names: vec![vec!["a".into()], vec!["b".into()]],
                    grid_template_rows: vec![length(50.0)].into(),
                    ..Default::default()
                },
                &[child],
            )
            .unwrap();
        tree.compute_layout(root, definite(100.0, 50.0)).unwrap();

        let info = get_detailed_grid_info(&tree, root);
        assert_eq!(info.columns.negative_implicit_tracks, 1);
        let column_lines: Vec<&[String]> = info.columns.iter_line_names().collect();
        // One leading implicit track: its lines are unnamed, explicit names shift by one
        assert_eq!(column_lines.len(), 3);
        assert!(column_lines[0].is_empty());
        assert_eq!(column_lines[1], ["a".to_string()]);
        assert_eq!(column_lines[2], ["b".to_string()]);
        let expected = format!("{}px [a] 50px [b]", info.columns.positions[0].end - info.columns.positions[0].start);
        assert_eq!(info.grid_template_columns(1.0), expected);
    }

    #[test]
    fn item_grid_area() {
        let mut tree = new_test_tree();
        let child_a = tree.new_leaf(Style::default()).unwrap();
        let child_b = tree
            .new_leaf(Style {
                grid_row: line(2),
                grid_column: Line { start: line(1), end: line(3) },
                ..Default::default()
            })
            .unwrap();
        let container = tree
            .new_with_children(
                Style {
                    display: Display::Grid,
                    grid_template_columns: vec![length(40.0), length(60.0)].into(),
                    grid_template_rows: vec![length(50.0), length(30.0)].into(),
                    gap: length(10.0),
                    padding: Rect { left: length(5.0), right: length(5.0), top: length(5.0), bottom: length(5.0) },
                    ..Default::default()
                },
                &[child_a, child_b],
            )
            .unwrap();

        tree.compute_layout(container, Size::MAX_CONTENT).unwrap();
        let info = get_detailed_grid_info(&tree, container);

        // child_a is auto-placed into row 1 / column 1
        assert_eq!(info.item_grid_area(0), Some((Point { x: 5.0, y: 5.0 }, Size { width: 40.0, height: 50.0 })));
        // child_b spans both columns in row 2
        assert_eq!(info.item_grid_area(1), Some((Point { x: 5.0, y: 65.0 }, Size { width: 110.0, height: 30.0 })));
        // out of bounds index
        assert_eq!(info.item_grid_area(2), None);

        assert_eq!(
            info.resolve_absolute_grid_area(
                Line { start: line(1), end: line(3) },
                Line { start: line(1), end: line(3) },
                taffy::style::Direction::Ltr,
                Rect { left: 0.0, right: 120.0, top: 0.0, bottom: 100.0 },
            ),
            Rect { left: 5.0, right: 115.0, top: 5.0, bottom: 95.0 }
        );
        assert_eq!(
            info.resolve_absolute_grid_area(
                Line::AUTO,
                Line { start: GridPlacement::Auto, end: line(2) },
                taffy::style::Direction::Ltr,
                Rect { left: 0.0, right: 120.0, top: 0.0, bottom: 100.0 },
            ),
            Rect { left: 0.0, right: 45.0, top: 0.0, bottom: 100.0 }
        );
        assert_eq!(
            info.resolve_absolute_grid_area(
                Line::AUTO,
                Line { start: line(-1), end: GridPlacement::Auto },
                taffy::style::Direction::Ltr,
                Rect { left: 0.0, right: 120.0, top: 0.0, bottom: 100.0 },
            ),
            Rect { left: 115.0, right: 120.0, top: 0.0, bottom: 100.0 }
        );
        assert_eq!(
            info.resolve_absolute_grid_area(
                Line::AUTO,
                Line { start: GridPlacement::NamedLine("missing".into(), 1), end: line(2) },
                taffy::style::Direction::Ltr,
                Rect { left: 0.0, right: 120.0, top: 0.0, bottom: 100.0 },
            ),
            // An unknown named line resolves to the first implicit line past the explicit grid,
            // which (being outside the grid) falls back to the padding edge. The resulting
            // start/end pair is swapped, so this is equivalent to `2 / <padding-end>`.
            Rect { left: 55.0, right: 120.0, top: 0.0, bottom: 100.0 }
        );
        assert_eq!(
            info.resolve_absolute_grid_area(
                Line::AUTO,
                Line { start: GridPlacement::Span(2), end: GridPlacement::Span(3) },
                taffy::style::Direction::Ltr,
                Rect { left: 0.0, right: 120.0, top: 0.0, bottom: 100.0 },
            ),
            Rect { left: 0.0, right: 120.0, top: 0.0, bottom: 100.0 }
        );
    }

    #[test]
    fn absolute_grid_area_named_span() {
        let mut tree = new_test_tree();
        let child = tree.new_leaf(Style::default()).unwrap();
        let root = tree
            .new_with_children(
                Style {
                    display: Display::Grid,
                    size: Size { width: Dimension::from_length(90.0), height: Dimension::from_length(50.0) },
                    grid_template_columns: vec![length(30.0), length(30.0), length(30.0)].into(),
                    grid_template_column_names: vec![
                        vec!["a".into()],
                        vec!["b".into()],
                        vec!["b".into()],
                        vec!["c".into()],
                    ],
                    grid_template_rows: vec![length(50.0)].into(),
                    ..Default::default()
                },
                &[child],
            )
            .unwrap();
        tree.compute_layout(root, definite(90.0, 50.0)).unwrap();

        let info = get_detailed_grid_info(&tree, root);
        assert_eq!(
            info.resolve_absolute_grid_area(
                Line::AUTO,
                Line { start: GridPlacement::NamedLine("a".into(), 1), end: GridPlacement::NamedSpan("b".into(), 2) },
                taffy::style::Direction::Ltr,
                Rect { left: 0.0, right: 90.0, top: 0.0, bottom: 50.0 },
            ),
            Rect { left: 0.0, right: 60.0, top: 0.0, bottom: 50.0 }
        );
        assert_eq!(
            info.resolve_absolute_grid_area(
                Line::AUTO,
                Line { start: GridPlacement::NamedLine("b".into(), 2), end: GridPlacement::NamedLine("c".into(), 1) },
                taffy::style::Direction::Ltr,
                Rect { left: 0.0, right: 90.0, top: 0.0, bottom: 50.0 },
            ),
            Rect { left: 60.0, right: 90.0, top: 0.0, bottom: 50.0 }
        );
    }

    #[test]
    fn rtl_line_names_are_logical_order() {
        let mut tree = new_test_tree();
        let child = tree.new_leaf(Style::default()).unwrap();
        let root = tree
            .new_with_children(
                Style {
                    display: Display::Grid,
                    direction: taffy::style::Direction::Rtl,
                    size: Size { width: Dimension::from_length(100.0), height: Dimension::from_length(50.0) },
                    grid_template_columns: vec![length(40.0), length(60.0)].into(),
                    grid_template_column_names: vec![vec!["a".into()], vec!["b".into()], vec!["c".into()]],
                    grid_template_rows: vec![length(50.0)].into(),
                    ..Default::default()
                },
                &[child],
            )
            .unwrap();
        tree.compute_layout(root, definite(100.0, 50.0)).unwrap();

        let info = get_detailed_grid_info(&tree, root);
        let column_lines: Vec<&[String]> = info.columns.iter_line_names().collect();
        // Tracks and line names are in logical order regardless of direction
        assert_eq!(column_lines[0], ["a".to_string()]);
        assert_eq!(column_lines[1], ["b".to_string()]);
        assert_eq!(column_lines[2], ["c".to_string()]);
        assert_eq!(info.grid_template_columns(1.0), "[a] 40px [b] 60px [c]");

        // Positions hold physical coordinates: logical track 1 is physically rightmost in RTL
        assert_eq!(info.columns.positions[0], Line { start: 60.0, end: 100.0 });
        assert_eq!(info.columns.positions[1], Line { start: 0.0, end: 60.0 });
        // item_grid_area resolves the physical rectangle of the (auto-placed) item's grid area
        assert_eq!(info.item_grid_area(0), Some((Point { x: 60.0, y: 0.0 }, Size { width: 40.0, height: 50.0 })));
        assert_eq!(
            info.resolve_absolute_grid_area(
                Line::AUTO,
                Line { start: line(1), end: line(2) },
                taffy::style::Direction::Rtl,
                Rect { left: 0.0, right: 100.0, top: 0.0, bottom: 50.0 },
            ),
            Rect { left: 60.0, right: 100.0, top: 0.0, bottom: 50.0 }
        );
        assert_eq!(
            info.resolve_absolute_grid_area(
                Line::AUTO,
                Line { start: GridPlacement::NamedLine("a".into(), 1), end: GridPlacement::NamedLine("b".into(), 1) },
                taffy::style::Direction::Rtl,
                Rect { left: 0.0, right: 100.0, top: 0.0, bottom: 50.0 },
            ),
            Rect { left: 60.0, right: 100.0, top: 0.0, bottom: 50.0 }
        );
        assert_eq!(
            info.resolve_absolute_grid_area(
                Line::AUTO,
                Line { start: line(1), end: GridPlacement::Auto },
                taffy::style::Direction::Rtl,
                Rect { left: 0.0, right: 100.0, top: 0.0, bottom: 50.0 },
            ),
            Rect { left: 0.0, right: 100.0, top: 0.0, bottom: 50.0 }
        );
    }

    /// `Layout::order` reflects document order even when auto-placed items precede definitely placed items
    #[cfg(feature = "grid_lanes")]
    #[test]
    fn grid_lanes_layout_order_follows_document_order() {
        let mut tree = new_test_tree();
        let auto_item =
            tree.new_leaf(Style { size: Size { width: auto(), height: length(20.0) }, ..Default::default() }).unwrap();
        let definite_item = tree
            .new_leaf(Style {
                grid_column: line(2),
                size: Size { width: auto(), height: length(20.0) },
                ..Default::default()
            })
            .unwrap();
        let root = tree
            .new_with_children(
                Style {
                    display: Display::GridLanes,
                    size: Size { width: length(100.0), height: auto() },
                    grid_template_columns: vec![length(50.0), length(50.0)].into(),
                    ..Default::default()
                },
                &[auto_item, definite_item],
            )
            .unwrap();
        tree.compute_layout(root, Size::MAX_CONTENT).unwrap();
        assert_eq!(tree.layout(auto_item).unwrap().order, 0);
        assert_eq!(tree.layout(definite_item).unwrap().order, 1);
    }

    /// Document order is kept beyond `u16::MAX` children
    #[cfg(feature = "grid_lanes")]
    #[test]
    fn grid_lanes_document_order_beyond_u16_max_children() {
        let mut tree = new_test_tree();
        let child_count = u16::MAX as usize + 2;
        let children: Vec<NodeId> = (0..child_count)
            .map(|_| {
                tree.new_leaf(Style { size: Size { width: auto(), height: length(1.0) }, ..Default::default() })
                    .unwrap()
            })
            .collect();
        let root = tree
            .new_with_children(
                Style {
                    display: Display::GridLanes,
                    size: Size { width: length(10.0), height: auto() },
                    grid_template_columns: vec![length(10.0)].into(),
                    ..Default::default()
                },
                &children,
            )
            .unwrap();
        tree.compute_layout(root, Size::MAX_CONTENT).unwrap();
        for index in [0, 1, u16::MAX as usize, u16::MAX as usize + 1] {
            let layout = tree.layout(children[index]).unwrap();
            assert_eq!(layout.order, index as u32);
            assert_eq!(layout.location.y, index as f32);
        }
    }

    /// Lay out a grid lanes container holding a single 100px wide item that spans two columns,
    /// and return its resolved columns
    #[cfg(feature = "grid_lanes")]
    fn intrinsic_auto_repeat_columns(width: f32, grid_template_columns: Vec<GridTemplateComponent<String>>) -> String {
        let mut tree = new_test_tree();
        let item = tree
            .new_leaf(Style {
                grid_column: Line { start: span(2), end: auto() },
                size: Size { width: length(100.0), height: length(20.0) },
                ..Default::default()
            })
            .unwrap();
        let root = tree
            .new_with_children(
                Style {
                    display: Display::GridLanes,
                    size: Size { width: length(width), height: auto() },
                    grid_template_columns: grid_template_columns.into(),
                    ..Default::default()
                },
                &[item],
            )
            .unwrap();
        tree.compute_layout(root, Size::MAX_CONTENT).unwrap();
        let DetailedLayoutInfo::GridLanes(info) = tree.detailed_layout_info(root) else {
            panic!("expected detailed grid lanes info");
        };
        info.grid_template_columns(1.0)
    }

    /// Each track of an intrinsic auto-repeat gets its own hypothetical size, even when another track of the
    /// repeat has the same sizing function. Here the item only makes the first track of the repeat 90px wide
    /// (when it also spans the 10px track), so two repetitions of 90px + 50px fit.
    #[cfg(feature = "grid_lanes")]
    #[test]
    fn grid_lanes_intrinsic_auto_repeat_sizes_tracks_per_repeat_index() {
        use RepetitionCount::AutoFill;
        let columns = intrinsic_auto_repeat_columns(300.0, vec![length(10.0), repeat(AutoFill, vec![auto(), auto()])]);
        assert_eq!(columns.split(' ').count(), 5, "{columns}");
    }

    /// The last track of the hypothetical track listing counts towards the size of its track of the repeat.
    /// Here it is the only one that the item makes 90px wide (when it also spans the 10px track), so only
    /// one repetition of 50px + 90px fits.
    #[cfg(feature = "grid_lanes")]
    #[test]
    fn grid_lanes_intrinsic_auto_repeat_includes_last_hypothetical_track() {
        use RepetitionCount::AutoFill;
        let columns = intrinsic_auto_repeat_columns(
            260.0,
            vec![repeat(AutoFill, vec![min_content(), max_content()]), length(10.0)],
        );
        assert_eq!(columns.split(' ').count(), 3, "{columns}");
    }

    /// `DetailedLayoutInfo::GridLanes` exposes tracks only in the grid axis
    #[cfg(feature = "grid_lanes")]
    #[test]
    fn grid_lanes_info_exposes_only_grid_axis_tracks() {
        let mut tree = new_test_tree();
        let item = tree
            .new_leaf(Style { size: Size { width: length(20.0), height: length(30.0) }, ..Default::default() })
            .unwrap();
        let column_root = tree
            .new_with_children(
                Style {
                    display: Display::GridLanes,
                    size: Size { width: length(100.0), height: length(200.0) },
                    grid_template_columns: vec![length(40.0), length(40.0)].into(),
                    ..Default::default()
                },
                &[item],
            )
            .unwrap();
        tree.compute_layout(column_root, Size::MAX_CONTENT).unwrap();
        let DetailedLayoutInfo::GridLanes(info) = tree.detailed_layout_info(column_root) else {
            panic!("expected detailed grid lanes info");
        };
        assert_eq!(info.grid_axis, AbsoluteAxis::Horizontal);
        assert!(info.rows().is_none());
        assert!(info.columns().is_some());
        assert_eq!(info.grid_template_columns(1.0), "40px 40px");
        assert_eq!(info.grid_template_rows(1.0), "none");

        let row_item = tree
            .new_leaf(Style { size: Size { width: length(30.0), height: length(20.0) }, ..Default::default() })
            .unwrap();
        let row_root = tree
            .new_with_children(
                Style {
                    display: Display::GridLanes,
                    grid_lanes_direction: GridLanesDirection::Row,
                    size: Size { width: length(200.0), height: length(100.0) },
                    grid_template_rows: vec![length(40.0), length(40.0)].into(),
                    ..Default::default()
                },
                &[row_item],
            )
            .unwrap();
        tree.compute_layout(row_root, Size::MAX_CONTENT).unwrap();
        let DetailedLayoutInfo::GridLanes(info) = tree.detailed_layout_info(row_root) else {
            panic!("expected detailed grid lanes info");
        };
        assert_eq!(info.grid_axis, AbsoluteAxis::Vertical);
        assert!(info.rows().is_some());
        assert!(info.columns().is_none());
        assert_eq!(info.grid_template_rows(1.0), "40px 40px");
        assert_eq!(info.grid_template_columns(1.0), "none");
    }

    /// `DetailedGridLanesInfo::items` are in document order, not the internal definite-first order
    #[cfg(feature = "grid_lanes")]
    #[test]
    fn grid_lanes_info_items_preserve_document_order() {
        let mut tree = new_test_tree();
        let auto_item =
            tree.new_leaf(Style { size: Size { width: auto(), height: length(20.0) }, ..Default::default() }).unwrap();
        let definite_item = tree
            .new_leaf(Style {
                grid_column: Line { start: line(2), end: line(3) },
                size: Size { width: auto(), height: length(20.0) },
                ..Default::default()
            })
            .unwrap();
        let root = tree
            .new_with_children(
                Style {
                    display: Display::GridLanes,
                    size: Size { width: length(100.0), height: auto() },
                    grid_template_columns: vec![length(50.0), length(50.0)].into(),
                    ..Default::default()
                },
                &[auto_item, definite_item],
            )
            .unwrap();
        tree.compute_layout(root, Size::MAX_CONTENT).unwrap();
        let DetailedLayoutInfo::GridLanes(info) = tree.detailed_layout_info(root) else {
            panic!("expected detailed grid lanes info");
        };
        assert_eq!(info.items.len(), 2);
        assert_eq!((info.items[0].start, info.items[0].end), (1, 2));
        assert_eq!((info.items[1].start, info.items[1].end), (2, 3));
    }
}
