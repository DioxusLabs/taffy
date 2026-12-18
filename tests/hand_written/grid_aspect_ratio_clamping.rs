//! Regression tests for CSS Sizing 4 aspect-ratio clamping in CSS Grid (issue #1421).
use taffy::prelude::*;
use taffy::{
    Layout, LayoutGridContainer, LayoutInput, LayoutOutput, LayoutPartialTree, Overflow, Point, RequestedAxis, RunMode,
    SizingMode, TraversePartialTree, compute_grid_layout, compute_leaf_layout,
};
use taffy_test_helpers::{TestNodeContext, WritingMode, new_test_tree, test_measure_function};

fn sz(width: f32, height: f32) -> Size<f32> {
    Size { width, height }
}

fn col_grid(w: f32) -> Style {
    Style { display: Display::Grid, grid_template_columns: vec![length(w)], ..Default::default() }
}

fn cell_grid(w: f32, h: f32) -> Style {
    Style {
        display: Display::Grid,
        grid_template_columns: vec![length(w)],
        grid_template_rows: vec![length(h)],
        ..Default::default()
    }
}

fn grid_1fr(w: Dimension, h: Dimension, mw: LengthPercentageAuto, mh: LengthPercentageAuto) -> Style {
    Style {
        display: Display::Grid,
        grid_template_columns: vec![fr(1.0)],
        size: Size { width: w, height: h },
        max_size: Size { width: mw, height: mh },
        aspect_ratio: Some(1.0),
        ..Default::default()
    }
}

fn layout_leaf(grid: Style, child: Style) -> (Size<f32>, Size<f32>) {
    let mut tree: TaffyTree<()> = TaffyTree::new();
    let c = tree.new_leaf(child).unwrap();
    let r = tree.new_with_children(grid, &[c]).unwrap();
    tree.compute_layout(r, Size::MAX_CONTENT).unwrap();
    (tree.layout(r).unwrap().size, tree.layout(c).unwrap().size)
}

fn layout_nested(outer: Style, inner: Style, leaf: Style) -> (Size<f32>, Layout) {
    let mut tree: TaffyTree<()> = TaffyTree::new();
    let a = tree.new_leaf(leaf).unwrap();
    let b = tree.new_with_children(inner, &[a]).unwrap();
    let r = tree.new_with_children(outer, &[b]).unwrap();
    tree.compute_layout(r, Size::MAX_CONTENT).unwrap();
    (tree.layout(r).unwrap().size, *tree.layout(b).unwrap())
}

/// Minimal grid chain tree for direct `compute_grid_layout` parity and `SizingMode` checks.
struct ChainGridTree {
    styles: [Style; 3],
    depth: usize,
}
impl TraversePartialTree for ChainGridTree {
    type ChildIter<'a> = core::iter::Copied<core::slice::Iter<'a, NodeId>>;
    fn child_ids(&self, id: NodeId) -> Self::ChildIter<'_> {
        static CHILDREN: [[NodeId; 1]; 2] = [[NodeId::new(1)], [NodeId::new(2)]];
        let i = usize::from(id);
        if i < self.depth { CHILDREN[i].iter().copied() } else { [].iter().copied() }
    }
    fn child_count(&self, id: NodeId) -> usize {
        usize::from(usize::from(id) < self.depth)
    }
    fn get_child_id(&self, id: NodeId, _: usize) -> NodeId {
        NodeId::new(usize::from(id) as u64 + 1)
    }
}
impl LayoutPartialTree for ChainGridTree {
    type CoreContainerStyle<'a> = &'a Style;
    type CustomIdent = String;
    fn get_core_container_style(&self, id: NodeId) -> Self::CoreContainerStyle<'_> {
        &self.styles[usize::from(id)]
    }
    fn set_unrounded_layout(&mut self, _: NodeId, _: &Layout) {}
    fn compute_child_layout(&mut self, id: NodeId, inputs: LayoutInput) -> LayoutOutput {
        let i = usize::from(id);
        if i < self.depth {
            compute_grid_layout(self, id, inputs)
        } else {
            compute_leaf_layout(inputs, &self.styles[i], |_, _| 0.0, |_, _| Size::ZERO)
        }
    }
}
impl LayoutGridContainer for ChainGridTree {
    type GridContainerStyle<'a> = &'a Style;
    type GridItemStyle<'a> = &'a Style;
    fn get_grid_container_style(&self, id: NodeId) -> Self::GridContainerStyle<'_> {
        &self.styles[usize::from(id)]
    }
    fn get_grid_child_style(&self, id: NodeId) -> Self::GridItemStyle<'_> {
        &self.styles[usize::from(id)]
    }
}

