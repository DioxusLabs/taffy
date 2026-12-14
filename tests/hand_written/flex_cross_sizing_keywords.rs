//! Hand-written tests for cross-axis sizing keywords during flexbox main sizing.
//!
//! Covers features not yet supported by Chrome XML fixtures (`fit-content(<length-percentage>)`),
//! leaf measurement callback-count guards, and concise table-driven spec invariants.
#![cfg(feature = "flexbox")]

use taffy::prelude::*;
use taffy::{Overflow, Point};
use taffy_test_helpers::{TestNodeContext, WritingMode, new_test_tree, test_measure_function};

/// Four six-character words with soft wrapping opportunities between them.
/// Min-content size: 60px. Max-content size: 240px.
fn wrapping_text(writing_mode: WritingMode) -> TestNodeContext {
    TestNodeContext::ahem_text("XXXXXX\u{200b}XXXXXX\u{200b}XXXXXX\u{200b}XXXXXX".to_string(), writing_mode)
}

fn layout_pair(container_style: Style, item_style: Style, context: TestNodeContext) -> (Size<f32>, Size<f32>) {
    let mut taffy = new_test_tree();
    let child = taffy.new_leaf_with_context(item_style, context).unwrap();
    let root = taffy.new_with_children(container_style, &[child]).unwrap();
    taffy.compute_layout_with_measure(root, Size::MAX_CONTENT, test_measure_function).unwrap();
    (taffy.layout(root).unwrap().size, taffy.layout(child).unwrap().size)
}

fn layout_item(container_style: Style, item_style: Style, context: TestNodeContext) -> Size<f32> {
    layout_pair(container_style, item_style, context).1
}

fn col_container(width: f32, height: Dimension) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        size: Size { width: Dimension::length(width), height },
        ..Default::default()
    }
}

fn row_container(width: Dimension, height: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        size: Size { width, height: Dimension::length(height) },
        ..Default::default()
    }
}

#[test]
fn functional_fit_content_limits_in_column_and_row() {
    // Column & row functional fit-content(100px) and fit-content(50%) across align-self modes.
    for align_self in [Some(AlignSelf::FLEX_START), None] {
        for (width, expected) in [
            (Dimension::fit_content_px(100.0), Size { width: 100.0, height: 40.0 }),
            (Dimension::fit_content_percent(0.5), Size { width: 160.0, height: 20.0 }),
        ] {
            let size = layout_item(
                col_container(320.0, Dimension::auto()),
                Style { align_self, size: Size { width, height: Dimension::auto() }, ..Default::default() },
                wrapping_text(WritingMode::Horizontal),
            );
            assert_eq!(size, expected, "col align_self={align_self:?} w={width:?}");
        }

        for (height, expected) in [
            (Dimension::fit_content_px(100.0), Size { width: 40.0, height: 100.0 }),
            (Dimension::fit_content_percent(0.5), Size { width: 20.0, height: 160.0 }),
        ] {
            let size = layout_item(
                row_container(Dimension::auto(), 320.0),
                Style { align_self, size: Size { width: Dimension::auto(), height }, ..Default::default() },
                wrapping_text(WritingMode::Vertical),
            );
            assert_eq!(size, expected, "row align_self={align_self:?} h={height:?}");
        }
    }

    // Functional fit-content limit is clamped by max-width before main-size measurement.
    let clamped = layout_item(
        col_container(320.0, Dimension::auto()),
        Style {
            align_self: Some(AlignSelf::FLEX_START),
            size: Size { width: Dimension::fit_content_px(200.0), height: Dimension::auto() },
            max_size: Size { width: LengthPercentageAuto::length(100.0), height: LengthPercentageAuto::auto() },
            ..Default::default()
        },
        wrapping_text(WritingMode::Horizontal),
    );
    assert_eq!(clamped, Size { width: 100.0, height: 40.0 });

    // Functional fit-content(px) and fit-content(%) respect box-sizing (content-box adds padding).
    for (width, box_sizing, expected) in [
        (Dimension::fit_content_px(120.0), BoxSizing::ContentBox, Size { width: 140.0, height: 20.0 }),
        (Dimension::fit_content_px(120.0), BoxSizing::BorderBox, Size { width: 120.0, height: 40.0 }),
        (Dimension::fit_content_percent(0.5), BoxSizing::ContentBox, Size { width: 180.0, height: 20.0 }),
        (Dimension::fit_content_percent(0.5), BoxSizing::BorderBox, Size { width: 160.0, height: 20.0 }),
    ] {
        let size = layout_item(
            col_container(320.0, Dimension::auto()),
            Style {
                align_self: Some(AlignSelf::FLEX_START),
                box_sizing,
                size: Size { width, height: Dimension::auto() },
                padding: Rect { left: length(10.0), right: length(10.0), ..Rect::zero() },
                ..Default::default()
            },
            wrapping_text(WritingMode::Horizontal),
        );
        assert_eq!(size, expected, "w={width:?} box_sizing={box_sizing:?}");
    }
}

