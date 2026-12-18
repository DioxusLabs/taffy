//! Regression tests for content-sized column flex containers whose children have
//! width-dependent percentage styles, intrinsic cross sizing keywords, or nested wrapping chains.
#[cfg(feature = "flexbox")]
mod flex_column_percent_cross_height {
    use taffy::prelude::*;
    use taffy::{
        Cache, LayoutInput, LayoutOutput, LayoutPartialTree, RequestedAxis, RunMode, SizingMode, compute_cached_layout,
        compute_flexbox_layout,
    };
    use taffy_test_helpers::{TestNodeContext, WritingMode, test_measure_function};

    fn ahem_words(count: usize, chars_per_word: usize) -> TestNodeContext {
        let text = core::iter::repeat_n("H".repeat(chars_per_word), count).collect::<Vec<_>>().join("\u{200b}");
        TestNodeContext::ahem_text(text, WritingMode::Horizontal)
    }

    fn assert_approx(actual: f32, expected: f32, label: &str) {
        assert!((actual - expected).abs() < 0.05, "{label}: expected {expected}, got {actual}");
    }

    fn sized(w: Dimension, h: Dimension) -> Style {
        Style { size: Size { width: w, height: h }, ..Default::default() }
    }

    struct CountingNode {
        style: Style,
        children: Vec<NodeId>,
        cache: Cache,
        layout: Layout,
        ctx: Option<TestNodeContext>,
    }

    struct CountingTree {
        nodes: Vec<CountingNode>,
        compute_calls: usize,
    }

    impl CountingTree {
        fn new() -> Self {
            Self { nodes: Vec::new(), compute_calls: 0 }
        }

        fn leaf(&mut self, style: Style, ctx: Option<TestNodeContext>) -> NodeId {
            let id = NodeId::from(self.nodes.len());
            self.nodes.push(CountingNode {
                style,
                children: Vec::new(),
                cache: Cache::new(),
                layout: Layout::new(),
                ctx,
            });
            id
        }

        fn node(&mut self, style: Style, children: &[NodeId]) -> NodeId {
            let id = NodeId::from(self.nodes.len());
            self.nodes.push(CountingNode {
                style,
                children: children.to_vec(),
                cache: Cache::new(),
                layout: Layout::new(),
                ctx: None,
            });
            id
        }

        fn layout(&self, id: NodeId) -> &Layout {
            &self.nodes[usize::from(id)].layout
        }

        fn leaf_count(&self, id: NodeId) -> usize {
            self.nodes[usize::from(id)].ctx.as_ref().map_or(0, |c| c.count)
        }

        fn clear_caches(&mut self) {
            for node in &mut self.nodes {
                node.cache.clear();
            }
        }

        fn run(
            &mut self,
            node: NodeId,
            run_mode: RunMode,
            sizing_mode: SizingMode,
            axis: RequestedAxis,
            avail: Size<AvailableSpace>,
        ) -> LayoutOutput {
            let input = LayoutInput {
                run_mode,
                sizing_mode,
                axis,
                known_dimensions: Size::NONE,
                known_dimensions_are_definite: Size { width: true, height: true },
                parent_size: Size::NONE,
                available_space: avail,
                vertical_margins_are_collapsible: Line::FALSE,
            };
            self.compute_child_layout(node, input)
        }

        fn layout_root(&mut self, root: NodeId) -> LayoutOutput {
            self.run(root, RunMode::PerformLayout, SizingMode::InherentSize, RequestedAxis::Both, Size::MAX_CONTENT)
        }
    }