fn run_chain(
    depth: usize,
    styles: [Style; 3],
    run_mode: RunMode,
    axis: RequestedAxis,
    sizing_mode: SizingMode,
    known_dimensions: Size<Option<f32>>,
    parent_size: Size<Option<f32>>,
    available_space: Size<AvailableSpace>,
) -> Size<f32> {
    let mut tree = ChainGridTree { styles, depth };
    compute_grid_layout(
        &mut tree,
        NodeId::new(0),
        LayoutInput {
            run_mode,
            axis,
            sizing_mode,
            known_dimensions,
            known_dimensions_are_definite: Size { width: true, height: true },
            parent_size,
            available_space,
            vertical_margins_are_collapsible: Line::FALSE,
        },
    )
    .size
}

/// Core #1421 (`width: 100%; max-width: 64px; aspect-ratio: 1` in a 400px column) across leaf,
/// measured leaf, nested grid, and flex child items.
#[test]
fn core_issue_1421_across_item_kinds() {
    let item = |display| Style {
        display,
        size: Size { width: percent(1.0), height: auto() },
        max_size: Size { width: length(64.0), height: auto() },
        aspect_ratio: Some(1.0),
        ..Default::default()
    };

    assert_eq!(layout_leaf(col_grid(400.0), item(Display::Block)), (sz(400.0, 64.0), sz(64.0, 64.0)));

    let mut tree = new_test_tree();
    let child = tree
        .new_leaf_with_context(item(Display::Block), TestNodeContext::ahem_text("HH".into(), WritingMode::Horizontal))
        .unwrap();
    let root = tree.new_with_children(col_grid(400.0), &[child]).unwrap();
    tree.compute_layout_with_measure(root, Size::MAX_CONTENT, test_measure_function).unwrap();
    assert_eq!((tree.layout(root).unwrap().size, tree.layout(child).unwrap().size), (sz(400.0, 64.0), sz(64.0, 64.0)));

    let (g, c) = layout_nested(col_grid(400.0), item(Display::Grid), Style::default());
    assert_eq!((g, c.size), (sz(400.0, 64.0), sz(64.0, 64.0)));

    #[cfg(feature = "flexbox")]
    {
        let (g, c) = layout_nested(col_grid(400.0), item(Display::Flex), Style::default());
        assert_eq!((g, c.size), (sz(400.0, 64.0), sz(64.0, 64.0)));
    }
}