#[test]
fn keyword_aspect_ratio_avoids_speculative_leaf_measurements() {
    // 1. Empty column explicit main-size growth: 2 leaf measure calls.
    let mut taffy = new_test_tree();
    let leaf = taffy
        .new_leaf_with_context(
            Style {
                align_self: Some(AlignSelf::FLEX_START),
                size: Size { width: Dimension::min_content(), height: Dimension::length(50.0) },
                flex_grow: 1.0,
                aspect_ratio: Some(1.0),
                ..Default::default()
            },
            TestNodeContext::zero(),
        )
        .unwrap();
    let root = taffy.new_with_children(col_container(150.0, Dimension::length(150.0)), &[leaf]).unwrap();
    taffy.compute_layout_with_measure(root, Size::MAX_CONTENT, test_measure_function).unwrap();
    assert_eq!(taffy.layout(leaf).unwrap().size, Size { width: 150.0, height: 150.0 });
    assert!(taffy.get_node_context(leaf).unwrap().count <= 2);

    // 2. Horizontal row, four wrapping words: <= 3 leaf measure calls.
    let mut taffy = new_test_tree();
    let leaf = taffy
        .new_leaf_with_context(
            Style {
                align_self: Some(AlignSelf::FLEX_START),
                size: Size { width: Dimension::auto(), height: Dimension::max_content() },
                aspect_ratio: Some(1.0),
                ..Default::default()
            },
            wrapping_text(WritingMode::Horizontal),
        )
        .unwrap();
    let root = taffy.new_with_children(row_container(Dimension::length(300.0), 150.0), &[leaf]).unwrap();
    taffy.compute_layout_with_measure(root, Size::MAX_CONTENT, test_measure_function).unwrap();
    assert_eq!(taffy.layout(leaf).unwrap().size, Size { width: 240.0, height: 240.0 });
    assert!(taffy.get_node_context(leaf).unwrap().count <= 3);

    // 3. Eight nested fit-content columns with aspect-ratio (empty: <= 9, text: <= 6).
    for (context, expected_size, max_count) in [
        (TestNodeContext::zero(), Size::ZERO, 9),
        (wrapping_text(WritingMode::Horizontal), Size { width: 150.0, height: 150.0 }, 6),
    ] {
        let mut taffy = new_test_tree();
        let style = Style {
            align_self: Some(AlignSelf::FLEX_START),
            flex_direction: FlexDirection::Column,
            size: Size { width: Dimension::fit_content(), height: Dimension::auto() },
            aspect_ratio: Some(1.0),
            ..Default::default()
        };
        let leaf = taffy.new_leaf_with_context(style.clone(), context).unwrap();
        let mut current = leaf;
        for _ in 0..8 {
            current = taffy.new_with_children(style.clone(), &[current]).unwrap();
        }
        let root = taffy.new_with_children(col_container(150.0, Dimension::auto()), &[current]).unwrap();
        taffy.compute_layout_with_measure(root, Size::MAX_CONTENT, test_measure_function).unwrap();
        assert_eq!(taffy.layout(leaf).unwrap().size, expected_size);
        assert!(taffy.get_node_context(leaf).unwrap().count <= max_count);
    }
}