    impl taffy::TraversePartialTree for CountingTree {
        type ChildIter<'a> = core::iter::Copied<core::slice::Iter<'a, NodeId>>;
        fn child_ids(&self, p: NodeId) -> Self::ChildIter<'_> {
            self.nodes[usize::from(p)].children.iter().copied()
        }
        fn child_count(&self, p: NodeId) -> usize {
            self.nodes[usize::from(p)].children.len()
        }
        fn get_child_id(&self, p: NodeId, i: usize) -> NodeId {
            self.nodes[usize::from(p)].children[i]
        }
    }

    impl taffy::CacheTree for CountingTree {
        fn cache_get(&self, n: NodeId, i: &LayoutInput) -> Option<LayoutOutput> {
            self.nodes[usize::from(n)].cache.get(i)
        }
        fn cache_store(&mut self, n: NodeId, i: &LayoutInput, o: LayoutOutput) {
            self.nodes[usize::from(n)].cache.store(i, o);
        }
        fn cache_clear(&mut self, n: NodeId) {
            self.nodes[usize::from(n)].cache.clear();
        }
    }

    impl taffy::LayoutPartialTree for CountingTree {
        type CoreContainerStyle<'a> = &'a Style;
        type CustomIdent = String;

        fn get_core_container_style(&self, n: NodeId) -> Self::CoreContainerStyle<'_> {
            &self.nodes[usize::from(n)].style
        }
        fn set_unrounded_layout(&mut self, n: NodeId, l: &Layout) {
            self.nodes[usize::from(n)].layout = *l;
        }
        #[cfg(feature = "calc")]
        fn resolve_calc_value(&self, val: taffy::CalcHandle, basis: f32) -> f32 {
            if val.to_bits() == 0x1000 { 0.5 * basis - 20.0 } else { 0.0 }
        }
        fn compute_child_layout(&mut self, n: NodeId, inputs: LayoutInput) -> LayoutOutput {
            self.compute_calls += 1;
            compute_cached_layout(self, n, inputs, |tree, node, inputs| {
                let idx = usize::from(node);
                if tree.nodes[idx].children.is_empty() {
                    let style = tree.nodes[idx].style.clone();
                    let ctx = tree.nodes[idx].ctx.as_mut();
                    test_measure_function(inputs, node, ctx, &style)
                } else {
                    compute_flexbox_layout(tree, node, inputs)
                }
            })
        }
    }

    impl taffy::LayoutFlexboxContainer for CountingTree {
        type FlexboxContainerStyle<'a> = &'a Style;
        type FlexboxItemStyle<'a> = &'a Style;
        fn get_flexbox_container_style(&self, n: NodeId) -> Self::FlexboxContainerStyle<'_> {
            &self.nodes[usize::from(n)].style
        }
        fn get_flexbox_child_style(&self, c: NodeId) -> Self::FlexboxItemStyle<'_> {
            &self.nodes[usize::from(c)].style
        }
    }

    fn assert_compute_size_parity(tree: &mut CountingTree, node: NodeId, avails: &[Size<AvailableSpace>], label: &str) {
        for &avail in avails {
            for sm in [SizingMode::InherentSize, SizingMode::ContentSize] {
                tree.clear_caches();
                let full = tree.run(node, RunMode::PerformLayout, sm, RequestedAxis::Both, avail);
                for axis in [RequestedAxis::Horizontal, RequestedAxis::Vertical, RequestedAxis::Both] {
                    tree.clear_caches();
                    let cs = tree.run(node, RunMode::ComputeSize, sm, axis, avail);
                    if axis != RequestedAxis::Vertical {
                        assert_approx(cs.size.width, full.size.width, &format!("{label} {sm:?} {axis:?} w"));
                    }
                    if axis != RequestedAxis::Horizontal {
                        assert_approx(cs.size.height, full.size.height, &format!("{label} {sm:?} {axis:?} h"));
                    }
                }
            }
        }
    }

    /// 1. Core wrapping-text bubble no-overlap (`max-width: 78%` + `width: 50%` + nested `max-width: 78%`).
    #[test]
    fn bubble_wrapping_text_percent_width_and_nested_max_width_no_overlap() {
        let bubble_style = Style {
            flex_direction: FlexDirection::Column,
            align_self: Some(AlignSelf::FLEX_START),
            max_size: Size { width: percent(0.78), height: auto() },
            ..Default::default()
        };
        let col_400 = Style { flex_direction: FlexDirection::Column, ..sized(length(400.0), auto()) };

        // Direct bubble (312px) with `width: 50%` text (156px -> 4 lines = 40px) + following sibling.
        let mut t = CountingTree::new();
        let text = t.leaf(sized(percent(0.5), auto()), Some(ahem_words(12, 4)));
        let bubble = t.node(bubble_style.clone(), &[text]);
        let sib = t.leaf(sized(auto(), length(20.0)), None);
        let root = t.node(col_400.clone(), &[bubble, sib]);
        t.layout_root(root);
        assert_approx(t.layout(bubble).size.width, 312.0, "bubble.w");
        assert_approx(t.layout(bubble).size.height, 40.0, "bubble.h");
        assert_approx(t.layout(text).size.width, 156.0, "text.w");
        assert_approx(t.layout(sib).location.y, 40.0, "sib.y");

        // Nested `max-width: 78%` columns: outer 312px, inner 243.36px (6 words/line -> 2 lines = 20px).
        let mut n = CountingTree::new();
        let leaf = n.leaf(Style::default(), Some(ahem_words(10, 4)));
        let inner = n.node(bubble_style.clone(), &[leaf]);
        let outer = n.node(bubble_style, &[inner]);
        let after = n.leaf(sized(auto(), length(20.0)), None);
        let nroot = n.node(col_400, &[outer, after]);
        n.layout_root(nroot);
        assert_approx(n.layout(outer).size.width, 312.0, "outer.w");
        assert_approx(n.layout(inner).size.width, 243.36, "inner.w");
        assert_approx(n.layout(outer).size.height, 20.0, "outer.h");
        assert_approx(n.layout(after).location.y, 20.0, "after.y");
    }

    /// 2. `calc(% + px)` cross width resolution and `ComputeSize` vs `PerformLayout` parity.
    #[test]
    fn calc_cross_width_and_compute_size_parity() {
        #[cfg(feature = "calc")]
        {
            let mut t = CountingTree::new();
            let calc_w = Dimension::calc(taffy::CalcHandle::from_bits(0x1000)); // 50% - 20px
            let text = t.leaf(sized(calc_w, auto()), Some(ahem_words(8, 4)));
            let col = t.node(
                Style {
                    flex_direction: FlexDirection::Column,
                    align_self: Some(AlignSelf::FLEX_START),
                    max_size: Size { width: length(280.0), height: auto() },
                    ..Default::default()
                },
                &[text],
            );
            let sib = t.leaf(sized(auto(), length(20.0)), None);
            let root =
                t.node(Style { flex_direction: FlexDirection::Column, ..sized(length(320.0), auto()) }, &[col, sib]);
            t.layout_root(root);
            assert_approx(t.layout(col).size.width, 280.0, "calc col.w");
            assert_approx(t.layout(text).size.width, 120.0, "calc text.w");
            assert_approx(t.layout(col).size.height, 30.0, "calc col.h");
            assert_approx(t.layout(sib).location.y, 30.0, "calc sib.y");
            assert_compute_size_parity(
                &mut t,
                col,
                &[
                    Size::MAX_CONTENT,
                    Size::MIN_CONTENT,
                    Size { width: AvailableSpace::Definite(280.0), height: AvailableSpace::MaxContent },
                ],
                "calc col",
            );
        }

        // Parity across single-line and wrapping columns with percentage text and aspect-ratio.
        for wrap in [FlexWrap::NoWrap, FlexWrap::Wrap] {
            let mut t = CountingTree::new();
            let a = t.leaf(sized(length(160.0), length(20.0)), None);
            let b = t.leaf(sized(percent(0.5), auto()), Some(ahem_words(6, 4)));
            let col = t.node(
                Style {
                    flex_direction: FlexDirection::Column,
                    flex_wrap: wrap,
                    max_size: Size { width: auto(), height: length(100.0) },
                    aspect_ratio: Some(2.0),
                    ..Default::default()
                },
                &[a, b],
            );
            assert_compute_size_parity(
                &mut t,
                col,
                &[
                    Size::MAX_CONTENT,
                    Size::MIN_CONTENT,
                    Size { width: AvailableSpace::MinContent, height: AvailableSpace::MaxContent },
                    Size { width: AvailableSpace::Definite(240.0), height: AvailableSpace::MaxContent },
                ],
                &format!("parity {wrap:?}"),
            );
        }
    }

    /// 3. Fixed-box CSS Flexbox §9.9.2 `min-content`/`max-content` wrapping columns + intrinsic controls.
    #[test]
    fn intrinsic_keyword_wrapping_column_controls() {
        let cases = [
            ("A", Dimension::max_content(), Dimension::min_content(), length(100.0), 80.0, 95.0, 70.0),
            ("B", Dimension::min_content(), Dimension::min_content(), length(100.0), 80.0, 95.0, 70.0),
            ("C", Dimension::min_content(), auto(), length(100.0), 80.0, 95.0, 70.0),
            ("D", Dimension::min_content(), Dimension::fit_content(), length(100.0), 80.0, 95.0, 70.0),
            (
                "min-content-root_max-content-row",
                Dimension::min_content(),
                Dimension::max_content(),
                auto(),
                160.0,
                75.0,
                50.0,
            ),
        ];
        let mut wraps = vec![FlexWrap::Wrap, FlexWrap::WrapReverse];
        #[cfg(feature = "flexbox_balance")]
        wraps.push(FlexWrap::Balance);

        for &(name, root_w, row_w, row_max_w, exp_w, exp_h, exp_row_h) in &cases {
            for &wrap in &wraps {
                let mut t = CountingTree::new();
                let a = t.leaf(sized(length(40.0), length(20.0)), None);
                let b = t.leaf(sized(length(40.0), length(20.0)), None);
                let pair = t.node(Style { flex_wrap: FlexWrap::Wrap, ..Default::default() }, &[a, b]);
                let c = t.leaf(sized(length(80.0), length(50.0)), None);
                let row = t.node(
                    Style {
                        flex_wrap: FlexWrap::Wrap,
                        max_size: Size { width: row_max_w, height: auto() },
                        ..sized(row_w, auto())
                    },
                    &[pair, c],
                );
                let d = t.leaf(sized(length(70.0), length(25.0)), None);
                let col = t.node(
                    Style {
                        flex_direction: FlexDirection::Column,
                        flex_wrap: wrap,
                        max_size: Size { width: auto(), height: length(100.0) },
                        ..Default::default()
                    },
                    &[row, d],
                );
                let root = t.node(Style { flex_direction: FlexDirection::Column, ..sized(root_w, auto()) }, &[col]);
                let out = t.layout_root(root);
                assert_approx(out.size.width, exp_w, &format!("{name} {wrap:?} root.w"));
                assert_approx(out.size.height, exp_h, &format!("{name} {wrap:?} root.h"));
                assert_approx(t.layout(row).size.height, exp_row_h, &format!("{name} {wrap:?} row.h"));
                assert_approx(t.layout(d).location.y, exp_row_h, &format!("{name} {wrap:?} d.y"));
                if wrap == FlexWrap::Wrap {
                    assert_compute_size_parity(&mut t, col, &[Size::MAX_CONTENT, Size::MIN_CONTENT], name);
                }
            }
        }

        // CSS Flexbox §9.9.2: min-content width of multi-line column is max(80, 70) = 80 even when wrapping.
        let mut t = CountingTree::new();
        let a = t.leaf(sized(length(80.0), length(60.0)), None);
        let b = t.leaf(sized(length(70.0), length(60.0)), None);
        let col = t.node(
            Style {
                flex_direction: FlexDirection::Column,
                flex_wrap: FlexWrap::Wrap,
                max_size: Size { width: auto(), height: length(100.0) },
                ..sized(Dimension::min_content(), auto())
            },
            &[a, b],
        );
        let out = t.layout_root(col);
        assert_approx(out.size.width, 80.0, "min-content multiline col.w");
        assert_approx(out.size.height, 60.0, "min-content multiline col.h");

        // Auto-width wrapping column with stretched `max-content` row containing 50% wrapping text (`240x80`).
        let mut t = CountingTree::new();
        let txt = t.leaf(sized(percent(0.5), auto()), Some(ahem_words(6, 4)));
        let row = t.node(sized(Dimension::max_content(), auto()), &[txt]);
        let s60 = t.leaf(sized(auto(), length(60.0)), None);
        let col = t.node(
            Style {
                flex_direction: FlexDirection::Column,
                flex_wrap: FlexWrap::Wrap,
                align_self: Some(AlignSelf::FLEX_START),
                max_size: Size { width: auto(), height: length(100.0) },
                ..Default::default()
            },
            &[row, s60],
        );
        let sib = t.leaf(sized(auto(), length(20.0)), None);
        let root = t.node(Style { flex_direction: FlexDirection::Column, ..sized(length(320.0), auto()) }, &[col, sib]);
        t.layout_root(root);
        assert_approx(t.layout(col).size.width, 240.0, "wrap max-content row col.w");
        assert_approx(t.layout(col).size.height, 80.0, "wrap max-content row col.h");
        assert_approx(t.layout(sib).location.y, 80.0, "wrap max-content row sib.y");

        // Fixed-width columns with intrinsic cross-width keywords + `aspect-ratio: 1` preserve ratio height.
        let ratio_cases = [
            ("fit-content@150", 150.0, Dimension::fit_content(), 150.0, 150.0),
            ("fit-content@300", 300.0, Dimension::fit_content(), 240.0, 240.0),
            ("min-content@150", 150.0, Dimension::min_content(), 60.0, 60.0),
            ("max-content@150", 150.0, Dimension::max_content(), 240.0, 240.0),
            ("fit-content(100)@150", 150.0, Dimension::fit_content_px(100.0), 100.0, 100.0),
        ];
        for &(label, col_w, item_w, exp_w, exp_h) in &ratio_cases {
            let mut t = CountingTree::new();
            let item = t.leaf(Style { aspect_ratio: Some(1.0), ..sized(item_w, auto()) }, Some(ahem_words(4, 6)));
            let root = t.node(Style { flex_direction: FlexDirection::Column, ..sized(length(col_w), auto()) }, &[item]);
            let out = t.layout_root(root);
            assert_approx(t.layout(item).size.width, exp_w, &format!("{label} item.w"));
            assert_approx(t.layout(item).size.height, exp_h, &format!("{label} item.h"));
            assert_approx(out.size.height, exp_h, &format!("{label} root.h"));
        }

        // Row controls: `300x150` row with 4x6-char Ahem text + `height: fit-content; aspect-ratio: 1`
        // stays untouched by column-only keyword handling (240px for flex-start, 150px for stretch, never 60px).
        for (align, exp_w) in [(Some(AlignSelf::FLEX_START), 240.0), (None, 150.0)] {
            let mut t = CountingTree::new();
            let item = t.leaf(
                Style { align_self: align, aspect_ratio: Some(1.0), ..sized(auto(), Dimension::fit_content()) },
                Some(ahem_words(4, 6)),
            );
            let root = t.node(sized(length(300.0), length(150.0)), &[item]);
            t.layout_root(root);
            assert_approx(t.layout(item).size.width, exp_w, &format!("row height:fit-content {align:?} item.w"));
        }

        // Definite-height wrapping auto-width column resolves percentage width children (`100x20` + `200x20`).
        let mut t = CountingTree::new();
        let text = t.leaf(sized(percent(0.5), auto()), Some(ahem_words(2, 6)));
        let wide = t.leaf(sized(length(200.0), length(20.0)), None);
        let col = t.node(
            Style { flex_direction: FlexDirection::Column, flex_wrap: FlexWrap::Wrap, ..sized(auto(), length(100.0)) },
            &[text, wide],
        );
        let out = t.layout_root(col);
        assert_approx(out.size.width, 200.0, "def-h wrap col.w");
        assert_approx(out.size.height, 100.0, "def-h wrap col.h");
        assert_approx(t.layout(text).size.width, 100.0, "def-h wrap text.w");
        assert_approx(t.layout(text).size.height, 20.0, "def-h wrap text.h");
        assert_compute_size_parity(&mut t, col, &[Size::MAX_CONTENT, Size::MIN_CONTENT], "def-h wrap col");
    }

    /// 4. Bounded linear complexity guard: depth-12 single-line + depth-64 wrapping keyword columns.
    #[test]
    fn nested_percent_and_wrapping_keyword_columns_stay_linear() {
        // Depth-12 single-line nested `max-width: 95%` columns
        let mut t = CountingTree::new();
        let leaf = t.leaf(Style::default(), Some(ahem_words(12, 4)));
        let mut cur = leaf;
        for _ in 0..12 {
            cur = t.node(
                Style {
                    flex_direction: FlexDirection::Column,
                    align_self: Some(AlignSelf::FLEX_START),
                    max_size: Size { width: percent(0.95), height: auto() },
                    ..Default::default()
                },
                &[cur],
            );
        }
        let root = t.node(Style { flex_direction: FlexDirection::Column, ..sized(length(400.0), auto()) }, &[cur]);
        t.layout_root(root);
        assert_approx(t.layout(leaf).size.width, 400.0 * 0.95_f32.powi(12), "d12 leaf.w");
        assert!(t.compute_calls <= 220, "d12 calls blew up (main was 600): {}", t.compute_calls);
        assert!(t.leaf_count(leaf) <= 20, "d12 leaf measures blew up (main was 39): {}", t.leaf_count(leaf));

        // Depth-64 wrapping `max-content` & `min-content` columns (both max-height and definite height)
        for (label, kw, def_h) in [
            ("max-content", Dimension::max_content(), false),
            ("min-content", Dimension::min_content(), false),
            ("max-content def-h", Dimension::max_content(), true),
        ] {
            let mut t = CountingTree::new();
            let leaf = t.leaf(Style::default(), Some(ahem_words(10, 4)));
            let mut cur = leaf;
            for _ in 0..64 {
                let sib = t.leaf(sized(length(20.0), length(20.0)), None);
                cur = t.node(
                    Style {
                        flex_direction: FlexDirection::Column,
                        flex_wrap: FlexWrap::Wrap,
                        max_size: Size { width: percent(0.95), height: if def_h { auto() } else { length(200.0) } },
                        padding: Rect::percent(0.01),
                        ..sized(kw, if def_h { length(100.0) } else { auto() })
                    },
                    &[cur, sib],
                );
            }
            let root = t.node(Style { flex_direction: FlexDirection::Column, ..sized(length(320.0), auto()) }, &[cur]);
            t.layout_root(root);
            assert!(t.compute_calls <= 3_500, "d64 {label} calls blew up: {}", t.compute_calls);
            assert!(t.leaf_count(leaf) <= 16, "d64 {label} leaf measures blew up: {}", t.leaf_count(leaf));
        }
    }
}