/// Conflicting `min > max`, asymmetric `content-box` padding/border + floor, and
/// `SizingMode::ContentSize` definite `known_dimensions` (direct & flex parent).
#[test]
fn conflicting_bounds_box_sizing_and_content_size_mode() {
    let res = layout_leaf(
        col_grid(400.0),
        Style {
            size: Size { width: percent(1.0), height: auto() },
            min_size: Size { width: length(100.0), height: auto() },
            max_size: Size { width: length(64.0), height: auto() },
            aspect_ratio: Some(1.0),
            ..Default::default()
        },
    );
    assert_eq!(res, (sz(400.0, 100.0), sz(100.0, 100.0)));

    // Asymmetric content-box padding/border (pb = 44x24): max 64 -> 108x88; max 0 -> floored 44x24
    let pad = Rect { left: length(20.0), right: length(20.0), top: length(10.0), bottom: length(10.0) };
    let bdr = Rect { left: length(2.0), right: length(2.0), top: length(2.0), bottom: length(2.0) };
    for (max_w, exp) in [(64.0, sz(108.0, 88.0)), (0.0, sz(44.0, 24.0))] {
        let s = Style {
            box_sizing: BoxSizing::ContentBox,
            size: Size { width: percent(1.0), height: auto() },
            max_size: Size { width: length(max_w), height: auto() },
            padding: pad,
            border: bdr,
            aspect_ratio: Some(1.0),
            ..Default::default()
        };
        assert_eq!(layout_leaf(col_grid(400.0), s), (sz(400.0, exp.height), exp));
    }

    // Direct `SizingMode::ContentSize` with definite `known_dimensions` ignores transferred bounds
    let grid_item = grid_1fr(length(200.0), auto(), length(150.0), length(64.0));
    let leaf10 = Style { size: Size { width: auto(), height: length(10.0) }, ..Default::default() };
    let out = run_chain(
        1,
        [grid_item.clone(), leaf10.clone(), Style::default()],
        RunMode::PerformLayout,
        RequestedAxis::Both,
        SizingMode::ContentSize,
        Size { width: Some(150.0), height: Some(64.0) },
        Size { width: Some(400.0), height: Some(400.0) },
        Size { width: AvailableSpace::Definite(400.0), height: AvailableSpace::MaxContent },
    );
    assert_eq!(out, sz(150.0, 64.0));

    #[cfg(feature = "flexbox")]
    {
        let flex =
            Style { display: Display::Flex, size: Size { width: length(400.0), height: auto() }, ..Default::default() };
        assert_eq!(layout_nested(flex, grid_item, leaf10).1.size, sz(150.0, 64.0));
    }
}

/// `stretch` sizing keyword vs explicit `align-self`/`justify-self: stretch` vs `normal` & auto margins.
#[test]
fn stretch_keyword_and_explicit_stretch_alignment_vs_normal() {
    let cell = cell_grid(400.0, 300.0);
    let check = |w, h, mw, mh, mt, js, as_, exp| {
        let s = Style {
            size: Size { width: w, height: h },
            max_size: Size { width: length(mw), height: length(mh) },
            margin: Rect { top: mt, bottom: length(0.0), left: length(0.0), right: length(0.0) },
            aspect_ratio: Some(1.0),
            justify_self: js,
            align_self: as_,
            ..Default::default()
        };
        assert_eq!(layout_leaf(cell.clone(), s).1, exp);
    };

    // `stretch` keyword is definite and ignores transferred opposite-axis bounds
    check(Dimension::stretch(), auto(), 150.0, 64.0, length(0.0), None, None, sz(150.0, 64.0));
    check(percent(1.0), Dimension::stretch(), 64.0, 200.0, length(0.0), None, None, sz(64.0, 200.0));
    check(Dimension::stretch(), length(200.0), 150.0, 64.0, length(0.0), None, None, sz(150.0, 64.0));
    // Explicit `stretch` alignment distorts aspect-ratio; `normal` & auto margins respect it
    check(percent(1.0), auto(), 64.0, 200.0, length(0.0), None, Some(AlignSelf::STRETCH), sz(64.0, 200.0));
    check(auto(), percent(1.0), 200.0, 64.0, length(0.0), Some(AlignSelf::STRETCH), None, sz(200.0, 64.0));
    check(auto(), percent(1.0), 200.0, 64.0, length(0.0), None, None, sz(64.0, 64.0));
    check(percent(1.0), auto(), 64.0, 200.0, auto(), None, Some(AlignSelf::STRETCH), sz(64.0, 64.0));
}

