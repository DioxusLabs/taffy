#![cfg(all(feature = "flexbox", feature = "block_layout", feature = "taffy_tree"))]

use taffy::prelude::*;
use taffy::{BoxSizing, Direction, Position};

fn flex() -> Style {
	Style {
		display: Display::Flex,
		box_sizing: BoxSizing::BorderBox,
		..Default::default()
	}
}

// Computing the flex node as a root is a control. The document case exercises
// the absolute-positioned child path with an indefinite auto height.
fn absolute_flex_layout(root_style: Style, children: Vec<Style>, in_document: bool) -> Vec<Layout> {
	let mut tree = TaffyTree::<()>::new();
	tree.disable_rounding();
	let children: Vec<_> = children
		.into_iter()
		.map(|style| tree.new_leaf(style).unwrap())
		.collect();
	let root = tree
		.new_with_children(
			Style {
				position: Position::Absolute,
				..root_style
			},
			&children,
		)
		.unwrap();
	let (document, available_space) = if in_document {
		let body = tree
			.new_with_children(
				Style {
					display: Display::Block,
					..Default::default()
				},
				&[root],
			)
			.unwrap();
		let html = tree
			.new_with_children(
				Style {
					display: Display::Block,
					size: Size {
						width: length(960.0),
						height: auto(),
					},
					..Default::default()
				},
				&[body],
			)
			.unwrap();
		(
			html,
			Size {
				width: AvailableSpace::Definite(960.0),
				height: AvailableSpace::MaxContent,
			},
		)
	} else {
		(root, Size::MAX_CONTENT)
	};
	tree.compute_layout(document, available_space).unwrap();
	std::iter::once(root)
		.chain(children)
		.map(|id| *tree.layout(id).unwrap())
		.collect()
}

#[test]
fn absolute_flex_intrinsic_width_respects_child_max_width() {
	// <div style="display:flex;position:absolute">
	//   <div style="display:flex;width:200px;max-width:100px"></div>
	// </div>
	for in_document in [false, true] {
		let layouts = absolute_flex_layout(
			flex(),
			vec![Style {
				size: Size {
					width: length(200.0),
					height: auto(),
				},
				max_size: Size {
					width: length(100.0),
					height: auto(),
				},
				..flex()
			}],
			in_document,
		);
		assert_eq!(layouts[1].size.width, 100.0);
		assert_eq!(layouts[0].size.width, 100.0, "in_document={in_document}");
	}
}

#[test]
fn absolute_flex_intrinsic_width_includes_negative_margin() {
	// A 6px border box with a -2px left margin contributes 4px.
	for in_document in [false, true] {
		let layouts = absolute_flex_layout(
			flex(),
			vec![Style {
				padding: Rect {
					left: length(5.0),
					..Rect::zero()
				},
				border: Rect {
					right: length(1.0),
					..Rect::zero()
				},
				margin: Rect {
					left: length(-2.0),
					..Rect::zero()
				},
				..flex()
			}],
			in_document,
		);
		assert_eq!(layouts[1].size.width, 6.0);
		assert_eq!(layouts[1].location.x, -2.0);
		assert_eq!(layouts[0].size.width, 4.0, "in_document={in_document}");
	}
}

#[test]
fn absolute_flex_wrap_percentage_row_gap_with_auto_height() {
	let root = Style {
		size: Size {
			width: length(80.0),
			height: auto(),
		},
		flex_wrap: FlexWrap::Wrap,
		gap: Size {
			width: length(10.0),
			height: percent(0.1),
		},
		..flex()
	};
	let child = Style {
		size: Size {
			width: length(20.0),
			height: length(20.0),
		},
		..flex()
	};
	for in_document in [false, true] {
		let layouts = absolute_flex_layout(root.clone(), vec![child.clone(); 9], in_document);
		assert_eq!(layouts[0].size.height, 60.0);
		for (i, child) in layouts[1..].iter().enumerate() {
			assert_eq!(
				child.location.y,
				(i / 3) as f32 * 20.0,
				"in_document={in_document}, child={i}"
			);
		}
	}
}

fn column_child(direction: Direction, width: f32, height: f32) -> Style {
	Style {
		display: Display::Block,
		direction,
		box_sizing: BoxSizing::ContentBox,
		size: Size {
			width: length(width),
			height: length(height),
		},
		min_size: Size {
			width: length(0.0),
			height: length(0.0),
		},
		flex_shrink: 0.0,
		..Default::default()
	}
}

fn baseline_column(
	direction: Direction,
	wrap_reverse: bool,
) -> (TaffyTree<()>, NodeId, NodeId, Option<NodeId>) {
	let mut tree = TaffyTree::<()>::new();
	tree.disable_rounding();
	let a = tree
		.new_leaf(Style {
			padding: Rect {
				left: length(2.0),
				right: length(2.0),
				top: length(2.0),
				bottom: length(2.0),
			},
			border: Rect {
				left: length(1.0),
				right: length(1.0),
				top: length(1.0),
				bottom: length(1.0),
			},
			margin: if wrap_reverse {
				Rect {
					left: length(7.0),
					right: length(5.0),
					top: length(2.0),
					bottom: length(3.0),
				}
			} else {
				Rect::zero()
			},
			..column_child(direction, 45.0, 24.0)
		})
		.unwrap();
	let b = tree.new_leaf(column_child(direction, 60.0, 36.0)).unwrap();
	let c = if wrap_reverse {
		Some(tree.new_leaf(column_child(direction, 38.0, 42.0)).unwrap())
	} else {
		None
	};
	let children = if let Some(c) = c {
		vec![b, a, c]
	} else {
		vec![a, b]
	};
	let height = if wrap_reverse { 180.0 } else { 90.0 };
	let root = tree
		.new_with_children(
			Style {
				display: Display::Flex,
				direction,
				box_sizing: BoxSizing::ContentBox,
				size: Size {
					width: length(180.0),
					height: length(height),
				},
				flex_direction: FlexDirection::Column,
				flex_wrap: if wrap_reverse {
					FlexWrap::WrapReverse
				} else {
					FlexWrap::NoWrap
				},
				align_items: AlignItems::BASELINE,
				align_content: AlignContent::STRETCH,
				gap: Size {
					width: length(5.0),
					height: length(5.0),
				},
				..Default::default()
			},
			&children,
		)
		.unwrap();
	tree.compute_layout(
		root,
		Size {
			width: AvailableSpace::Definite(180.0),
			height: AvailableSpace::Definite(height),
		},
	)
	.unwrap();
	(tree, a, b, c)
}

#[test]
fn column_first_baseline_rtl() {
	let (tree, a, _, _) = baseline_column(Direction::Rtl, false);
	let layout = tree.layout(a).unwrap();
	// Browser content-box x=123; border-box x=120.
	assert_eq!(layout.location.x, 120.0);
}

#[test]
fn column_first_baseline_wrap_reverse_with_margins() {
	let (tree, _, _, c) = baseline_column(Direction::Ltr, true);
	let layout = tree.layout(c.unwrap()).unwrap();
	// Three children in a single reversed-wrap line; the third starts at x=120.
	assert_eq!(layout.location.x, 120.0);
}
