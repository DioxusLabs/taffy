//! A cache for storing the results of layout computation

use crate::RequestedAxis;
use crate::geometry::Size;
use crate::style::AvailableSpace;
use crate::tree::{CollapsibleMarginSet, LayoutInput, LayoutOutput, RunMode, SizingMode};
use core::sync::atomic::{AtomicU16, Ordering};

/// The number of cache entries for each node in the tree
const CACHE_SIZE: usize = 9;

/// `f32::INFINITY` as a u32
const INFINITY_BITS: u32 = f32::INFINITY.to_bits();
/// `f32::NEG_INFINITY` as a u32
const NEG_INFINITY_BITS: u32 = f32::NEG_INFINITY.to_bits();

// The `CacheKey` encodes two f32s as a u64. We know that the f32s will always be
// non-negative, so we pack two extra bits encoding the `RequestedAxis` into the
// sign bits of the f32s. These constants help to encode and decode those bits.

/// The sign bit of the first f32
const SIGN_BIT_1: u64 = 1u64 << 63;
/// The sign bit of the second f32
const SIGN_BIT_2: u64 = 1u64 << 31;
/// Mask of both sign bits (used to compute NON_SIGN_BITS_MASK)
const BOTH_SIGN_BITS_MASK: u64 = SIGN_BIT_1 | SIGN_BIT_2;
/// Mask of excluding the sign bits (used when setting/getting the size excluding the packed bits)
const NON_SIGN_BITS_MASK: u64 = !BOTH_SIGN_BITS_MASK;
/// The low half stores the parent height, excluding the axis flag in its sign bit.
const PARENT_HEIGHT_MASK: u64 = NON_SIGN_BITS_MASK & u32::MAX as u64;

/// Pack `Option<f32>` into `u32`
#[inline(always)]
fn option_cache_key(input: Option<f32>) -> u32 {
    match input {
        Some(value) => value.to_bits(),
        None => INFINITY_BITS,
    }
}

/// Pack `Size<Option<f32>>` into `u64`
#[inline(always)]
fn size_option_cache_key(input: Size<Option<f32>>) -> u64 {
    (option_cache_key(input.width) as u64) << 32 | option_cache_key(input.height) as u64
}

/// Pack `AvailableSpace` into `u32`
#[inline(always)]
fn available_space_cache_key(input: AvailableSpace) -> u32 {
    match input {
        AvailableSpace::Definite(value) => (-value).to_bits(),
        AvailableSpace::MinContent => NEG_INFINITY_BITS,
        AvailableSpace::MaxContent => INFINITY_BITS,
    }
}

/// Pack `Size<AvailableSpace>` into `u64`
#[inline(always)]
#[allow(dead_code)]
fn size_available_space_cache_key(input: Size<AvailableSpace>) -> u64 {
    (available_space_cache_key(input.width) as u64) << 32 | available_space_cache_key(input.height) as u64
}

/// Encodes combination of a `known_dimension` (Option<f32>) and `AvailableSpace` in
/// a single dimension into a cache key in a single dimension.
#[inline(always)]
fn mixed_cache_key(kd: Option<f32>, avs: AvailableSpace) -> u32 {
    kd.map(|kd| kd.to_bits()).unwrap_or_else(|| available_space_cache_key(avs))
}

/// Encodes combination of a `known_dimension` (Option<f32>) and `AvailableSpace` in
/// two dimensions into a cache key in a single dimension.
#[inline(always)]
fn size_mixed_cache_key(kd: Size<Option<f32>>, avs: Size<AvailableSpace>) -> u64 {
    (mixed_cache_key(kd.width, avs.width) as u64) << 32 | mixed_cache_key(kd.height, avs.height) as u64
}

/// Space-optimised cache key that packs bits into as small a size as possible
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CacheKey {
    /// The initial cached size of the node itself
    kd_available_space: u64,
    /// The initial cached size of the parent's node
    parent_size: u64,
    /// Whether each known dimension is definite. Normalized such that an axis
    /// without a known dimension is always `true`.
    known_dimensions_are_definite: Size<bool>,
}