/// CSS Sizing 4 §4.3 content-based automatic minimum on nested grids, `min: 0` / `overflow: hidden`
/// controls, and replaced-element exclusions.
#[test]
fn content_based_automatic_minimum_and_exclusions() {
    let cell = cell_grid(400.0, 300.0);
    let leaf = Style { size: Size { width: length(180.0), height: length(80.0) }, ..Default::default() };
    let base = || Style {
        justify_self: Some(AlignSelf::CENTER),
        align_self: Some(AlignSelf::CENTER),
        ..grid_1fr(auto(), auto(), length(64.0), length(200.0))
    };

    for h in [auto(), Dimension::min_content(), Dimension::max_content(), Dimension::fit_content()] {
        let mut s = base();
        s.size.height = h;
        let c = layout_nested(cell.clone(), s, leaf.clone()).1;
        assert_eq!((c.size, c.location), (sz(64.0, 80.0), Point { x: 168.0, y: 110.0 }));
    }
    for (min_h, ov) in [(length(0.0), Overflow::Visible), (auto(), Overflow::Hidden)] {
        let mut s = base();
        s.min_size.height = min_h;
        s.overflow = Point { x: ov, y: ov };
        let c = layout_nested(cell.clone(), s, leaf.clone()).1;
        assert_eq!((c.size, c.location), (sz(64.0, 64.0), Point { x: 168.0, y: 118.0 }));
    }

    let measure_replaced = |inputs: LayoutInput, _, _: Option<&mut ()>, style: &Style| {
        compute_leaf_layout(inputs, style, |_, _| 0.0, |k, _| sz(k.width.unwrap_or(240.0), k.height.unwrap_or(120.0)))
    };
    let check_replaced = |w, h, mw, mh, exp_g, exp_i| {
        let mut tree: TaffyTree<()> = TaffyTree::new();
        let c = tree
            .new_leaf_with_context(
                Style {
                    item_is_replaced: true,
                    size: Size { width: w, height: h },
                    max_size: Size { width: mw, height: mh },
                    aspect_ratio: Some(2.0),
                    ..Default::default()
                },
                (),
            )
            .unwrap();
        let r = tree.new_with_children(col_grid(400.0), &[c]).unwrap();
        tree.compute_layout_with_measure(r, Size::MAX_CONTENT, measure_replaced).unwrap();
        assert_eq!((tree.layout(r).unwrap().size, tree.layout(c).unwrap().size), (exp_g, exp_i));
    };
    check_replaced(
        Dimension::stretch(),
        Dimension::min_content(),
        length(64.0),
        auto(),
        sz(400.0, 32.0),
        sz(64.0, 32.0),
    );
    check_replaced(
        Dimension::min_content(),
        Dimension::stretch(),
        auto(),
        length(64.0),
        sz(400.0, 64.0),
        sz(128.0, 64.0),
    );
}

