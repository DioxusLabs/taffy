use crate::prelude::*;
use crate::tree::TaffyView;
use crate::{LayoutInput, LayoutPartialTree, RequestedAxis, RunMode, compute_leaf_layout};

fn check_size_only(build_grid: impl Fn(&mut TaffyTree<()>) -> NodeId, expected_size: Size<f32>) {
    let compute = |run_mode, axis| {
        let mut taffy = TaffyTree::new();
        let grid = build_grid(&mut taffy);
        let children = taffy.children(grid).unwrap();
        let mut tree = TaffyView {
            taffy: &mut taffy,
            measure_function: |inputs: LayoutInput, _, wraps: Option<&mut ()>, style: &Style| {
                compute_leaf_layout(
                    inputs,
                    style,
                    |_, _| 0.0,
                    |known_dimensions, available_space| {
                        if wraps.is_none() {
                            return Size::ZERO;
                        }
                        // A 250px line with wrap opportunities after 100px and 200px.
                        let width = known_dimensions.width.or(available_space.width.into_option()).unwrap_or(
                            match available_space.width {
                                AvailableSpace::MinContent => 100.0,
                                _ => 250.0,
                            },
                        );
                        Size {
                            width,
                            height: if width >= 250.0 {
                                10.0
                            } else if width >= 150.0 {
                                20.0
                            } else {
                                30.0
                            },
                        }
                    },
                )
            },
        };
        let size = tree.compute_child_layout(grid, LayoutInput { run_mode, axis, ..LayoutInput::HIDDEN }).size;
        if run_mode == RunMode::ComputeSize {
            assert!(children.iter().all(|&node| taffy.unrounded_layout(node).size == Size::ZERO));
        }
        size
    };
    let laid_out = compute(RunMode::PerformLayout, RequestedAxis::Both);
    assert_eq!(laid_out, expected_size);
    assert_eq!(compute(RunMode::ComputeSize, RequestedAxis::Both), laid_out);
    assert_eq!(compute(RunMode::ComputeSize, RequestedAxis::Vertical).height, laid_out.height);
}

#[test]
fn size_only_reruns_intrinsic_column_sizing() {
    let build_grid = |tree: &mut TaffyTree<()>| {
        let fixed = tree
            .new_leaf(Style { size: Size { width: length(10.0), height: length(100.0) }, ..Style::DEFAULT })
            .unwrap();
        let ratio = tree
            .new_leaf(Style {
                size: Size { width: auto(), height: percent(1.0) },
                aspect_ratio: Some(2.0),
                justify_self: Some(JustifySelf::START),
                ..Style::DEFAULT
            })
            .unwrap();
        tree.new_with_children(
            Style {
                display: Display::Grid,
                grid_template_columns: vec![auto(), auto()],
                grid_template_rows: vec![auto()],
                ..Style::DEFAULT
            },
            &[fixed, ratio],
        )
        .unwrap()
    };
    check_size_only(build_grid, Size { width: 210.0, height: 100.0 });
}

#[test]
fn size_only_reruns_intrinsic_row_sizing() {
    let build_grid = |tree: &mut TaffyTree<()>| {
        let ratio = tree
            .new_leaf(Style {
                size: Size { width: auto(), height: percent(1.0) },
                aspect_ratio: Some(1.0),
                justify_self: Some(JustifySelf::START),
                ..Style::DEFAULT
            })
            .unwrap();
        let fixed = tree
            .new_leaf(Style { size: Size { width: length(10.0), height: length(100.0) }, ..Style::DEFAULT })
            .unwrap();
        let text = tree
            .new_leaf_with_context(Style { grid_row: line(2), grid_column: line(2), ..Style::DEFAULT }, ())
            .unwrap();
        tree.new_with_children(
            Style {
                display: Display::Grid,
                size: Size { width: length(300.0), height: auto() },
                grid_template_columns: vec![auto(), minmax(length(0.0), fr(1.0))],
                grid_template_rows: vec![auto(), auto()],
                align_content: AlignContent::START,
                ..Style::DEFAULT
            },
            &[ratio, fixed, text],
        )
        .unwrap()
    };
    check_size_only(build_grid, Size { width: 300.0, height: 120.0 });
}

#[test]
fn size_only_reruns_cyclic_percentage_column_before_intrinsic_row_sizing() {
    check_size_only(
        |tree| {
            let text = tree.new_leaf_with_context(Style::DEFAULT, ()).unwrap();
            tree.new_with_children(
                Style {
                    display: Display::Grid,
                    grid_template_columns: vec![fit_content(percent(0.8))],
                    grid_template_rows: vec![auto()],
                    ..Style::DEFAULT
                },
                &[text],
            )
            .unwrap()
        },
        Size { width: 250.0, height: 20.0 },
    );
}