impl From<&LayoutInput> for CacheKey {
    #[inline]
    fn from(input: &LayoutInput) -> Self {
        // Pack the requested axes into the spare sign bits of the parent size.
        let extra_bits = match input.axis {
            RequestedAxis::Horizontal => SIGN_BIT_1,
            RequestedAxis::Vertical => SIGN_BIT_2,
            RequestedAxis::Both => SIGN_BIT_1 | SIGN_BIT_2,
        };

        Self {
            kd_available_space: size_mixed_cache_key(input.known_dimensions, input.available_space),
            parent_size: (size_option_cache_key(input.parent_size) & NON_SIGN_BITS_MASK) | extra_bits,
            known_dimensions_are_definite: input
                .known_dimensions_are_definite
                .zip_map(input.known_dimensions, |is_definite, kd| is_definite || kd.is_none()),
        }
    }
}

/// Inputs shared by all entries in a node's cache, packed into a single byte.
/// The parent and node styles determine sizing mode and margin collapse. The tree
/// chooses built-in or custom leaf measurement. Switching between them invalidates
/// cached ancestors too, as their sizes may depend on the measured leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CacheMode(u8);

impl CacheMode {
    /// Set if the sizing mode is `SizingMode::InherentSize`
    const INHERENT_SIZE_BIT: u8 = 0b001;
    /// Set if the node's top margin is collapsible
    const COLLAPSIBLE_START_MARGIN_BIT: u8 = 0b010;
    /// Set if the node's bottom margin is collapsible
    const COLLAPSIBLE_END_MARGIN_BIT: u8 = 0b100;

    /// The tree uses a custom leaf callback, which may read the entire layout input.
    const CUSTOM_MEASURE_BIT: u8 = 0b1000;

    /// The mode of a cache that has never been stored to. Which mode this is does not matter,
    /// as such a cache has no entries.
    const INITIAL: Self = Self(0);

    /// Pack the sizing, margin collapse and leaf measurement modes for one layout pass.
    #[inline(always)]
    fn new(input: &LayoutInput, custom_measure: bool) -> Self {
        let inherent_size = matches!(input.sizing_mode, SizingMode::InherentSize) as u8;
        let collapsible = input.vertical_margins_are_collapsible;
        Self(
            (inherent_size * Self::INHERENT_SIZE_BIT)
                | (collapsible.start as u8 * Self::COLLAPSIBLE_START_MARGIN_BIT)
                | (collapsible.end as u8 * Self::COLLAPSIBLE_END_MARGIN_BIT)
                | (custom_measure as u8 * Self::CUSTOM_MEASURE_BIT),
        )
    }
}

