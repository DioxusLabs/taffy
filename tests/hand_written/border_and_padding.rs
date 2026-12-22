use taffy::prelude::*;
use taffy::style_helpers::TaffyZero;
use taffy_test_helpers::new_test_tree;

fn arr_to_rect<T: Copy>(items: [T; 4]) -> Rect<T> {
    Rect { left: items[0], right: items[1], top: items[2], bottom: items[3] }
}

#[test]
#[ignore]
fn border_on_a_single_axis_doesnt_increase_size() {
    for i in 0..4 {
        let mut taffy = new_test_tree();
        let node = taffy
            .new_leaf(Style {
                border: {
                    let mut lengths = [LengthPercentage::ZERO; 4];
                    lengths[i] = LengthPercentage::from_length(10.);
                    arr_to_rect(lengths)
                },
                ..Default::default()
            })
            .unwrap();

        taffy
            .compute_layout(
                node,
                Size { width: AvailableSpace::Definite(100.0), height: AvailableSpace::Definite(100.0) },
            )
            .unwrap();

        let layout = taffy.layout(node).unwrap();
        assert_eq!(layout.size.width * layout.size.height, 0.);
    }
}

#[test]
#[ignore]
fn padding_on_a_single_axis_doesnt_increase_size() {
    for i in 0..4 {
        let mut taffy = new_test_tree();
        let node = taffy
            .new_leaf(Style {
                padding: {
                    let mut lengths = [LengthPercentage::ZERO; 4];
                    lengths[i] = LengthPercentage::from_length(10.);
                    arr_to_rect(lengths)
                },
                ..Default::default()
            })
            .unwrap();

        taffy
            .compute_layout(
                node,
                Size { width: AvailableSpace::Definite(100.0), height: AvailableSpace::Definite(100.0) },
            )
            .unwrap();

        let layout = taffy.layout(node).unwrap();
        assert_eq!(layout.size.width * layout.size.height, 0.);
    }
}

#[test]
#[ignore]
fn border_and_padding_on_a_single_axis_doesnt_increase_size() {
    for i in 0..4 {
        let mut taffy = new_test_tree();
        let rect = {
            let mut lengths = [LengthPercentage::ZERO; 4];
            lengths[i] = LengthPercentage::from_length(10.);
            arr_to_rect(lengths)
        };
        let node = taffy.new_leaf(Style { border: rect, padding: rect, ..Default::default() }).unwrap();

        taffy
            .compute_layout(
                node,
                Size { width: AvailableSpace::Definite(100.0), height: AvailableSpace::Definite(100.0) },
            )
            .unwrap();
        let layout = taffy.layout(node).unwrap();
        assert_eq!(layout.size.width * layout.size.height, 0.);
    }
}

#[test]
#[ignore]
fn vertical_border_and_padding_percentage_values_use_available_space_correctly() {
    let mut taffy = new_test_tree();

    let node = taffy
        .new_leaf(Style {
            padding: Rect {
                left: LengthPercentage::from_percent(1.0),
                top: LengthPercentage::from_percent(1.0),
                ..Rect::zero()
            },
            ..Default::default()
        })
        .unwrap();

    taffy
        .compute_layout(node, Size { width: AvailableSpace::Definite(200.0), height: AvailableSpace::Definite(100.0) })
        .unwrap();

    let layout = taffy.layout(node).unwrap();
    assert_eq!(layout.size.width, 200.0);
    assert_eq!(layout.size.height, 200.0);
}

/// A size handed down by the parent is still floored at the padding and border of the container,
/// whichever layout mode the container uses.
#[test]
fn container_stretched_below_its_padding_and_border() {
    let containers = [
        Style { display: Display::Flex, flex_direction: FlexDirection::Row, ..Default::default() },
        Style { display: Display::Flex, flex_direction: FlexDirection::Column, ..Default::default() },
        Style { display: Display::Block, ..Default::default() },
        Style { display: Display::Grid, ..Default::default() },
    ];
    for container in containers {
        let mode = format!("{:?} {:?}", container.display, container.flex_direction);
        let mut taffy: TaffyTree<()> = TaffyTree::new();
        let content = taffy
            .new_leaf(Style { size: Size { width: length(1.0), height: length(0.0) }, ..Default::default() })
            .unwrap();
        let item = taffy
            .new_with_children(Style { padding: Rect::length(1.0), border: Rect::length(2.0), ..container }, &[content])
            .unwrap();

        // The content box of the row is 0 tall, so the item is stretched to 0.
        let row = taffy
            .new_with_children(
                Style {
                    size: Size { width: auto(), height: length(2.0) },
                    padding: Rect::length(1.0),
                    ..Default::default()
                },
                &[item],
            )
            .unwrap();
        taffy.compute_layout(row, Size::MAX_CONTENT).unwrap();

        assert_eq!(taffy.layout(item).unwrap().size, Size { width: 7.0, height: 6.0 }, "{mode}");
        assert_eq!(taffy.layout(row).unwrap().size.height, 2.0, "{mode}");
    }
}