#[test]
fn conflicting_min_max_and_content_box_aspect_ratio_transfer() {
    // Conflicting min-width > max-width on width: max-content: min wins during measurement.
    let size = layout_item(
        col_container(200.0, Dimension::auto()),
        Style {
            align_self: Some(AlignSelf::FLEX_START),
            size: Size { width: Dimension::max_content(), height: Dimension::auto() },
            min_size: Size { width: LengthPercentageAuto::length(150.0), height: LengthPercentageAuto::auto() },
            max_size: Size { width: LengthPercentageAuto::length(80.0), height: LengthPercentageAuto::auto() },
            ..Default::default()
        },
        wrapping_text(WritingMode::Horizontal),
    );
    assert_eq!(size, Size { width: 150.0, height: 20.0 });

    // Content-box vs border-box aspect-ratio transfer for stretch and fit-content in column & row.
    for (box_sizing, col_stretch_h, row_stretch_w, row_fit_h) in
        [(BoxSizing::ContentBox, 140.0, 560.0, 280.0), (BoxSizing::BorderBox, 160.0, 640.0, 240.0)]
    {
        let col_stretch = layout_item(
            col_container(320.0, Dimension::auto()),
            Style {
                align_self: Some(AlignSelf::FLEX_START),
                box_sizing,
                size: Size { width: Dimension::stretch(), height: Dimension::auto() },
                padding: Rect { left: length(20.0), right: length(20.0), ..Rect::zero() },
                aspect_ratio: Some(2.0),
                ..Default::default()
            },
            TestNodeContext::zero(),
        );
        assert_eq!(col_stretch, Size { width: 320.0, height: col_stretch_h });

        let row_stretch = layout_item(
            row_container(Dimension::auto(), 320.0),
            Style {
                align_self: Some(AlignSelf::FLEX_START),
                box_sizing,
                size: Size { width: Dimension::auto(), height: Dimension::stretch() },
                padding: Rect { top: length(20.0), bottom: length(20.0), ..Rect::zero() },
                aspect_ratio: Some(2.0),
                ..Default::default()
            },
            TestNodeContext::zero(),
        );
        assert_eq!(row_stretch, Size { width: row_stretch_w, height: 320.0 });

        let row_fit = layout_item(
            row_container(Dimension::auto(), 150.0),
            Style {
                align_self: Some(AlignSelf::FLEX_START),
                box_sizing,
                size: Size { width: Dimension::auto(), height: Dimension::fit_content() },
                padding: Rect { top: length(20.0), bottom: length(20.0), ..Rect::zero() },
                aspect_ratio: Some(1.0),
                ..Default::default()
            },
            wrapping_text(WritingMode::Horizontal),
        );
        assert_eq!(row_fit, Size { width: 240.0, height: row_fit_h });
    }
}

#[test]
fn definite_flex_basis_and_automatic_minimum_with_aspect_ratio() {
    // Definite flex-basis (50px) with cross min (100px) and aspect-ratio: 1:
    // min-main: auto applies §4.5 transferred minimum (100px), while min-main: 0 or overflow: hidden keeps 50px.
    for cross_dim in [Dimension::length(90.0), Dimension::auto(), Dimension::max_content()] {
        for (min_main, overflow, expected_main) in [
            (LengthPercentageAuto::auto(), Overflow::Visible, 100.0),
            (LengthPercentageAuto::length(0.0), Overflow::Visible, 50.0),
            (LengthPercentageAuto::auto(), Overflow::Hidden, 50.0),
        ] {
            let row_item = layout_item(
                row_container(Dimension::length(300.0), 150.0),
                Style {
                    align_self: Some(AlignSelf::FLEX_START),
                    flex_basis: Dimension::length(50.0),
                    size: Size { width: Dimension::auto(), height: cross_dim },
                    min_size: Size { width: min_main, height: LengthPercentageAuto::length(100.0) },
                    overflow: Point { x: overflow, y: overflow },
                    aspect_ratio: Some(1.0),
                    ..Default::default()
                },
                TestNodeContext::zero(),
            );
            assert_eq!(row_item, Size { width: expected_main, height: 100.0 });

            let col_item = layout_item(
                col_container(150.0, Dimension::length(300.0)),
                Style {
                    align_self: Some(AlignSelf::FLEX_START),
                    flex_basis: Dimension::length(50.0),
                    size: Size { width: cross_dim, height: Dimension::auto() },
                    min_size: Size { width: LengthPercentageAuto::length(100.0), height: min_main },
                    overflow: Point { x: overflow, y: overflow },
                    aspect_ratio: Some(1.0),
                    ..Default::default()
                },
                TestNodeContext::zero(),
            );
            assert_eq!(col_item, Size { width: 100.0, height: expected_main });
        }
    }
}