#[cfg(all(debug_assertions, feature = "std"))]
std::thread_local! {
    /// See [`cache_mode_change_evictions`]
    static MODE_CHANGE_EVICTIONS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// The number of times that the current thread has stored a result into a non-empty [`Cache`]
/// whose entries were computed with different sizing, margin collapse or measurement modes,
/// dropping those entries.
///
/// This is expected when the parent algorithm or measurement mode changed since the node was
/// last laid out. It must not happen while laying out a tree whose caches started out empty: that
/// would mean that Taffy lays a node out with more than one mode in a single pass, with each
/// change of mode throwing away the node's cache. Taffy's test suite uses this function to check
/// that. Only available in debug builds.
#[doc(hidden)]
#[cfg(all(debug_assertions, feature = "std"))]
pub fn cache_mode_change_evictions() -> usize {
    MODE_CHANGE_EVICTIONS.with(|count| count.get())
}

/// Cached intermediate layout results
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CacheEntry<T> {
    /// The key for the cache entry
    key: CacheKey,
    /// The cached size and baselines of the item
    content: T,
}

/// A cache for caching the results of a sizing a Grid Item or Flexbox Item
#[derive(Debug)]
pub struct Cache {
    /// The cache entry for the node's final layout
    final_layout_entry: Option<CacheEntry<LayoutOutput>>,
    /// The cache entries for the node's preliminary size measurements
    measure_entries: [Option<CacheEntry<Size<f32>>>; CACHE_SIZE],
    /// Tracks which measure entries have been used since the eviction cursor last passed them.
    /// Atomic so that [`Cache::get`] can take `&self`. Each flag is only ever written with a
    /// plain (non read-modify-write) `Relaxed` store, so a racing write can at worst lose a hint.
    recently_used_entries: AtomicU16,
    /// The next measure entry to consider replacing
    next_measure_entry: u8,
    /// Tracks if all cache entries are empty
    is_empty: bool,
    /// The sizing, margin collapse and measurement modes that all of the cache's
    /// entries were computed with. Results are only retrieved for inputs that have the same mode,
    /// and storing a result that was computed with a different mode drops the existing entries.
    mode: CacheMode,
}

impl Clone for Cache {
    fn clone(&self) -> Self {
        Self {
            final_layout_entry: self.final_layout_entry.clone(),
            measure_entries: self.measure_entries.clone(),
            recently_used_entries: AtomicU16::new(self.recently_used_entries.load(Ordering::Relaxed)),
            next_measure_entry: self.next_measure_entry,
            is_empty: self.is_empty,
            mode: self.mode,
        }
    }
}

impl PartialEq for Cache {
    fn eq(&self, other: &Self) -> bool {
        self.final_layout_entry == other.final_layout_entry
            && self.measure_entries == other.measure_entries
            && self.recently_used_entries.load(Ordering::Relaxed) == other.recently_used_entries.load(Ordering::Relaxed)
            && self.next_measure_entry == other.next_measure_entry
            && self.is_empty == other.is_empty
            && self.mode == other.mode
    }
}

impl Default for Cache {
    fn default() -> Self {
        Self::new()
    }
}

impl Cache {
    /// Create a new empty cache
    pub const fn new() -> Self {
        /// Workaround for `Option<CacheEntry<_>>` not being `Copy` (required for array repeat expressions)
        const NONE_MEASURE_ENTRY: Option<CacheEntry<Size<f32>>> = None;
        Self {
            final_layout_entry: None,
            measure_entries: [NONE_MEASURE_ENTRY; CACHE_SIZE],
            recently_used_entries: AtomicU16::new(0),
            next_measure_entry: 0,
            is_empty: true,
            mode: CacheMode::INITIAL,
        }
    }

    /// Try to retrieve a cached result from the cache
    #[inline]
    pub fn get(&self, input: &LayoutInput) -> Option<LayoutOutput> {
        self.get_with_parent_height_check(input, false, || false)
    }

    /// Only ask the tree about height independence when it would turn a miss into a hit.
    #[inline]
    pub(super) fn get_with_parent_height_check(
        &self,
        input: &LayoutInput,
        custom_measure: bool,
        can_ignore_parent_height: impl Fn() -> bool,
    ) -> Option<LayoutOutput> {
        match input.run_mode {
            RunMode::PerformLayout => {
                // The first full layout often follows a sizing pass. In that case no
                // layout has been stored yet, even though measurements are cached.
                let entry = self.final_layout_entry.as_ref()?;
                (self.mode == CacheMode::new(input, custom_measure) && entry.key == CacheKey::from(input))
                    .then(|| entry.content.clone())
            }
            RunMode::ComputeSize => {
                if self.is_empty || self.mode != CacheMode::new(input, custom_measure) {
                    return None;
                }
                self.get_measurement(CacheKey::from(input), can_ignore_parent_height).map(LayoutOutput::from_outer_size)
            }
            RunMode::PerformHiddenLayout => None,
        }
    }

    /// Return only the measured size so the slot search stays separate from full layout lookup.
    #[inline]
    fn get_measurement(&self, key: CacheKey, can_ignore_parent_height: impl Fn() -> bool) -> Option<Size<f32>> {
        // Require every requested axis, but let a two-axis entry satisfy a single-axis
        // request. Mask out only the unrequested axis bit before comparing parent sizes.
        let mask = NON_SIGN_BITS_MASK | key.parent_size;
        for (index, entry) in self.measure_entries.iter().enumerate() {
            // Slots fill in order until the cache is full. Only clear() removes entries.
            let entry = entry.as_ref()?;
            if entry.key.kd_available_space != key.kd_available_space {
                continue;
            }
            let diff = (entry.key.parent_size & mask) ^ key.parent_size;
            if diff & !PARENT_HEIGHT_MASK != 0
                || entry.key.known_dimensions_are_definite != key.known_dimensions_are_definite
                || (diff != 0 && !can_ignore_parent_height())
            {
                continue;
            }
            let used = self.recently_used_entries.load(Ordering::Relaxed);
            self.recently_used_entries.store(used | 1 << index, Ordering::Relaxed);
            return Some(entry.content);
        }

        None
    }

    /// Store a computed size in the cache
    #[inline]
    pub fn store(&mut self, input: &LayoutInput, layout_output: LayoutOutput) {
        self.store_with_measure(input, layout_output, false);
    }

    /// Store a result in the same measurement mode used for the lookup.
    pub(super) fn store_with_measure(
        &mut self,
        input: &LayoutInput,
        layout_output: LayoutOutput,
        custom_measure: bool,
    ) {
        self.store_inner::<false>(input, layout_output, custom_measure)
    }

    /// Store a known miss. Measurements only need the size and margin collapse metadata,
    /// so avoid cloning the full layout (which can own out-of-flow descendants).
    #[cfg(feature = "taffy_tree")]
    pub(super) fn store_after_miss(&mut self, input: &LayoutInput, output: &LayoutOutput, custom_measure: bool) {
        let value = if input.run_mode == RunMode::ComputeSize {
            LayoutOutput {
                size: output.size,
                margins_can_collapse_through: output.margins_can_collapse_through,
                top_margin: output.top_margin,
                bottom_margin: output.bottom_margin,
                ..LayoutOutput::DEFAULT
            }
        } else {
            output.clone()
        };
        self.store_inner::<true>(input, value, custom_measure);
    }

    /// Direct stores must check for an existing entry. A known miss can skip that search.
    #[inline]
    fn store_inner<const AFTER_MISS: bool>(
        &mut self,
        input: &LayoutInput,
        layout_output: LayoutOutput,
        custom_measure: bool,
    ) {
        if input.run_mode == RunMode::PerformHiddenLayout {
            return;
        }
        let mode = CacheMode::new(input, custom_measure);
        if self.mode != mode {
            #[cfg(all(debug_assertions, feature = "std"))]
            if !self.is_empty {
                MODE_CHANGE_EVICTIONS.with(|count| count.set(count.get() + 1));
            }
            self.clear();
            self.mode = mode;
        }
        let key = CacheKey::from(input);
        match input.run_mode {
            RunMode::PerformLayout => {
                self.is_empty = false;
                self.final_layout_entry = Some(CacheEntry { key, content: layout_output })
            }
            RunMode::ComputeSize => {
                // Measure entries only store the size, and cache hits are reconstructed with
                // `LayoutOutput::from_outer_size`, which resets the margin-collapse metadata
                // (`top_margin`, `bottom_margin`, `margins_can_collapse_through`). Results that
                // carry such metadata cannot be reconstructed from their size, so don't cache them.
                if layout_output.margins_can_collapse_through
                    || layout_output.top_margin != CollapsibleMarginSet::ZERO
                    || layout_output.bottom_margin != CollapsibleMarginSet::ZERO
                {
                    return;
                }
                self.is_empty = false;
                if !AFTER_MISS {
                    for (index, entry) in self.measure_entries.iter_mut().enumerate() {
                        let Some(entry) = entry else { break };
                        if entry.key == key {
                            entry.content = layout_output.size;
                            *self.recently_used_entries.get_mut() |= 1 << index;
                            return;
                        }
                    }
                }
                while *self.recently_used_entries.get_mut() & (1 << self.next_measure_entry) != 0 {
                    *self.recently_used_entries.get_mut() &= !(1 << self.next_measure_entry);
                    self.next_measure_entry += 1;
                    if self.next_measure_entry == CACHE_SIZE as u8 {
                        self.next_measure_entry = 0;
                    }
                }
                let entry_index = self.next_measure_entry as usize;
                self.measure_entries[entry_index] = Some(CacheEntry { key, content: layout_output.size });
                *self.recently_used_entries.get_mut() |= 1 << entry_index;
                self.next_measure_entry += 1;
                if self.next_measure_entry == CACHE_SIZE as u8 {
                    self.next_measure_entry = 0;
                }
            }
            RunMode::PerformHiddenLayout => {}
        }
    }

    /// Clear all cache entries and reports clear operation outcome ([`ClearState`])
    pub fn clear(&mut self) -> ClearState {
        if self.is_empty {
            return ClearState::AlreadyEmpty;
        }
        self.is_empty = true;
        self.final_layout_entry = None;
        /// Workaround for `Option<CacheEntry<_>>` not being `Copy` (required for array repeat expressions)
        const NONE_MEASURE_ENTRY: Option<CacheEntry<Size<f32>>> = None;
        self.measure_entries = [NONE_MEASURE_ENTRY; CACHE_SIZE];
        *self.recently_used_entries.get_mut() = 0;
        self.next_measure_entry = 0;
        ClearState::Cleared
    }

    /// Returns true if all cache entries are None, else false
    pub fn is_empty(&self) -> bool {
        self.final_layout_entry.is_none() && !self.measure_entries.iter().any(|entry| entry.is_some())
    }
}

/// Clear operation outcome. See [`Cache::clear`]
pub enum ClearState {
    /// Cleared some values
    Cleared,
    /// Everything was already cleared
    AlreadyEmpty,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Line;
    use crate::tree::SizingMode;

    fn input(width: f32) -> LayoutInput {
        LayoutInput {
            run_mode: RunMode::ComputeSize,
            sizing_mode: SizingMode::InherentSize,
            axis: RequestedAxis::Both,
            known_dimensions: Size { width: Some(width), height: None },
            known_dimensions_are_definite: Size { width: true, height: true },
            parent_size: Size::NONE,
            available_space: Size { width: AvailableSpace::MaxContent, height: AvailableSpace::MaxContent },
            vertical_margins_are_collapsible: Line::FALSE,
        }
    }

    fn output(width: f32) -> LayoutOutput {
        LayoutOutput::from_outer_size(Size { width, height: width })
    }

    #[test]
    fn recently_used_measure_entries_get_a_second_chance() {
        let mut cache = Cache::new();
        for width in 0..CACHE_SIZE {
            cache.store(&input(width as f32), output(width as f32));
        }
        cache.store(&input(CACHE_SIZE as f32), output(CACHE_SIZE as f32));

        assert_eq!(cache.get(&input(1.0)), Some(output(1.0)));
        cache.store(&input((CACHE_SIZE + 1) as f32), output((CACHE_SIZE + 1) as f32));

        assert_eq!(cache.get(&input(1.0)), Some(output(1.0)));
        assert_eq!(cache.get(&input(2.0)), None);
    }

    #[test]
    fn storing_an_existing_measurement_updates_it_in_place() {
        let mut cache = Cache::new();
        cache.store(&input(1.0), output(1.0));
        cache.store(&input(2.0), output(2.0));
        cache.store(&input(1.0), output(3.0));

        assert_eq!(cache.measure_entries.iter().flatten().count(), 2);
        assert_eq!(cache.get(&input(1.0)), Some(output(3.0)));
    }

    #[cfg(feature = "taffy_tree")]
    #[test]
    fn storing_after_a_miss_preserves_cache_contents_and_eviction_order() {
        let mut direct = Cache::new();
        let mut after_miss = Cache::new();
        for i in 0..(CACHE_SIZE * 3) {
            let query = input(i as f32);
            assert!(direct.get(&query).is_none());
            assert!(after_miss.get(&query).is_none());
            let value = output(i as f32);
            direct.store(&query, value.clone());
            after_miss.store_after_miss(&query, &value, false);
            assert_eq!(direct, after_miss);
        }

        // A non-cacheable result must still invalidate entries from a previous mode.
        let query = LayoutInput { sizing_mode: SizingMode::ContentSize, ..input(1.0) };
        let mut value = output(1.0);
        value.margins_can_collapse_through = true;
        direct.store(&query, value.clone());
        after_miss.store_after_miss(&query, &value, false);
        assert_eq!(direct, after_miss);
        assert!(after_miss.is_empty());
    }

    #[cfg(feature = "taffy_tree")]
    #[test]
    fn measurement_and_layout_misses_are_independent_after_clear() {
        let mut cache = Cache::new();
        let measure = input(1.0);
        let layout = LayoutInput { run_mode: RunMode::PerformLayout, ..measure };
        for width in [10.0, 20.0] {
            assert_eq!(cache.get(&measure), None);
            cache.store_after_miss(&measure, &output(width), false);
            assert_eq!(cache.get(&layout), None);
            cache.store_after_miss(&layout, &output(width + 1.0), false);
            assert_eq!(cache.get(&measure), Some(output(width)));
            assert_eq!(cache.get(&layout), Some(output(width + 1.0)));
            cache.clear();
        }
    }

    #[test]
    fn measurements_with_margin_collapse_metadata_are_not_cached() {
        let mut cache = Cache::new();

        let mut collapse_through = output(1.0);
        collapse_through.margins_can_collapse_through = true;
        cache.store(&input(1.0), collapse_through);
        assert_eq!(cache.get(&input(1.0)), None);

        let mut carried_margin = output(2.0);
        carried_margin.top_margin = CollapsibleMarginSet::from_margin(10.0);
        cache.store(&input(2.0), carried_margin);
        assert_eq!(cache.get(&input(2.0)), None);
    }

    #[test]
    fn height_independence_never_relaxes_axis_or_parent_width_matching() {
        use RequestedAxis::{Both, Horizontal, Vertical};
        for stored in [Horizontal, Vertical, Both] {
            let mut cache = Cache::new();
            let initial = LayoutInput {
                axis: stored,
                parent_size: Size { width: Some(600.0), height: Some(200.0) },
                ..input(60.0)
            };
            cache.store(&initial, output(60.0));
            for axis in [Horizontal, Vertical, Both] {
                let mut query = LayoutInput { axis, ..initial };
                let expected = (stored == Both || stored == axis).then(|| output(60.0));
                assert_eq!(cache.get(&query), expected);
                query.parent_size.height = None;
                assert_eq!(cache.get_with_parent_height_check(&query, false, || true), expected);
                query.parent_size.width = Some(300.0);
                assert_eq!(cache.get_with_parent_height_check(&query, false, || true), None);
            }
        }
    }

    #[test]
    fn intrinsic_width_cache_misses_when_parent_height_changes() {
        let mut cache = Cache::new();
        let initial = LayoutInput {
            axis: RequestedAxis::Horizontal,
            known_dimensions: Size::NONE,
            parent_size: Size { width: Some(600.0), height: Some(200.0) },
            ..input(60.0)
        };
        cache.store(&initial, output(200.0));
        assert_eq!(cache.get(&initial), Some(output(200.0)));

        let resized = LayoutInput { parent_size: Size { height: Some(100.0), ..initial.parent_size }, ..initial };
        assert_eq!(cache.get(&resized), None);
    }

    #[test]
    fn retrieving_a_measurement_only_marks_its_slot_as_used() {
        let mut cache = Cache::new();
        cache.store(&input(1.0), output(1.0));
        cache.store(&input(2.0), output(2.0));
        cache.recently_used_entries = AtomicU16::new(0);
        let entries = cache.measure_entries.clone();

        assert_eq!(cache.get(&input(1.0)), Some(output(1.0)));
        assert_eq!(cache.measure_entries, entries);
        assert_ne!(cache.recently_used_entries.load(Ordering::Relaxed), 0);
    }

    fn perform_layout_input(width: f32, height: f32) -> LayoutInput {
        LayoutInput {
            run_mode: RunMode::PerformLayout,
            known_dimensions: Size { width: Some(width), height: Some(height) },
            parent_size: Size { width: Some(width), height: Some(height) },
            ..input(width)
        }
    }

    /// Inputs that differ from `input`/`perform_layout_input` only in their mode
    fn other_modes(input: LayoutInput) -> [LayoutInput; 4] {
        [
            LayoutInput { sizing_mode: SizingMode::ContentSize, ..input },
            LayoutInput { vertical_margins_are_collapsible: Line::TRUE, ..input },
            LayoutInput { vertical_margins_are_collapsible: Line { start: true, end: false }, ..input },
            LayoutInput { vertical_margins_are_collapsible: Line { start: false, end: true }, ..input },
        ]
    }

    #[test]
    fn cache_mode_distinguishes_every_combination_of_inputs() {
        let mut modes = [CacheMode::INITIAL; 16];
        for (index, mode) in modes.iter_mut().enumerate() {
            *mode = CacheMode::new(
                &LayoutInput {
                    sizing_mode: if index & 1 == 0 { SizingMode::ContentSize } else { SizingMode::InherentSize },
                    vertical_margins_are_collapsible: Line { start: index & 2 != 0, end: index & 4 != 0 },
                    ..input(1.0)
                },
                index & 8 != 0,
            );
        }
        for (index, mode) in modes.iter().enumerate() {
            assert!(!modes[..index].contains(mode));
        }
    }

    #[test]
    fn retrieving_with_a_different_mode_misses_and_keeps_the_entries() {
        let mut cache = Cache::new();
        cache.store(&perform_layout_input(100.0, 50.0), output(1.0));
        cache.store(&input(1.0), output(2.0));

        for other in other_modes(perform_layout_input(100.0, 50.0)) {
            assert_eq!(cache.get(&other), None);
        }
        for other in other_modes(input(1.0)) {
            assert_eq!(cache.get(&other), None);
        }

        assert_eq!(cache.get(&perform_layout_input(100.0, 50.0)), Some(output(1.0)));
        assert_eq!(cache.get(&input(1.0)), Some(output(2.0)));
    }

    #[test]
    fn storing_with_a_different_mode_drops_the_existing_entries() {
        for other in other_modes(input(3.0)) {
            let mut cache = Cache::new();
            cache.store(&perform_layout_input(100.0, 50.0), output(1.0));
            cache.store(&input(1.0), output(2.0));

            cache.store(&other, output(3.0));
            assert_eq!(cache.get(&other), Some(output(3.0)));
            assert!(cache.final_layout_entry.is_none());
            assert_eq!(cache.measure_entries.iter().flatten().count(), 1);

            // The old entries are gone, even for inputs that have the mode that the cache had before
            cache.store(&input(4.0), output(4.0));
            assert_eq!(cache.get(&perform_layout_input(100.0, 50.0)), None);
            assert_eq!(cache.get(&input(1.0)), None);
            assert_eq!(cache.get(&other), None);
            assert_eq!(cache.get(&input(4.0)), Some(output(4.0)));
        }

        for other in other_modes(perform_layout_input(100.0, 50.0)) {
            let mut cache = Cache::new();
            cache.store(&perform_layout_input(100.0, 50.0), output(1.0));
            cache.store(&input(1.0), output(2.0));

            cache.store(&other, output(3.0));
            assert_eq!(cache.get(&other), Some(output(3.0)));
            assert!(cache.measure_entries.iter().all(|entry| entry.is_none()));
            assert_eq!(cache.get(&perform_layout_input(100.0, 50.0)), None);
        }
    }

    #[test]
    fn hidden_layouts_do_not_affect_the_cache() {
        let mut cache = Cache::new();
        cache.store(&input(1.0), output(1.0));
        cache.store(&LayoutInput::HIDDEN, output(2.0));
        assert_eq!(cache.get(&input(1.0)), Some(output(1.0)));
    }

    #[test]
    #[cfg(all(debug_assertions, feature = "std"))]
    fn mode_change_evictions_are_counted_for_non_empty_caches_only() {
        let content_size = LayoutInput { sizing_mode: SizingMode::ContentSize, ..input(1.0) };
        let evictions = cache_mode_change_evictions();

        let mut cache = Cache::new();
        cache.store(&content_size, output(1.0));
        cache.store(&LayoutInput { sizing_mode: SizingMode::ContentSize, ..input(2.0) }, output(2.0));
        assert_eq!(cache_mode_change_evictions(), evictions);

        cache.store(&input(1.0), output(1.0));
        assert_eq!(cache_mode_change_evictions(), evictions + 1);

        cache.clear();
        cache.store(&content_size, output(1.0));
        assert_eq!(cache_mode_change_evictions(), evictions + 1);
    }
}