/// Intrinsic track consistency (`height: min-content` row, indefinite-column `max-height` transfer,
/// and 3-level Pass 2 `ComputeSize` vs `PerformLayout` parity).
#[test]
fn intrinsic_tracks_indefinite_columns_and_compute_size_parity() {
    for h in [Dimension::min_content(), Dimension::max_content(), Dimension::fit_content()] {
        let s = grid_1fr(Dimension::stretch(), h, length(64.0), auto());
        let (g, c) = layout_nested(
            col_grid(400.0),
            s,
            Style { size: Size { width: auto(), height: length(10.0) }, ..Default::default() },
        );
        assert_eq!((g, c.size), (sz(400.0, 64.0), sz(64.0, 64.0)));
    }

    let outer_row = Style { display: Display::Grid, grid_template_rows: vec![length(400.0)], ..Default::default() };
    let leaf320 = Style { size: Size { width: length(320.0), height: length(20.0) }, ..Default::default() };
    let check_ind = |w, h, mt, align_self, exp_g, exp_i| {
        let s = Style {
            margin: Rect { top: mt, bottom: length(0.0), left: length(0.0), right: length(0.0) },
            align_self,
            ..grid_1fr(w, h, auto(), length(96.0))
        };
        let (g, c) = layout_nested(outer_row.clone(), s, leaf320.clone());
        assert_eq!((g, c.size), (exp_g, exp_i));
    };
    check_ind(auto(), Dimension::min_content(), length(0.0), None, sz(96.0, 400.0), sz(96.0, 96.0));
    check_ind(Dimension::stretch(), Dimension::min_content(), length(0.0), None, sz(96.0, 400.0), sz(96.0, 96.0));
    check_ind(auto(), auto(), length(0.0), Some(AlignSelf::START), sz(96.0, 400.0), sz(96.0, 96.0));
    check_ind(auto(), auto(), auto(), None, sz(96.0, 400.0), sz(96.0, 96.0));
    check_ind(auto(), auto(), length(0.0), None, sz(320.0, 400.0), sz(96.0, 96.0));
    check_ind(auto(), Dimension::stretch(), length(0.0), None, sz(320.0, 400.0), sz(320.0, 96.0));

    let leaf180 = Style { size: Size { width: length(180.0), height: length(80.0) }, ..Default::default() };
    let mid_style = Style {
        display: Display::Grid,
        grid_template_columns: vec![auto()],
        grid_template_rows: vec![auto()],
        ..Default::default()
    };
    for width in [Dimension::min_content(), Dimension::max_content(), Dimension::fit_content()] {
        for height in [auto(), Dimension::stretch()] {
            let inner = grid_1fr(width, height, auto(), length(64.0));
            let exp_inner_w = if height.is_stretch() { 180.0 } else { 64.0 };
            let mut gps =
                vec![Style { display: Display::Grid, grid_template_columns: vec![auto()], ..Default::default() }];
            #[cfg(feature = "flexbox")]
            gps.push(Style { display: Display::Flex, ..Default::default() });
            for gp in gps {
                let mut tree: TaffyTree<()> = TaffyTree::new();
                let l = tree.new_leaf(leaf180.clone()).unwrap();
                let i = tree.new_with_children(inner.clone(), &[l]).unwrap();
                let m = tree.new_with_children(mid_style.clone(), &[i]).unwrap();
                let o = tree.new_with_children(gp, &[m]).unwrap();
                tree.compute_layout(o, Size::MAX_CONTENT).unwrap();
                assert_eq!(tree.layout(o).unwrap().size, sz(180.0, 64.0));
                assert_eq!(tree.layout(m).unwrap().size, sz(180.0, 64.0));
                assert_eq!(tree.layout(i).unwrap().size, sz(exp_inner_w, 64.0));
            }
            for mode in [SizingMode::InherentSize, SizingMode::ContentSize] {
                let run = |rm, ax| {
                    run_chain(
                        2,
                        [mid_style.clone(), inner.clone(), leaf180.clone()],
                        rm,
                        ax,
                        mode,
                        Size::NONE,
                        Size::NONE,
                        Size::MAX_CONTENT,
                    )
                };
                let full = run(RunMode::PerformLayout, RequestedAxis::Both);
                assert_eq!(full, sz(180.0, 64.0));
                assert_eq!(full, run(RunMode::ComputeSize, RequestedAxis::Both));
                assert_eq!(full.width, run(RunMode::ComputeSize, RequestedAxis::Horizontal).width);
                assert_eq!(full.height, run(RunMode::ComputeSize, RequestedAxis::Vertical).height);
            }
        }
    }
}