#[test]
fn post_flex_shrink_and_grow_updates_ratio_dependent_cross_size() {
    // Column shrink with width: max-content + aspect-ratio: 1 updates cross width from post-flex height.
    for (container_h, min_w, box_sizing, pad_x, expected) in [
        (90.0, LengthPercentageAuto::auto(), BoxSizing::BorderBox, 0.0, Size { width: 90.0, height: 90.0 }),
        (30.0, LengthPercentageAuto::auto(), BoxSizing::BorderBox, 0.0, Size { width: 30.0, height: 30.0 }),
        (90.0, LengthPercentageAuto::length(120.0), BoxSizing::BorderBox, 0.0, Size { width: 120.0, height: 90.0 }),
        (90.0, LengthPercentageAuto::auto(), BoxSizing::ContentBox, 20.0, Size { width: 130.0, height: 90.0 }),
    ] {
        let size = layout_item(
            col_container(150.0, Dimension::length(container_h)),
            Style {
                align_self: Some(AlignSelf::FLEX_START),
                box_sizing,
                size: Size { width: Dimension::max_content(), height: Dimension::auto() },
                min_size: Size { width: min_w, height: LengthPercentageAuto::length(0.0) },
                padding: Rect { left: length(pad_x), right: length(pad_x), ..Rect::zero() },
                aspect_ratio: Some(1.0),
                ..Default::default()
            },
            wrapping_text(WritingMode::Horizontal),
        );
        assert_eq!(size, expected);
    }

    // Post-flex growth in a row with height: min-content + aspect-ratio: 1 updates cross height.
    let row_grown = layout_item(
        row_container(Dimension::length(150.0), 150.0),
        Style {
            align_self: Some(AlignSelf::FLEX_START),
            size: Size { width: Dimension::length(50.0), height: Dimension::min_content() },
            flex_grow: 1.0,
            aspect_ratio: Some(1.0),
            ..Default::default()
        },
        TestNodeContext::zero(),
    );
    assert_eq!(row_grown, Size { width: 150.0, height: 150.0 });
}

