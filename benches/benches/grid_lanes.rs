//! Benchmarks for grid lanes (masonry) layout: one container with many items stacked into 3 to 12 tracks
use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion};
use rand::prelude::*;
use rand_chacha::ChaCha8Rng;
use taffy::prelude::*;
use taffy::style::Style;
use taffy_benchmarks::{bench_layout, benchmark_group, TaffyLayoutTree, STANDARD_RNG_SEED};

const CONTAINER_WIDTH: f32 = 1200.0;

#[derive(Copy, Clone)]
enum Scenario {
    /// `1fr` tracks with every item auto-placed into a single track
    Uniform,
    /// `1fr` tracks where a quarter of the items span 2 or 3 tracks and a few have a definite start line
    Spans,
    /// The same items as `Spans`, with dense packing backfilling the gaps that the spanning items leave behind
    Dense,
    /// Intrinsically sized tracks, which are sized from the contributions of the auto-placed items
    Intrinsic,
}

impl Scenario {
    const ALL: [Self; 4] = [Self::Uniform, Self::Spans, Self::Dense, Self::Intrinsic];

    fn name(self) -> &'static str {
        match self {
            Self::Uniform => "uniform",
            Self::Spans => "spans",
            Self::Dense => "dense",
            Self::Intrinsic => "intrinsic",
        }
    }

    fn has_spans(self) -> bool {
        !matches!(self, Self::Uniform)
    }
}

fn intrinsic_track(index: usize) -> GridTemplateComponent<String> {
    match index % 4 {
        0 => auto(),
        1 => min_content(),
        2 => max_content(),
        _ => minmax(auto(), fr(1.0)),
    }
}

fn build_grid_lanes(scenario: Scenario, track_count: usize, item_count: usize) -> (TaffyTree, NodeId) {
    let mut taffy = TaffyTree::new();
    let mut rng = ChaCha8Rng::seed_from_u64(STANDARD_RNG_SEED);

    let children: Vec<_> = (0..item_count)
        .map(|_| {
            let mut style = Style {
                size: Size { width: auto(), height: length(rng.random_range(40.0..400.0f32).round()) },
                ..Default::default()
            };
            if matches!(scenario, Scenario::Intrinsic) {
                style.size.width = length(rng.random_range(40.0..160.0f32).round());
            }
            if scenario.has_spans() {
                let switch: f32 = rng.random_range(0.0..1.0);
                if switch < 0.25 {
                    let item_span = rng.random_range(2..=3u16);
                    style.grid_column = Line { start: auto(), end: span(item_span) };
                } else if switch < 0.3 {
                    style.grid_column = line(rng.random_range(1..=track_count as i16));
                }
            }
            taffy.new_leaf(style).unwrap()
        })
        .collect();

    let style = Style {
        display: Display::GridLanes,
        size: Size { width: length(CONTAINER_WIDTH), height: auto() },
        gap: length(8.0),
        grid_template_columns: (0..track_count)
            .map(|index| if matches!(scenario, Scenario::Intrinsic) { intrinsic_track(index) } else { fr(1.0) })
            .collect(),
        grid_auto_flow: if matches!(scenario, Scenario::Dense) { GridAutoFlow::RowDense } else { GridAutoFlow::Row },
        ..Default::default()
    };
    let root = taffy.new_with_children(style, &children).unwrap();
    (taffy, root)
}

fn taffy_benchmarks(c: &mut Criterion) {
    for scenario in Scenario::ALL {
        let mut group = benchmark_group(c, &format!("grid_lanes/{}", scenario.name()));
        for track_count in [3usize, 6, 12] {
            for item_count in [1_000usize, 10_000] {
                let mut tree = None;
                group.bench_with_input(
                    BenchmarkId::new(format!("{track_count} tracks"), item_count),
                    &(track_count, item_count),
                    |b, &(track_count, item_count)| {
                        bench_layout(
                            b,
                            &mut tree,
                            || TaffyLayoutTree::new(build_grid_lanes(scenario, track_count, item_count)),
                            |tree| tree.mark_all_dirty(),
                            |tree| tree.tree.compute_layout(tree.root, Size::MAX_CONTENT).unwrap(),
                        )
                    },
                );
            }
        }
        group.finish();
    }
}

criterion_group!(name = benches; config = taffy_benchmarks::criterion_config(); targets = taffy_benchmarks);
criterion_main!(benches);