/// Breakable text with `width: max-content` / `fit-content` must use its actual `min-content`
/// size (not `max-content`) as the CSS Sizing 4 §4.3 automatic minimum floor in Grid track
/// sizing, Grid Lanes stacking-axis contributions, and final item placement.
#[test]
fn breakable_text_keyword_uses_min_content_not_max_content_as_ratio_floor() {
    const W60: &str = "HHHHHH\u{200b}HHHHHH\u{200b}HHHHHH\u{200b}HHHHHH"; // min=60, max=240
    const W80: &str = "HHHHHHHH\u{200b}HHHHHHHH\u{200b}HHHHHHHH\u{200b}HHHHHHHH"; // min=80, max=320

    let run_text = |grid: Style, item: Style, text: &str| {
        let mut tree = new_test_tree();
        let child =
            tree.new_leaf_with_context(item, TestNodeContext::ahem_text(text.into(), WritingMode::Horizontal)).unwrap();
        let root = tree.new_with_children(grid, &[child]).unwrap();
        tree.compute_layout_with_measure(root, Size::MAX_CONTENT, test_measure_function).unwrap();
        (tree.layout(root).unwrap().size, tree.layout(child).unwrap().size)
    };

    // 1. Fixed 200x120 cell: W60 (min=60, max=240) -> 60x60; W80 (min=80, max=320) -> 80x60 (60x60 with min-width: 0)
    for width in [Dimension::max_content(), Dimension::fit_content(), Dimension::min_content()] {
        let style = Style {
            size: Size { width, height: Dimension::stretch() },
            max_size: Size { width: auto(), height: length(60.0) },
            aspect_ratio: Some(1.0),
            ..Default::default()
        };
        assert_eq!(run_text(cell_grid(200.0, 120.0), style.clone(), W60).1, sz(60.0, 60.0));
        assert_eq!(run_text(cell_grid(200.0, 120.0), style.clone(), W80).1, sz(80.0, 60.0));
        assert_eq!(
            run_text(
                cell_grid(200.0, 120.0),
                Style { min_size: Size { width: length(0.0), height: auto() }, ..style },
                W80
            )
            .1,
            sz(60.0, 60.0),
        );
    }

    // 2. Auto column + fixed 120px row: W60 stays 60px wide (not 240px) for both `auto` and `stretch` height
    let row_120 = Style { display: Display::Grid, grid_template_rows: vec![length(120.0)], ..Default::default() };
    for height in [auto(), Dimension::stretch()] {
        let style = Style {
            size: Size { width: Dimension::max_content(), height },
            max_size: Size { width: auto(), height: length(60.0) },
            aspect_ratio: Some(1.0),
            ..Default::default()
        };
        assert_eq!(run_text(row_120.clone(), style, W60), (sz(60.0, 120.0), sz(60.0, 60.0)));
    }

    // 3. Row-oriented Grid Lanes: following 20x20 sibling starts at x=60 (container width 80px, not 260px)
    #[cfg(feature = "grid_lanes")]
    for height in [auto(), Dimension::stretch()] {
        let mut tree = new_test_tree();
        let text_item = tree
            .new_leaf_with_context(
                Style {
                    size: Size { width: Dimension::max_content(), height },
                    max_size: Size { width: auto(), height: length(60.0) },
                    aspect_ratio: Some(1.0),
                    ..Default::default()
                },
                TestNodeContext::ahem_text(W60.into(), WritingMode::Horizontal),
            )
            .unwrap();
        let sibling = tree
            .new_leaf(Style { size: Size { width: length(20.0), height: length(20.0) }, ..Default::default() })
            .unwrap();
        let lanes = tree
            .new_with_children(
                Style { display: Display::GridLanes, grid_template_rows: vec![length(120.0)], ..Default::default() },
                &[text_item, sibling],
            )
            .unwrap();
        tree.compute_layout_with_measure(lanes, Size::MAX_CONTENT, test_measure_function).unwrap();
        assert_eq!(tree.layout(lanes).unwrap().size, sz(80.0, 120.0));
        assert_eq!(tree.layout(text_item).unwrap().size, sz(60.0, 60.0));
        assert_eq!(tree.layout(sibling).unwrap().location, Point { x: 60.0, y: 0.0 });
    }
}