#[test]
fn ratio_dependent_column_width_min_content_floor_and_replaced_exclusion() {
    // CSS Sizing 4 §4.3: non-replaced column item whose width is ratio-dependent on an explicit
    // height floors width at min-content width (60px) across auto/min-content/max-content/fit-content.
    for width in [Dimension::auto(), Dimension::min_content(), Dimension::max_content(), Dimension::fit_content()] {
        for (flex_basis, expected) in [
            (Dimension::length(30.0), Size { width: 60.0, height: 30.0 }),
            (Dimension::length(70.0), Size { width: 70.0, height: 70.0 }),
        ] {
            let size = layout_item(
                col_container(150.0, Dimension::length(300.0)),
                Style {
                    align_self: Some(AlignSelf::FLEX_START),
                    flex_basis,
                    size: Size { width, height: Dimension::length(60.0) },
                    min_size: Size { width: LengthPercentageAuto::auto(), height: LengthPercentageAuto::length(0.0) },
                    aspect_ratio: Some(1.0),
                    ..Default::default()
                },
                wrapping_text(WritingMode::Horizontal),
            );
            assert_eq!(size, expected, "w={width:?} fb={flex_basis:?}");
        }
    }

    // Controls: min-width: 0, overflow: hidden, height: auto disable the §4.3 floor; max-width caps it.
    for (height, min_w, max_w, overflow_y, expected_w) in [
        (
            Dimension::length(60.0),
            LengthPercentageAuto::length(0.0),
            LengthPercentageAuto::auto(),
            Overflow::Visible,
            30.0,
        ),
        (Dimension::length(60.0), LengthPercentageAuto::auto(), LengthPercentageAuto::auto(), Overflow::Hidden, 30.0),
        (
            Dimension::length(60.0),
            LengthPercentageAuto::auto(),
            LengthPercentageAuto::length(45.0),
            Overflow::Visible,
            45.0,
        ),
        (Dimension::auto(), LengthPercentageAuto::auto(), LengthPercentageAuto::auto(), Overflow::Visible, 30.0),
    ] {
        let size = layout_item(
            col_container(150.0, Dimension::length(300.0)),
            Style {
                align_self: Some(AlignSelf::FLEX_START),
                flex_basis: Dimension::length(30.0),
                size: Size { width: Dimension::max_content(), height },
                min_size: Size { width: min_w, height: LengthPercentageAuto::length(0.0) },
                max_size: Size { width: max_w, height: LengthPercentageAuto::auto() },
                overflow: Point { x: Overflow::Visible, y: overflow_y },
                aspect_ratio: Some(1.0),
                ..Default::default()
            },
            wrapping_text(WritingMode::Horizontal),
        );
        assert_eq!(size, Size { width: expected_w, height: 30.0 });
    }

    // CSS Sizing 4 §4.3 excludes replaced elements: 100x100 replaced leaf tracks post-flex height directly.
    for width in [Dimension::auto(), Dimension::min_content(), Dimension::max_content(), Dimension::fit_content()] {
        for (flex_basis, expected) in [
            (Dimension::auto(), Size { width: 60.0, height: 60.0 }),
            (Dimension::length(30.0), Size { width: 30.0, height: 30.0 }),
            (Dimension::length(70.0), Size { width: 70.0, height: 70.0 }),
        ] {
            let size = layout_item(
                col_container(150.0, Dimension::length(300.0)),
                Style {
                    item_is_replaced: true,
                    align_self: Some(AlignSelf::FLEX_START),
                    flex_basis,
                    size: Size { width, height: Dimension::length(60.0) },
                    min_size: Size { width: LengthPercentageAuto::auto(), height: LengthPercentageAuto::length(0.0) },
                    aspect_ratio: Some(1.0),
                    ..Default::default()
                },
                TestNodeContext::aspect_ratio(100.0, 1.0),
            );
            assert_eq!(size, expected, "replaced w={width:?} fb={flex_basis:?}");
        }
    }
}

#[test]
fn indefinite_width_column_preserves_pre_flex_width_on_grow_and_shrink() {
    // Auto-width column with height 90px (growth) and 30px (shrinkage): child height 50px + aspect-ratio 1
    // contributes 50px to the column's width (matching Chrome), while non-stretched items still transfer
    // their post-flex height to width. Definite-width (150px) columns serve as controls.
    for (container_h, flex_grow, post_flex) in [(90.0, 1.0, 90.0), (30.0, 0.0, 30.0)] {
        for (col_w, item_w, align_self, exp_col_w, exp_child_w) in [
            (Dimension::auto(), Dimension::auto(), None, 50.0, 50.0),
            (Dimension::auto(), Dimension::stretch(), None, 50.0, 50.0),
            (Dimension::auto(), Dimension::stretch(), Some(AlignSelf::FLEX_START), 50.0, 50.0),
            (Dimension::auto(), Dimension::auto(), Some(AlignSelf::FLEX_START), 50.0, post_flex),
            (Dimension::auto(), Dimension::min_content(), Some(AlignSelf::FLEX_START), 50.0, post_flex),
            (Dimension::auto(), Dimension::max_content(), Some(AlignSelf::FLEX_START), 50.0, post_flex),
            (Dimension::length(150.0), Dimension::auto(), None, 150.0, 150.0),
            (Dimension::length(150.0), Dimension::auto(), Some(AlignSelf::FLEX_START), 150.0, post_flex),
        ] {
            let (container, child) = layout_pair(
                Style {
                    flex_direction: FlexDirection::Column,
                    size: Size { width: col_w, height: Dimension::length(container_h) },
                    ..Default::default()
                },
                Style {
                    align_self,
                    flex_grow,
                    size: Size { width: item_w, height: Dimension::length(50.0) },
                    min_size: Size { width: LengthPercentageAuto::auto(), height: LengthPercentageAuto::length(0.0) },
                    aspect_ratio: Some(1.0),
                    ..Default::default()
                },
                TestNodeContext::zero(),
            );
            assert_eq!(container, Size { width: exp_col_w, height: container_h });
            assert_eq!(child, Size { width: exp_child_w, height: container_h });
        }
    }
}
