//! Benchmarks for placing boxes that establish a block formatting context (tables and
//! `flow-root` blocks) beside floats.
use criterion::{criterion_group, criterion_main, BatchSize, BenchmarkId, Criterion};
use taffy::prelude::*;
use taffy::Float;

/// The width of each row
const ROW_WIDTH: f32 = 300.0;
/// The width of the content of each box placed after a float
const CONTENT_WIDTH: f32 = 50.0;
/// The number of rows in each tree
const ROW_COUNT: usize = 1000;
/// The number of children of each box placed after a float
const CELL_COUNT: usize = 8;

fn sized_block(width: f32, height: f32) -> Style {
    Style { display: Display::Block, size: Size { width: length(width), height: length(height) }, ..Default::default() }
}

/// Builds `ROW_COUNT` rows, each containing a left float of `float_width` followed by a box
/// (a table if `is_table`, else a `flow-root` block) with `CELL_COUNT` children.
fn build_tree(float_width: f32, is_table: bool) -> (TaffyTree, NodeId) {
    let mut taffy = TaffyTree::new();
    let rows: Vec<_> = (0..ROW_COUNT)
        .map(|_| {
            let float = taffy.new_leaf(Style { float: Float::Left, ..sized_block(float_width, 25.0) }).unwrap();
            let cells: Vec<_> =
                (0..CELL_COUNT).map(|_| taffy.new_leaf(sized_block(CONTENT_WIDTH, 10.0)).unwrap()).collect();
            let style = if is_table {
                Style { display: Display::Block, item_is_table: true, ..Default::default() }
            } else {
                Style { display: Display::FlowRoot, ..Default::default() }
            };
            let avoider = taffy.new_with_children(style, &cells).unwrap();
            taffy
                .new_with_children(Style { display: Display::FlowRoot, ..Default::default() }, &[float, avoider])
                .unwrap()
        })
        .collect();
    let root = taffy
        .new_with_children(
            Style {
                display: Display::Block,
                size: Size { width: length(ROW_WIDTH), height: auto() },
                ..Default::default()
            },
            &rows,
        )
        .unwrap();
    (taffy, root)
}

fn floats_benchmarks(c: &mut Criterion) {
    let mut group = c.benchmark_group("floats/bfc_beside_float");
    for (name, float_width, is_table) in [
        // The table fits in the 200px beside the float
        ("table_fits", 100.0, true),
        // The table doesn't fit in the 30px beside the float, so moves below it
        ("table_moves_below", 270.0, true),
        // The float leaves no space beside it, so the table moves below it
        ("table_below_full_width_float", ROW_WIDTH, true),
        // An auto-width `flow-root` block is laid out at the width of the space beside the float
        ("block_fits", 100.0, false),
        ("block_beside_full_width_float", ROW_WIDTH, false),
    ] {
        group.bench_function(BenchmarkId::new(name, ROW_COUNT), |b| {
            b.iter_batched(
                || build_tree(float_width, is_table),
                |(mut taffy, root)| {
                    taffy.compute_layout(root, Size::MAX_CONTENT).unwrap();
                    taffy
                },
                BatchSize::LargeInput,
            )
        });
    }
    group.finish();
}

criterion_group!(name = benches; config = taffy_benchmarks::criterion_config(); targets = floats_benchmarks);
criterion_main!(benches);
