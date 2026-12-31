# Changelog

## Unreleased

- Reject invalid grid spans in CSS and recognize `auto` and `span` independently of case in grid placements.
- Parse `grid-auto-flow` keywords case-insensitively and reject repeated or conflicting keywords.
- Reject negative track sizes when parsing CSS grid tracks, including `minmax()` and `fit-content()` arguments.
- Fix absolutely positioned children of a `TaffyTree` node being placed against a stale grid area after the node stops being a grid container.
- `length()` and `percent()` work with `Option<T>` for any type they support, rather than only `Option<f32>`.
- Support for subgrids: `grid-template-rows: subgrid` and `grid-template-columns: subgrid`, including nested and single-axis subgrids, line name lists and mixed `direction`. Baseline alignment is not yet shared between a subgrid and its parent, and a subgrid that is baseline-aligned is start-aligned instead.
- Trees that implement `LayoutGridContainer` themselves opt in to subgrid support by setting `SUPPORTS_SUBGRID` and implementing `compute_subgrid_child_layout`. Trees with their own item style type also need to implement `GridItemStyle::columns_are_subgridded` and `rows_are_subgridded`. Otherwise `subgrid` is treated as `none`. Trees that use a `Cache` should call the new `Cache::clear_entries` after laying out a subgrid.

### Breaking changes

- `Style::gap`, `FlexboxContainerStyle::gap` and `GridContainerStyle::gap` are now a `Size<Option<LengthPercentage>>`, where `None` is the CSS value `normal`. Gaps written with `length()`, `percent()` or `zero()` don't need to change; other values need to be wrapped in `Some`.
- `Style::grid_template_rows` and `Style::grid_template_columns` are now a `GridTemplate` rather than a `Vec<GridTemplateComponent>`, so that they can represent `subgrid`. A `Vec` of tracks can be converted with `.into()`. This also changes how these fields are serialized with the `serde` feature.
- `GridContainerStyle::grid_template_rows`, `grid_template_columns` and `grid_template_tracks` now return a `GenericGridTemplate` rather than an `Option`, and `GridContainerStyle` has a new `SubgridLineNames` associated type.

## 0.17.0

### Support for Grid Lanes (#1270, #1272, #1274, #1275, #1276, #1474, #1487, #1488, #1490, #1491, #1493, #1502, #1504, #1505, #1506, #1508, #1511, #1512, #1513, #1514)

Taffy now has initial support for [Grid Lanes layout](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Grid_layout/Grid_lanes) (previously known as "Masonry" layout), behind the new `grid_lanes` feature. Enable it with `Display::GridLanes`, and choose the axis that has tracks with `Style::grid_lanes_direction`. The default, `GridLanesDirection::Normal`, picks the axis from the `grid-template-*` styles as the spec describes.

Supported Grid Lanes features:

- Auto placement with `Style::fit_tolerance`
- `dense` packing,
- `repeat(auto-fill | auto-fit)` with intrinsically sized tracks,
- Stacking-axis alignment and content distribution,
- First-baseline alignment
- Absolutely positioned children.

Detailed layout info is available as `DetailedLayoutInfo::GridLanes`.

Not yet supported:

- Subgrid (which is not supported in regular grids either)
- Last-baseline alignment.
- Flexible tracks in an auto-repeat
- An intrinsic auto-repeat combined with intrinsic or flexible tracks outside of it.

Places where Taffy deliberately differs from the spec or from Chrome are listed in [`docs/spec-deviations.md`](docs/spec-deviations.md).

### Changed

- `ResolveOrZero` now resolves `calc()` values against an indefinite basis as if the basis were zero, keeping their absolute part instead of collapsing them to 0 (#1455).

### Fixed

- Flexbox: return the same container size when measuring as when performing full layout, including known cross sizes subject to constraints and fractional main sizes (#1446).
- Flexbox: don't give a `flex-grow: 0` item a positive contribution to the container's max-content size, and clamp contributions by min/max main sizes (#1459).
- Flexbox: don't clamp the stretched cross size by min/max sizes transferred through `aspect-ratio` (#1458).
- Flexbox: measure wrapped stretch items against the definite cross space (#1454).
- Flexbox: don't subtract the gap twice when flex factors sum to less than one (#1466).
- Leaf layout: return the same aspect-ratio sizing in size-only and full layout, preserving independently definite dimensions (#1447).
- Margin, padding and gap `calc()` values with percentages keep their absolute part when the percentage basis is indefinite (#1455).
- Block/float: place content after the last float segment below all floats (#1484).
- Block/float: check the laid-out width of tables and replaced boxes when fitting them beside floats (#1457).
- Block/float: don't wrap floats early or overlap them when their containing block extends beyond its block formatting context (#1510).
- Block/float: place a float with `clear` directly below the float it clears, rather than one float segment lower (#1492).
- Block/float: place a block formatting context root with `clear` directly below the float it clears, rather than one float segment lower (#1494).
- Block/float: make block-level replaced elements avoid floats, like tables and boxes that establish a block formatting context (#1495).
- Block/float: don't make boxes avoid floats whose margin box has zero or negative width (#1496).
- Block/float: don't let a negative margin on the side opposite a float widen a block formatting context root beside that float; it moves below the float if it no longer fits (#1497).

## 0.16.1

### Fixed

- Flexbox: treat flex item widths as definite so percentage widths inside them resolve (#1437).
- Flexbox: don't resolve percentage heights against an indefinite cross size in a row flex container. Percentage heights inside stretched items still resolve against the stretched height (#1440, #1441).
- Grid: don't resolve percentage heights inside grid items whose height is measured from their content (#1438).
- Absolute positioning: don't resolve percentage heights inside absolutely positioned boxes whose height is measured from their content (#1439).

## 0.16.0

The MSRV for this release is 1.85, and Taffy now uses the 2024 edition.

As a result of the MSRV bump, the `strict_provenance` feature has been removed: `CompactLength` now always uses the strict provenance pointer APIs (#1411, #1413, #1419).

### `calc()` values are stored as a `CalcHandle` (#1400)

`calc()` values are now stored as an opaque `CalcHandle` rather than a `*const ()`. Create one with `CalcHandle::from_ptr` or `CalcHandle::from_bits`, and read it back with `ptr()` or `to_bits()`. The `calc`/`fit_content_calc` constructors take a `CalcHandle`, and `calc_value()`, the `Expanded*::Calc` variants, `LayoutPartialTree::resolve_calc_value` and calc resolver closures return or receive one.

This allows handles to have 61 bits available on every target: previously 32-bit targets were limited to a 32-bit pointer.

### Scrollable overflow supports reversed scroll origins (#1372)

`Layout::scrollable_overflow_rect` and `LayoutOutput::scrollable_overflow_rect` are now a `ScrollableOverflow` rather than a `Rect<f32>`. As well as the overflow rectangle, it records whether each physical axis has a reversed scroll origin (`is_reversed()`), where scrolling starts at the end edge. Read the rectangle with `rect()` or the `left()`/`right()`/`top()`/`bottom()` accessors.

Reversed (`row-reverse`, `column-reverse`) and `wrap-reverse` flex containers now retain reachable negative overflow, and scroll containers clip overflow that is unreachable by scrolling.

### Improved Float placement API for custom formatting contexts (#1303, #1385, #1386, #1389, #1394)

Most users will never need to interact this directly, but it affects consumers who integrate float-supporting text/inline with Taffy.

- `BlockContext::place_floated_box` and `FloatContext::place_floated_box` take a caller-defined `id: u64`, which is stored on `PlacedFloatedBox`. `BlockContext::float_mark` and `BlockContext::floats_placed_since` return the id and position of the floats placed since a mark, so custom formatting contexts which place floats don't need to keep their own list of placements.
- `find_content_slot` takes the `height` of the content being placed, and `find_bfc_slot` a `min_height`, and both avoid floats beside that height rather than only at its top edge. `ContentSlot::height` and the new `BfcSlot::height` are how far down the slot's width stays valid (previously `ContentSlot::height` was always infinite).
- A new `FloatInsets` type (`left`/`right`) replaces the `[f32; 2]` insets and margins taken by `BlockContext::sub_context`, `BlockContext::apply_content_box_inset`, `BlockContext::find_bfc_slot` and the `FloatContext` placement methods. `FloatDirection::opposite` has also been added.

### Changed

- BREAKING: `CacheTree::cache_get` and `Cache::get` take `&self` rather than `&mut self`, with the measure cache's eviction clock stored in an `AtomicU16`. `Cache` no longer implements `Serialize` with the `serde` feature (#1409, #1410).
- Upgrade `cssparser` to 0.38 (used by the `parse` feature). Parse error messages no longer name the offending token (#1414).

### Performance

- `TaffyTree` uses FxHash for node context lookups when `std` is enabled (#1402).

### Fixed

- Block/float: include the bottom padding and border of a box that establishes a block formatting context below the floats it contains (#1384).
- Block/float: make a box that establishes a block formatting context avoid floats beside its whole laid-out height, not just its top edge, narrowing it or moving it down to the next slot that fits (#1385, #1396).
- Block/float: move an `auto`-width box that establishes a block formatting context below a float when its padding and border don't fit beside it (#1417).
- Block/float: make zero-height floats affect content and block formatting context roots that cross them, not just `clear` and later floats (#1387).
- Block: don't add the margins of leading children that collapse through a block to its height when it has a bottom but no top padding or border (#1397).
- Block: resolve percentage `width` and `max-width` against zero in the min-content contribution of compressible replaced children, so shrink-to-fit blocks holding a `width: 100%` image no longer grow to the image's natural width (#1401).
- Flexbox: fall back to `flex-start` rather than `start` when overflowing lines or items are aligned with `align-content: stretch`/`normal` or `justify-content: stretch`, fixing `wrap-reverse` and reversed directions (#1363).
- Grid: leave room for an item's margins and baseline shim when clamping its content-based minimum size to the fixed max track sizing functions it spans (#1362).

## 0.15.1

### Performance

Flexbox layout is ~15-20% faster for deep trees.

- Fewer allocations and passes over flex items (#1327, #1328, #1333, #1336, #1343).
- Items stretched to a single line of definite cross size are no longer measured for their hypothetical cross size (#1332).
- Containers with no absolutely or fixed positioned children skip the out-of-flow layout pass (#1337).

### Added

- `CompactLength::is_length_percentage_or_calc()` (#1320).

### Fixed

- `TaffyTree`: reset the rounded layout of out-of-flow boxes in subtrees hidden with `display: none` (#1358).
- Block/float: apply `position: relative` insets to floated boxes (#1305).
- Block/float: don't clamp the first float of a block formatting context to the top of the context (#1304).
- Block/float: make a float that extends below all earlier floats constrain later floats and boxes over its full height (#1304).
- Block/Grid: don't move the container's baseline by the relative offset of the child that provides it (#1323).
- Flexbox: clamp a column container's baseline taken from a scroll container item to the item's border box (#1323).
- Flexbox: fix the intrinsic main size of containers with negative main-axis margins on items with no content size (#1335).
- Grid: take the container's baseline from the final layout of the item that provides it (#1322).
- Grid: don't resolve a form control's percentage max size against zero in its minimum contribution (#1351).
- Grid: count `calc()` track sizes as fixed sizing functions in `auto-fill`/`auto-fit` repetitions (#1320).

## 0.15.0

The MSRV for this release is 1.71.

### Support for `position: static` and `position: fixed`, and hoisting `absolute`/`fixed` boxes (#1140, #1194, #1204, #1205)

`Position` gains `Static` and `Fixed` variants, and **`Position::Static` is now the default** (matching CSS).

Statically positioned boxes are laid out like relatively positioned boxes, but ignore their `inset` styles: if you relied on insets applying under the old default then you will need to explicitly set `position: Position::Relative`.

Absolutely and fixed positioned boxes are now hoisted to their ["containing block"](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Display/Containing_block) like they are on the web, rather than always being laid out by their immediate parent. Boxes with `auto` insets are placed at their *static position*: where they would have been placed in their parent's normal flow. Custom tree implementations need to implement some new trait methods and call `compute_oof_layout` to support this (for users of `TaffyTree`, this is built-in).

### Alignment improvements (#1206, #1250, #1254, #1255)

Absolutely positioned boxes now support `align-self` and `justify-self` (as specified in [css-position §3.8](https://www.w3.org/TR/css-position-3/#abspos-alignment)), and in-flow children of block containers now support `justify-self`.

`normal` is now a first-class alignment keyword. As a result, the `align_items`, `justify_items`, `align_content` and `justify_content` styles are no longer wrapped in `Option`: replace `Some(AlignItems::CENTER)` with `AlignItems::CENTER`, and `None` with `AlignItems::NORMAL`.

### Performance

Grid layout is now ~60% faster, and Flexbox layout ~15% faster.

Containers asked only for their size in one axis now return as soon as that size has been determined (#1219, #1221), and Grid avoids measuring items whose contributions cannot affect the size of any track or whose size is already known (#1177, #1222, #1229), along with various other optimizations (#1200, #1225, #1226, #1253, #1263, #1264).

### No-alloc support has been removed

Taffy previously supported a no-std, no-alloc mode that used fixed-sized arrays. This was always of questionable utility, only ever supported Flexbox, and added maintenance burden to Taffy. It has now been removed. No-std-with-alloc remains supported.

### Changed

- BREAKING: `Position::Static` is now the default `position`. Static boxes ignore their `inset` styles (#1140).
- BREAKING: `Layout::location` of an absolutely positioned box is now relative to its containing block's border box rather than its parent, and the box contributes to the scrollable overflow of its containing block rather than its parent (#1194).
- BREAKING: `Style::align_items`, `justify_items`, `align_content` and `justify_content` (and the corresponding style trait getters) are no longer wrapped in `Option`. `align_self` and `justify_self` remain `Option`s in which `None` represents `auto` (#1254, #1255).
- BREAKING: With the `serde` feature, `align_items`, `justify_items`, `align_content` and `justify_content` serialize as `"Normal"` rather than `null`, and no longer deserialize from `null` (#1254, #1255).
- BREAKING: `CoreStyle::is_compressible_replaced()` now covers form controls such as `<input>` and `<select>` as well as replaced elements. Use the new `is_replaced()` for replaced elements alone (#1256).
- BREAKING: A definite `LayoutInput::available_space` is now always the space available to the node's border box: parents subtract the child's margins, and `compute_leaf_layout` and `compute_flexbox_layout` no longer subtract the node's own margins (#1234).
- BREAKING: Custom trees must call `compute_oof_layout` on the output of a layout algorithm inside their `compute_cached_layout` closure: layout algorithms now only collect absolutely positioned candidates (#1194).
- BREAKING: `compute_oof_layout` and `compute_root_layout` require the new `LayoutContainingBlock` tree trait, and `compute_root_layout` now also requires `CacheTree` (#1194).
- BREAKING: `RoundTree` gains `is_out_of_flow`, `hoisted_child_count` and `get_hoisted_child_id` methods (#1194).
- BREAKING: `LayoutOutput` is no longer `Copy`, and gains an `oof_positioning_area` field (#1194).
- BREAKING: `DetailedLayoutInfo` is now generic over the string type, and detailed layout info is no longer gated behind the `detailed_layout_info` feature (which is now a no-op) (#1194).
- BREAKING: `CompactLength` tag values have been reassigned, which changes the numeric values of the `*_TAG` constants and the `serde` representation of `percent`, `fr` and sizing keyword values (#1246).
- BREAKING: `CompactLength::is_calc()` has been renamed to `is_plain_calc()`. Use `has_calc()` to also match `fit-content(calc())` (#1247).
- BREAKING: `DetailedGridInfo`'s track-list serializers take a `zoom` argument (pass `1.0` for the previous behaviour) (#1280).
- BREAKING: `DetailedGridTracksInfo` gains a public `collapsed_tracks` field, recording collapsed `auto-fit` tracks (#1266).
- `compute_root_layout` now uses an initial containing block with the size of the viewport (the definite `available_space`) rather than the root's padding box, and respects the root's own `position`, `inset` and margins (#1204, #1205).
- `Style::align_self` and `Style::justify_self` are no longer gated behind the `flexbox`/`grid` features (#1206).
- `DetailedGridInfo` line names no longer include the implicit `<area>-start`/`<area>-end` names generated by `grid-template-areas`, matching browsers' serialization of `grid-template-rows`/`grid-template-columns` (#1185).
- Block: `Layout::margin` of an in-flow block child now holds the child's own margins rather than the result of collapsing them with its descendants' margins (#1287).
- `round_layout` now rounds positions in cumulative coordinates, so rounded children always tile exactly within their rounded parent (#1189).

### Added

- `Position::Fixed` and `Position::Sticky`. Sticky positioning is not implemented: sticky boxes are laid out like `static` boxes, except that they act as a containing block for absolutely positioned descendants (#1140).
- `AlignItemsKeyword::Normal` and `AlignContentKeyword::Normal` (#1254, #1255).
- `AlignmentSafety::Default`, representing the absence of a `safe`/`unsafe` keyword, which is used by the bare constants like `AlignItems::START`. It behaves like `Unsafe` except for absolutely positioned boxes: use `!is_safe()` rather than matching on `Unsafe` to detect "not safe" (#1206).
- `CoreStyle::is_containing_block()`, which can be overridden to make properties such as `transform` or `filter` establish a containing block (#1194).
- `TaffyTree::hoisted_children`, which returns the absolutely positioned boxes for which a node is the containing block (#1194).
- `compute_oof_layout`, `compute_oof_layout_for_area`, `resolve_static_offset`, `AxisStaticPosition` and the `OofItemStyle` style trait (#1194, #1206).
- `CoreStyle::is_replaced()`, `Style::item_is_replaced` and `Style::item_is_compressible_replaced` (#1256).
- `BlockItemStyle::align_content`: block children with a non-`normal` `align-content` now establish an independent formatting context (#1251).
- `compute_block_align_content_offset`, for integrations which lay out inline content outside of Taffy (#1251).
- `AlignItems::with_safety` and `AlignContent::with_safety` (#1206).
- `Default` implementations for the alignment types, and `AlignSelf::is_stretch_or_normal` (#1254, #1255).
- `fit-content()` now accepts a `calc()` limit (`Dimension::fit_content_calc`, `MaxTrackSizingFunction::fit_content_calc`) (#1247).
- `transpose()` methods on `Size`, `Rect`, `RequestedAxis`, `LayoutInput` and `LayoutOutput`, for tree implementations laying out vertical writing modes (#1265).

### Removed

- BREAKING: The heapless (no `std` or `alloc`) build mode. Taffy now always requires `alloc`, and the `alloc` feature is retained as a no-op (#1199).

### Fixed

- Cache: don't reuse results computed with a different `sizing_mode` or margin collapsibility (#1214).
- `TaffyTree::remove` and `TaffyTree::clear` now drop the removed nodes' contexts (#1181).
- The `serde` feature now compiles without the `std` feature (#1199).
- Absolute positioning: only resolve `auto` margins against free space in an axis where both insets are set (#1202).
- Absolute positioning: don't stretch `auto`-sized replaced elements between their insets (#1203).
- Absolute positioning: exclude insets from the space available to shrink-to-fit boxes (#1234).
- Absolute positioning: apply `safe` static alignment within the inset-modified containing block (#1267).
- Block/float: absorb `f32` rounding errors in horizontal fit checks (#1161).
- Block: floor the content width and children's available and stretch widths at zero (#1178).
- Block: don't use a container's own height as the percentage basis for its children when measuring its content size (#1183).
- Block: resolve children's vertical percentage padding and border against the container's width (#1187).
- Block: decide whether margins collapse through a box using its used height (#1188).
- Block: treat collapsible margins as zero when resolving `height: stretch` (#1242).
- Block/float: propagate the height of floats in a child relative to the child's final position (#1251).
- Block/float: include float-avoidance offsets in the used `auto` margins of boxes beside floats (#1252).
- Block/float: floor child context widths at padding + border (#1279).
- Flexbox: include main-axis margins in intrinsic contributions floored by the flex basis (#1164).
- Flexbox: don't wrap auto-height column containers against available space from an ancestor (#1176).
- Flexbox: clamp the max-content contribution of column items by their flex base size alone (#1183).
- Flexbox/Grid: floor the stretch size and available space of items at zero (#1178).
- Flexbox: measure items at their min/max-clamped cross size when computing the container's intrinsic main size (#1208).
- Flexbox: resolve vertical percentage padding and border against the container's width (#1209).
- Flexbox: treat percentage flex bases as `content` when the container's main size is indefinite (#1286).
- Grid: fix edge cases in `resolve_absolute_grid_area` (#1167).
- Grid: don't create phantom implicit tracks for `auto` start / definite end placements (#1169).
- Grid: resolve the static position of out-of-flow children against the grid's content box (#1194).
- Grid: include out-of-flow boxes placed in a grid area in their containing block's scrollable overflow (#1205).
- Grid: fix stale item contributions and wrong axis in the track sizing re-run checks (#1227).
- Grid: only consider spanned tracks when determining an item's automatic minimum size (#1228).
- Grid: subtract an item's margins from its available space when computing its intrinsic contributions (#1234).
- Grid: resolve percentage tracks and gaps against the container size when it was initially indefinite (#1243, #1244).
- Grid: only distribute growth limit space to infinitely growable tracks, capped by `fit-content()` limits (#1245).
- Grid: resolve cyclic percentages in an item's minimum size against zero (#1257).
- Grid: fix resolution of named lines and named spans in grid placement (#1258, #1259, #1264).
- Grid: treat percentage min track sizing functions as `auto` when the container size is indefinite (#1261).
- Grid: fix sparse auto-placement of items with a definite row or column (#1263).
- Grid: exclude collapsed `auto-fit` gutters when resolving grid areas for absolutely positioned boxes (#1266).
- Grid: floor clamped automatic minimum sizes at padding + border (#1278).
- Grid: don't stretch replaced items under `normal` alignment (#1281).
- Grid: clamp a definite preferred size by min/max sizes in an item's minimum contribution (#1282).
- Grid: use the min-content contribution as the minimum contribution of items sized with a sizing keyword (#1283).
- Grid: don't size flexible tracks to zero under a block-axis min-content constraint (#1284).

## 0.14.0

The MSRV for this release is 1.71.

### Support for CSS sizing keywords (#1099, #1103)

The `width`, `height` and `flex-basis` properties now support `min-content`, `max-content`, `fit-content`, `fit-content()`, and `stretch` keywords.
`flex-basis` additionally supports the `content` keyword. The `min-width`/`max-width` (and height) properties have been switched to use `LengthPercentageAuto`
rather than `Dimension`, as they do not yet support these keywords.

### Support for `flex-wrap: balance` (#1105)

Taffy now supports `flex-wrap: balance` and `flex-line-count` from CSS Flexbox Level 2, behind the default `flexbox_balance` feature.

See [Balancing Text in CSS: The Flex-Wrap Last Row Problem](https://www.equero.dev/posts/css-flex-wrap-balance-last-row-problem) for an explainer.

### Partial support for CSS containment (#1128)

The layout effects of `contain: layout`, `contain: paint`, and `contain: content` are now supported, including independent formatting contexts, baseline suppression, and overflow containment. `contain: size` is not yet supported.

### Expanded detailed grid information (#1131, #1134, #1135, #1136, #1137)

- `DetailedGridTracksInfo`'s `gutters` and `sizes` fields are replaced by a single `positions` vec. `positions` contains the offset of every grid line in the
  implicit grid. This allows it to account for offsets introduce by content-alignment. And also allows for O(1) access to grid area sizes.
- All data in `DetailedGridTracksInfo` is now stored in logical order (so right-to-left for `direction: rtl` grids)
- Added `DetailedGridInfo::resolve_absolute_grid_area` which can resolve a grid area for an item given it's position styles. This is useful for positioning
  hoisted absolutely positioned boxes relative to a grid containing block.
- Added `grid_template_rows` and `grid_template_columns` methods which serialize those properties into a string according to the CSS standard.

### Caching changes

Caching logic is now more correct (#1010, #1155)

### Changed

- Tagged-pointer style types now have `expand()` methods that expose their values as plain enums (#1129).
- `Layout::content_size` is now `scrollable_overflow_rect: Rect<f32>`. Its `right` and `bottom` fields replace the old width and height values; `scroll_width()` and `scroll_height()` are unchanged (#1118).
- `LayoutOutput::first_baselines` is now `baselines: Baselines`, with `first` and `last` baseline fields (#1107).
- `Style::min_size` and `max_size` now use `LengthPercentageAuto` rather than `Dimension` (#1099).
- `compute_layout_with_measure` now passes a `LayoutInput` and returns `LayoutOutput`; call `compute_leaf_layout` explicitly to preserve the old leaf-measurement behaviour (#1091).
- Block and Flexbox no longer measure absolutely positioned children whose dimensions are already known (#1120).
- `CacheTree::cache_get` and `Cache::get` now take `&mut self`, and the measure cache uses second-chance (clock) eviction (#1010).

### Fixed

- Cache: prevent axis-specific measurements from being reused for the wrong axis and avoid caching margin-collapse metadata (#1010).
- Flexbox: fix intrinsic sizing with negative margins and zero flex bases (#1152).
- Flexbox: apply inherent style sizing on top of content-size measurements (#1155).
- Flexbox: transfer definite stretched cross sizes through aspect ratios when calculating flex base sizes (#1155).
- Block/float: account for `clear` when computing the intrinsic width of floats (#1150).
- Flexbox: generate container baselines from the visually startmost line or item in reverse layouts (#1127).
- Block/Grid: clamp scroll-container baselines to the border box and synthesize missing Block baselines (#1108, #1126).
- Flexbox/Grid: exclude items with auto cross-axis margins from baseline alignment (#1109, #1125).
- Grid: exclude items with cyclic percentage block sizes from baseline alignment (3dbf2e46b).
- CSS parser: preserve unnamed grid lines when parsing `grid-template-rows` and `grid-template-columns` (#1138).
- Block/float: don't include overflowing in-flow content in the float contribution to a BFC's height (#1128).
- Block: resolve percentage heights and relative vertical insets against the correct definite height (#1122).
- Block: prevent bottom-margin collapsing when `min-height` determines the used height (#1082).
- Block: resolve percentage padding and borders against the containing block's width (#1083).
- Block: resolve absolutely positioned auto margins against the clamped used size (#1096).
- Block/float: apply non-`normal` `align-content` to formatting contexts and floated children (#1087, #1089).
- Flexbox: correctly track definite sizes through nested layouts and percentage-sized descendants (#1003, #1123).
- Flexbox: don't distribute free space through `justify-content` after auto margins consume it (#1115).
- Flexbox: skip unnecessary automatic min-content measurements (#1119).
- Block/Flexbox/Grid: correct scrollable overflow handling for start-side overflow, RTL, and end padding (#1114, #1116, #1117).
- `TaffyTree::remove` now marks the former parent dirty (#1085).
- Grid: fix named-line numbering for repetitions and validate their line-name counts (#1035).
- Grid: prevent infinite loops during track sizing and auto-placement (#1036, #1037).
- Flexbox: wrap indefinite containers against their maximum main size (#1101).
- Grid: don't skip intrinsic sizing for tracks with an intrinsic minimum and fixed maximum (#1097).
- Grid: correctly distribute content contributions across flexible tracks (#1084).

## 0.13.0

The MSRV for this release is 1.71.

### Support for self-relative alignment (#1077)

Taffy now supports `self-start` and `self-end` alignment for in-flow and absolutely positioned Flexbox and Grid items. Unlike `start` and `end`, these values resolve against the item's own writing direction rather than its container's.

### Support for `display: flow-root` (#997)

[`display: flow-root`](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Values/display-inside) uses Block layout while always establishing an independent formatting context.

### Changed

- Numeric style helpers now accept `Into<f64>` rather than `Into<f32>` (#983).
- Grid: `grid_template_areas` is now `Option<GridTemplateAreas<S>>`, where the new `GridTemplateAreas` struct includes `row_count`/`column_count` fields. This allows templates containing unnamed (`.`) cells beyond the extents of the named areas (e.g. `grid-template-areas: "a ."`) to be represented (#1024).
- `BlockContext::place_floated_box` now indicates whether it adjoins an unresolved margin-collapse strut (#1046).
- Grid dimensions are clamped to 10,000 tracks in each direction to prevent integer overflow (#986).

### Fixed

- Flexbox: correctly apply aspect-ratio-transferred min/max sizes (#989).
- Flexbox: correct intrinsic contributions for items with container padding or borders (#1018).
- Flexbox: correct baseline synthesis, propagation, clamping, and `wrap-reverse` alignment (#987, #995, #996).
- Flexbox: correct static alignment and auto margins for absolutely positioned children (#1072).
- Block/Flexbox/Grid: make scroll width and height independent of which edge has a border (#1007).
- Grid: skip occupied intervals during auto-placement rather than advancing one track at a time (#1038).
- Grid: correct absolutely positioned item line resolution and implicit grid sizing (#1071, #1075).
- Grid: apply content alignment when all tracks are collapsed (#1078).
- Grid: correct intrinsic track sizing, growth limits, and flexible-track distribution (#1001, #1019, #1022, #1023, #1033).
- Block/Grid: calculate scrollable content size from the padding-box origin and include overflowing grid-item positions (#1051).
- Block: don't stretch replaced elements with an automatic width (#1002).
- Block: correctly place independent formatting contexts around floats, including nested floats and negative margins (#991, #1049, #1061).
- Block: correct clearance, percentage margins, and margin collapsing around floats (#990, #1040, #1041, #1042, #1043, #1044, #1046).
- Block/float: correct placement and margin behavior for zero-width, overflowing, and formatting-context-establishing floats (#988, #1056, #1062, #1064, #1065).
- Block/float: use definite available widths when laying out floats (#994).
- Block/float: include floats when calculating intrinsic width under definite available space (#1055).

## 0.12.2

### Fixed

- Block: return margin-collapsing outputs from vertical axis ComputeSize calls (#976)

## 0.12.1

This release container a couple of critical fixes for layout/caching bugs in the 0.12.0 release.

### Fixed

- Block: don't commit deferred in-flow layouts to the tree when only computing size (#971)
- Block: pass through the requested `run_mode` when performing final layout on in-flow children, instead of always using `MeasureSize` (#972)

## 0.12.0

The MSRV for this release is 1.71.

### Block: support for `align-content` (#959)

Block containers now implement `align_content` along the block axis for their in-flow children.

### More correct caching logic

- The cache key now includes the axis, parent size, and available space, and ignores available space in an axis when a known dimension is set there. This is a performance hit (~10% in common cases, ~60% in pathalogically ones) but is necessary for correctness. It does also enable early-return optimizations (in cases where only the horizontal size is needed, which can allow that performance to be recouped in some cases (#911)

### Fixed

- Flexbox: fall back to safe `align-self` of `start` on absolute-position overflow (#958)
- Block: derive definite height from `aspect-ratio` at final layout. A block container with `aspect-ratio` and an automatic height now becomes definite when its width is filled/stretched, so children's percentage heights resolve correctly and the ratio is preserved (#965)

## 0.11.0

The MSRV for this release is 1.71.

### Implemented safe alignment keywords (#952)

Taffy now implements [safe alignment](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/Properties/align-items#safe) (in addition to unsafe alignment).

The alignment style types are now structs consisting of an `AlignmentKeyword` and an `AlignmentSafety` modifier. For most users this will mean changing from using enum variants like `AlignContent::Start` to associated constants like `AlignContent::START`.

This change applies to the `AlignContent`, `JustifyContent`, `AlignItems`, `JustifyItems`, `AlignSelf`, and `JustifySelf` types.

### Fixed

- Grid: resolve item percentages against grid area rather than grid container (#960)

## 0.10.1

### Fixed

- CSS Grid auto-repeat and minimum-size handling (#946)

## 0.10.0

The MSRV for this release is 1.71.

### Support for `direction`

The `direction` property is now supported, allowing for RTL layout of boxes in Block, Flexbox, and CSS Grid layout modes.

### Support for floats

The `float` and `clear` properties are now supported. Support consists of a general-purpose `FloatContext` in the `compute` module, and integration of float layout into Block layout. Block layout now also has a `BlockContext` that allows a `FloatContext` to be shared across an entire Block formatting context.

Float support is feature flagged by the `float_layout` feature.

### Support for parsing styles from CSS string (#929)

All of Taffy's style types (except the top-level `Style` struct) now have `FromStr` implementations that parses the type from the CSS representation of that value (e.g. `30px` or `50%` for `LengthPercentage`. A future version of Taffy will likely add support for parsing `Style` from `;`-seperated CSS.

CSS parsing is feature flagged by the `parse` feature.

Additionally the `parse_faster` feature enables optimizations for faster parsing at the cost of pulling in proc-macro dependencies such as `syn`.

### Changed

- Make DetailedGridTracksInfo accessible from a public module (#899)
- Add `TaffyTree::write_tree` method to debug print the tree into an arbitrary writer (#925)
- The cache `set` and `set` APIs now take `&LayoutInput` rather than individual values (#933)

### Fixed

- Flexbox: apply gap even when there are auto margins (#938)

## 0.9.3

### Added

- Added write_tree method to utils.

## 0.9.2

### Fixed

- Fix wrong size propogation for absolute elements (#878)
- Fix bounds check in CellOccupancyMatrix::last_of_type (#890)
- Use doc_cfg instead of doc_auto_cfg (#868)

### Changed

- Upgraded grid dependency from 0.18 to 1.0 (#864)

## 0.9.1

### Fixed

- Flexbox: don't apply cross-axis stretch alignment to children with auto margins (#861)

## 0.9.0

The MSRV for this release is 1.65.

### Support for named grid lines and grid areas

Taffy now supports named grid lines and areas.

As these rely on arbitrary user-provided strings, Taffy's `Style` struct is now generic
over a string-like type (via the `CheapCloneStr` trait). Additionally as the `grid` feature is optional,
it has a `PhantomData` field of that type to make type inference work.

### Changed

- `PrintTree` and `RoundTree`: use `Layout` instead of `&Layout` (#849).
- Renamed `TrackSizingFunction` to `GridTemplateComponent`
- Renamed `NonRepeatedTrackSizingFunction` to `TrackSizingFunction`
- The `Repeat` variant of `GridTemplateComponent` now contains a new `GridTemplateRepetition` struct, which allows
  line names to be specifed in addition to tracks.
- The way that grid styles are exposed in the low-level API is now a lot more generic with many associated types.

### Added

- `GridTemplateArea` struct and `Style::grid_template_areas` field
- `Style::grid_template_column_names` and `Style::grid_template_row_names` fields. If non-empty, these
  should have length of exactly one greater than the corresponding `grid_template_column`/`grid_template_rows` style.

## 0.8.3

### Fixed

- Fix `serde` feature on 32bit targets (#845)

## 0.8.2

### Fixed

- Fix: Calculate correct new grid size when expanding cell_occupancy_matrix in the negative direction (#843)

## 0.8.1

### Added

- Impl `GridItemStyle` and `BlockContainerStyle` for `Style` (#832).

## 0.8.0

### Highlights

**The big feature in this release is support for `calc()` values in the low-level API.**

To use this API:

- Implement the `resolve_calc_value` method when implementing the `LayoutPartialTree` trait.
- Pass a type-erased pointer (`*const ()`) to constructors like `LengthPercentage::calc(...)`

Taffy treats the pointer as an opaque value (excepting that it uses the low 3 bits as a tag) which it will
pass to `LayoutPartialTree::resolve_calc_value` along with a percentage resolution basis when it needs to
resolve the value.

### Changed

- The representation of many "size" types is now a tagged pointer than an enum. This is to enable `calc()`.
  The effected types are `LengthPercentage`, `LengthPercentageAuto`, `Dimension`, `MinTrackSizingFunction`, and
`MaxTrackSizingFunction` types.

### Added

- Special-case "compressible replaced elements" in grid sizing algorithm (#807)
  This allows for more correct sizing of "replaced" elements such as images that are children
  of flexbox or grid containers.

### Fixed

- Grid: Fix infinite loop due to float precision in grid layout maximise tracks step (#792)
- Grid: Fix removed wrong addition, causing items to be misplaced. (#817)
- Grid: Fix grid placement for items with fixed primary axis (#818)
- Leaf layout: don't set available space to max-size (#819)

## 0.7.7

### Fixed

- Add `#[inline]` annotation to some methods on `TaffyTree` (#802)
- Add `TaffyTree::remove_children_range` method (#802)

## 0.7.6

### Fixed

- Fix infinite loop due to float precision in grid layout maximise tracks step (#792)

## 0.7.5

### Fixed

- Grid: only stretch auto tracks if content-alignment is stretch (#783)

## 0.7.4

### Fixed

- Fix detailed grid info for empty grid (#782)

## 0.7.3

### Fixed

- Make `TaffyTree::detailed_layout_info` take `&self` rather than `&mut self` (#779)

## 0.7.2

### Added

- The ability to access computed track sizes and item positions of a CSS Grid layout (#772).
  This information can be accessed using the `LayoutGridContainer::set_detailed_grid_info` method
  in the low-level API or the `TaffyTree::detailed_layout_info` method in the high-level API.

## 0.7.1

### Fixed

- Improve interaction of abspos children of block containers with margin collapsing (#760)

### Added

- Add `TaffyTree::unrounded_layout` getter (#765)

### Removed

- The `num-traits` dependency was removed (#761) (#762)

## 0.7.0

### Changed

- BREAKING: The `cache_mut` method on the `LayoutPartialTree` trait has been replaced with a separate `CacheTree` trait. This allows
  Taffy to be more easily used without caching or with a custom cache implementation.
- BREAKING: the `TaffyTree::set_children` method now removes the children from their previous parent (if they have one).

### Added

- Helper methods to retrieve content-box sizes were added to `Layout`

## 0.6.3

### Fixes

- Block: ignore margin collapsing when computing static position of abspos items (#747)

## 0.6.2

### Fixes

- Fix: clamp indefinite available space by min- and max- size as appropriate (#742)

## 0.6.1

### Fixes

- Fix calculation of `auto-fill`/`auto-fit` repetition count when container has a definite percentage size (#722)
- Fix min-size style not affecting intrinsic sizes (#723)
- Fix documentation of dirty and mark_dirty functions (#724)
- Fix intrinsic size of scroll containers that have a small explicit flex-basis (#728)

## 0.6.0

### Highlights

- The `Style` struct has been "traitified". This supports Taffy's integration in Servo and generally makes Taffy more flexible. The
  `Style` struct still exists and implements the new traits so existing uses of Taffy will continue to work as before.
- The `box-sizing` style is supported
- Computed margins are output in `Layout`

### Fixes

- Fix `print_tree()` when rounding is disabled (#680)
- Absolute Insets should be resolved against the container size minus border (#666)
- Fix flooring hypothetical_main_size by computed min size (#689)
- Fix flex line cross-size determination (#690)
- Fix panics in the grid algorithm (#691)
- Fix resolving flexible lengths (WPT css/flexbox-multiline-min-max test) (#692)
- Fix wrapping when a max main size style is present (#694)
- Fix case where Taffy allowed margins to collapse through an element when it shouldn't have (#695)

### Added

- Legacy text align (for laying out `<center>` and `<div align="..">`) is supported
- Add `is_table` for block items (#701)
- Impl `Debug` and `Clone` for `Cache` (#688)
- Implement `Debug` and `PartialEq` for tree types (#697)

## 0.5.2

- Fix block stretch sizing (don't always apply stretch sizing to block containers) (#674)
- Fix computation of intrinsic main size when it depends on a child's known cross size (#673)
- Fix panic when GridLine 0 is specified (#671)
- Docs: Document feature flags and scrape examples (#672)
- Docs: Update cosmic-text example to cosmic-text 0.12 (#670)

## 0.5.1

- Fix: Clamp block item stretch widths by their min and max width (#664)
- Fix: Auto margin computation in block layout (#663)

## 0.5.0

The changes in 0.5 are relatively small but the new measure function parameter is a breaking change so it requires a minor version bump.

- Added: A `style: &Style` parameter has been added to measure functions.
- Added: The `MaybeMath`, `MaybeResolve`, and `ResolveOrZero` traits have been made public.
- Fix: use SizingMode::Inherent when sizing absolute children of flexbox nodes.

## 0.4.4

### Fixes

- Content alignment (`align-content`/`justify-content`) behaviour was updated to match the latest spec (and Chrome 123+) (#635)
- Ensure that root Flexbox nodes are floored by their padding-border (#651, #655)
- Use grid area size not available space when applying aspect ratio to grid containers (#656)

## 0.4.3

### Fixes

- Fix compilation error in `evenly_sized_tracks` style helper in recent versions of rustc caused by a change/regression in type
  inference (#643). Note that 3rd-party code that call style helpers that take an `Into<f32>` parameter may still be affected by this issue,
  but they should be able to fix on their side by clarifying the type passed in

## 0.4.2

- Fixed: single-line flex-container should clamp the line's cross-size (#638)
- Reduced binary footprint of Taffy from around 300kb to around 150kb (#636)

## 0.4.1

- Fixed: CSS Grid track sizing not respecting growth limits in some circumstances (#624)

## 0.4.0

### Highlights

- Support for CSS Block layout (`display: block`)
- Support for the `overflow` property (+ `scrollbar_width` for `overflow: scroll`)
- Improved measure function API
- Completely refactored low-level API
- Simplified module hierarchy (+ most types/functions are now exported from the crate root)
- Expanded set of examples which better document integration with other layout systems (e.g. text layout)
- Computed values for `padding` and `border` are now output into the `Layout` struct

### Block layout

Support for [CSS Block layout](https://developer.mozilla.org/en-US/docs/Web/CSS/CSS_Flow_Layout/Block_and_Inline_Layout_in_Normal_Flow#elements_participating_in_a_block_formatting_context) has been added. This can be used via the new `Display::Block` variant of the `Display` enum. Note that  full flow layout: inline, inline-block and float layout have *not* been implemented. The use case supported is block container nodes which contain block-level children.

### Overflow property

Support has been added for a new `overflow` style property with `Visible`, `Clip`, `Hidden`, and `Scroll` values (`Auto` is not currently implemented). Additionally a `scrollbar_width` property has been added to control the size of scrollbars for nodes with `Overflow::Scroll` set.

- Overflow is settable indpendently in each axis.
- `Visible` and `Clip` will produce layouts equivalent to the Taffy 0.3. `Clip` will affect the new `content_size` output by restricting it to the available space.
- `Hidden` and `Scroll` affect layout by changing the automatic minimum size of Flexbox and Grid children
- `Scroll` additionally reserves `scrollbar_width` pixels for a scrollbar in the opposite axis to which scrolling is enabled. `Scroll` with `scrollbar_width` set to zero is equivalent to `Hidden`.

### Measure function changes

The "measure function" API for integrating Taffy with other measurement systems (such as text layout) has been changed to be more flexible
and to interact better with borrow checking (you can now borrow external data in your measure function!).

- There are no longer per-node measure functions.
- There is now a single "global" measure function, and a per-node "context" of a user-defined type
- The `Taffy` tree is now a generic `TaffyTree<T>` where `T` is the "context" type.
- The measure function is now called for all leaf nodes (nodes without children). If you wish to maintain compatibility with the previous
  behaviour then your measure function should return `Size::ZERO` for leaf nodes whose context is `None`.

If you are not using measure functions, then the only change you will need to make is from:

```rust
let mut tree = Taffy::new();
```

to

```rust
let mut tree : TaffyTree<()> = TaffyTree::new();
```

And generally update any uses of `Taffy` in your codebase to `TaffyTree<()>`.

If you are using measure functions then you will need to make some bigger (but straightforward) changes. The following Taffy 0.3 code:

```rust
let mut tree = Taffy::new();
let leaf = tree.new_leaf_with_measure(
  Style::DEFAULT,
  |known_dimensions: Size<Option<f32>>, available_space: Size<AvailableSpace>| Size { width: 100.0, height: 200.0 }
);
tree.compute_layout(leaf, Size::MAX_CONTENT);
```

Should become something like the following with Taffy 0.4:

```rust
let mut tree : TaffyTree<Size> = TaffyTree::new();
let leaf = tree.new_leaf_with_context(Style::DEFAULT, Size { width: 100.0, height: 200.0 });
tree.compute_layout_with_measure(
  leaf,
  Size::MAX_CONTENT,
  |known_dimensions: Size<Option<f32>>, available_space: Size<AvailableSpace>, node_id: NodeId, node_context: Option<Size>| {
    node_context.unwrap_or(Size::ZERO)
  }
);
```

Note that:

- You can choose any type instead of `Size` in the above example. This includes your own custom type (which can be an enum or a trait object).
- If you don't need a context then you can use `()` for the context type
- As the single "global" measure function passed to `compute_layout_with_measure` only needs to exist for the duration of a single layout run,
  it can (mutably) borrow data from it's environment

### Low-level API (`LayoutTree` trait) refactor

The low-level API has been completely reworked:

- The `LayoutTree` trait has been split into 5 smaller traits which live in the `taffy::tree:traits` module (along with their associated documentation)
- The following methods have been removed from split `LayoutTree` traits entirely: `parent`, `is_childless`, `measure_node`, `needs_measure`, and `mark_dirty`.
- `taffy::node::Node` has been replaced with `taffy::NodeId`. This should make it much easier to implement the low-level traits as the underlying type backing the node id now a `u64` rather than a `slotmap::DefaultKey`.
- Support for running each layout algorithm individually on a single node via the following top-level functions:
  - `compute_flexbox_layout`
  - `compute_grid_layout`
  - `compute_block_layout`
  - `compute_leaf_layout`
  - `compute_root_layout`
  - `compute_hidden_layout`

It is believed that nobody was previously using the low-level API so we are not providing a migration guide. However, along with the refactor we have greatly
improved both the documentation and have added examples using the new API, both of which are linked to from the [main documentation page](https://docs.rs/taffy).

### Module hierarchy changes

The specific changes are detailed below. However for most users the most significant change will be that almost all types are now re-exported from the root module. This means that module specific imports like `use taffy::layout::Layout` can now in almost all cases be replaced with the simpler `use taffy::Layout`.

Specific changes:

- The `math` module has been made private
- The `axis` module has been merged into the `geometry` module
- The debug module is no longer public. The `print_tree` function is now accessible under `util`.
- All types from the `node`, `data`, `layout`, `error` and `cache` modules have been moved to the  the `tree` module.
- The `layout_flexbox()` function has been removed from the prelude. Use `taffy::compute_flexbox_layout` instead.

### Many APIs have been renamed to replace `points` or `Points` with `length` or `Length`

This new name better describes one-dimensional measure of space in some unspecified unit
which is often unrelated to the PostScript point or the CSS `pt` unit.

This also removes a misleading similarity with the 2D `Point`,
whose components can have any unit and are not even necessarily absolute lengths.

Example usage change:

```diff
 use taffy::prelude::*;

 // …

 let header_node = taffy
     .new_leaf(
         Style {
-            size: Size { width: points(800.0), height: points(100.0) },
+            size: Size { width: length(800.0), height: length(100.0) },
             ..Default::default()
         },
     ).unwrap();
```

### Other Changes

- The `Taffy` type was renamed to `TaffyTree` and made generic of a context parameter
- The Flexbox algorithm has now been moved behind the `flexbox` feature. The `flexbox` feature is enabled by default.
- The `justify_self` property has been moved behind the `grid` feature.
- Fixed misspelling: `RunMode::PeformLayout` renamed into `RunMode::PerformLayout` (added missing `r`).
- `serde` dependency has been made compatible with `no_std` environments
- `slotmap` dependency has been made compatible with `no_std` environments
- Added `insert_child_at_index()` method to the `TaffyTree`. This can be used to insert a child node at any position instead of just the end.
- Added `total_node_count()` method to the `TaffyTree` which returns the total number of nodes in the tree.
- Added `get_disjoint_node_context_mut()` method to the `TaffyTree`. This can be used to safely get multiple mutable borrows at the same time.

## 0.3.19

### Fixes

- Fix compilation error in `evenly_sized_tracks` style helper in recent versions of rustc caused by a change/regression in type
  inference (#643). Note that 3rd-party code that call style helpers that take an `Into<f32>` parameter may still be affected by this issue,
  but they should be able to fix on their side by clarifying the type passed in

## 0.3.18

### Fixes

- Fix computation of Flexbox automatic minimum size when grid or flexbox child has an explicit width/height style set (#576)

## 0.3.17

### Added

- Added `total_node_count` method to the `Taffy` struct. Returns the total number of nodes in the tree.

## 0.3.16

### Fixes

- Improve performance of flexbox columns

## 0.3.15

### Fixes

- Fix justify-content and align-content when free space is negative (content overflows container) (#549) (#551)

## 0.3.14

### Fixes

- Flex: Fix issue where constraints were not being propagated, causing nodes with inherent aspect-ratio (typically images) to not apply that aspect-ratio (#545) (Fixes bevyengine/bevy#9841)

## 0.3.13

### Fixes

- Fix rounding accumulation bug (#521) (Fixes #501 and bevyengine/bevy#8911)
- Flexbox: pass correct cross-axis available space when computing an item's intrinsic main size (#522)(Fixes bevyengine/bevy#9350)
- Flexbox: Subtract child margin not parent margin when computing stretch-alignment known size
- Grid: Make CSS Grid algorithm correctly apply max width/height and available space when it is the root node (#491)
- Grid: Fix CSS Grid "auto track" / placement bugs #481
  - Fix divide by zero when using grid_auto_rows/grid_auto_columns with zero negative implicit tracks
  - Fix over counting of tracks (leading to incorrect container heights) when auto-placing in grids that contain negative implicit tracks.
  - Fix axis conflation in auto-placement code when grid_auto_flow is column
  - Fix assignment of auto track sizes when initializing negative implicit tracks
- Leaf: Apply margins to leaf nodes when computing available space for measure functions
- Leaf: Reserve space for padding/borders in nodes with measure functions (#497)
  
  **NOTE: This has the potential to break layouts relying on the old behaviour.** However, such layouts would be relying on a style having no effect, so it is judged that such layouts are unlikely to exist in the wild. If this turns out not to be true then this fix will be reverted on the 0.3.x branch.

### Dependencies

- Upgrade `grid` to `0.10`. This eliminates the transitive dependency on `no-std-compat`.

## 0.3.12

### Fixes

- Fix caching issue when toggling `display:none` on and off

## 0.3.11

### Fixes

- Fix exponential blowup when laying out trees containing nodes with min and max sizes.

## 0.3.10

### Fixes

- Fix sizing of children when the available_space < min_size (#407)

## 0.3.9

### Fixes

- Fix caching bug where a cached result would sometimes be incorrectly used when the amount of available space increased (bevyengine/bevy#8111) and (bevyengine/bevy#8124)

## 0.3.8

### Fixes

- Fix incorrect min-content size for `flex-wrap: wrap` nodes (bevyengine/bevy#8082)

## 0.3.7

### Fixes

- Fix: Make `padding` and `border` floor node sizes (#372)
- Fix: Prevent percentages contributing to min-content sizes (#388) (also fixes bevyengine/bevy#8017)

## 0.3.6

### Fixes

- Fix: Ignore `align_content` when `flex_wrap` is set to `nowrap` (#383)

## 0.3.5

### Fixes

- Fix `display: none` when it is set on a flexbox child (#380)
- Fix `display: none` when it is set on a grid child (#381)

## 0.3.4

### Fixes

- Fix `display: none` when it is set for the only node in the hierarchy (#377)

## 0.3.3

### Added

- Added `enable_rounding` and `disable_rounding` methods to the `Taffy` struct which enable consumers of Taffy to obtain unrounded `f32` values for the computed layouts if they want them. Rounding remains enabled by default.

### Fixes

- Fixed rounding algorithm such that it never leaves gaps between adjacent nodes (#369)
- Fixed compiling with the `grid` feature disabled (#370)
- Fixed compiling with the `std` feature disabled

## 0.3.2

### Fixes

- Allow partial nested values to be deserialized into a `Style` using the `serde` feature.

## 0.3.1

### Fixes

- The `serde` feature now works when the `grid` feature is enabled

## 0.3.0

### Highlights

- [CSS Grid algorithm support](#new-feature-css-grid)
- [Style helper functions](#new-feature-style-helpers)

See below for details of breaking changes.

### New Feature: CSS Grid

We very excited to report that we now have support for CSS Grid layout. This is in addition to the existing Flexbox layout support, and the two modes interoperate. You can set a node to use Grid layout by setting the `display` property to `Display::Grid`.

#### Learning Resources

Taffy implements the CSS Grid specification faithfully, so documentation designed for the web should translate cleanly to Taffy's implementation. If you are interested in learning how to use CSS Grid, we would recommend the following resources:

- [CSS Grid Garden](https://cssgridgarden.com/). This is an interactive tutorial/game that allows you to learn the essential parts of CSS Grid in a fun engaging way.
- [A Complete Guide To CSS Grid](https://css-tricks.com/snippets/css/complete-guide-grid/) by CSS Tricks. This is detailed guide with illustrations and comprehensive written explanation of the different Grid properties and how they work.

#### Supported Features & Properties

In addition to the usual sizing/spacing properties (size, min_size, padding, margin, etc), the following Grid style properties are supported on Grid Containers:

| Property                  | Explanation                                                                                    |
| ---                       | ---                                                                                            |
| [`grid-template-columns`] | The track sizing functions of the grid's explicit columns                                      |
| [`grid-template-rows`]    | The track sizing functions of the grid's explicit rows                                         |
| [`grid-auto-rows`]        | Track sizing functions for the grid's implicitly generated rows                                |
| [`grid-auto-columns`]     | Track sizing functions for the grid's implicitly generated columns                             |
| [`grid-auto-flow`]        | Whether auto-placed items are placed row-wise or column-wise. And sparsely or densely.         |
| [`gap`]                   | The size of the vertical and horizontal gaps between grid rows/columns                         |
| [`align-content`]         | Align grid tracks within the container in the inline (horizontal) axis                         |
| [`justify-content`]       | Align grid tracks within the container in the block (vertical) axis                            |
| [`align-items`]           | Align the child items within their grid areas in the inline (horizontal) axis                  |
| [`justify-items`]         | Align the child items within their grid areas in the block (vertical) axis                     |

And the following Grid style properties are supported on Grid Items (children):

| Property                  | Explanation                                                                                    |
| ---                       | ---                                                                                            |
| [`grid-row`]              | The (row) grid line the item starts at (or a span)                                             |
| [`grid-column`]           | The (column) grid line the item end at (or a span)                                             |
| [`align-self`]            | Align the item within it's grid area in the inline (horizontal) axis. Overrides `align-items`. |
| [`justify-self`]          | Align the item within it's grid area in the block (vertical) axis. Overrides `justify-items`.  |

[`grid-template-columns`]: https://developer.mozilla.org/en-US/docs/Web/CSS/grid-template-columns
[`grid-template-rows`]: https://developer.mozilla.org/en-US/docs/Web/CSS/grid-template-rows
[`grid-auto-rows`]: https://developer.mozilla.org/en-US/docs/Web/CSS/grid-auto-rows
[`grid-auto-columns`]: https://developer.mozilla.org/en-US/docs/Web/CSS/grid-auto-columns
[`grid-auto-flow`]: https://developer.mozilla.org/en-US/docs/Web/CSS/grid-auto-flow
[`gap`]: https://developer.mozilla.org/en-US/docs/Web/CSS/gap
[`align-content`]: https://developer.mozilla.org/en-US/docs/Web/CSS/align_content
[`justify-content`]: https://developer.mozilla.org/en-US/docs/Web/CSS/justify_content
[`align-items`]: https://developer.mozilla.org/en-US/docs/Web/CSS/align-items
[`justify-items`]: https://developer.mozilla.org/en-US/docs/Web/CSS/justify-items
[`grid-row`]: https://developer.mozilla.org/en-US/docs/Web/CSS/grid-row
[`grid-column`]: https://developer.mozilla.org/en-US/docs/Web/CSS/grid-column
[`align-self`]: https://developer.mozilla.org/en-US/docs/Web/CSS/align-self
[`justify-self`]: https://developer.mozilla.org/en-US/docs/Web/CSS/justify-self

The following properties and features are not currently supported:

- Subgrids
- Masonry grid layout
- Named grid lines
- Named areas: `grid-template-areas` and `grid-area`
- `grid-template` or `grid` shorthand

#### Example

See [examples/grid_holy_grail.rs](https://github.com/DioxusLabs/taffy/blob/main/examples/grid_holy_grail.rs) for an example using Taffy to implement the so-called [Holy Grail Layout](https://en.wikipedia.org/wiki/Holy_grail_(web_design)). If you want to run this example, the don't forget the enable the CSS Grid cargo feature:

```bash
cargo run --example grid_holy_grail --features grid
```

### New Feature: Style Helpers

Ten new helper functions have added to the taffy prelude. These helper functions have short, intuitive names, and have generic return types which allow them to magically return the correct type depending on context. They make defining styles much easier, and means you won't typically need to use types like `Dimension` or `TrackSizingFunction` directly.

For example, instead of:

```rust
let size : Size<Dimension> = Size { width: Dimension::Points(100.0), height: Dimension::Percent(50.0) };
```

you can now write

```rust
let size : Size<Dimension> = Size { width: points(100.0), height: percent(50.0) };
```

And that same helper function will work other types like `LengthPercentage` and `MinTrackSizingFunction` that also have a `Points` variant. There are also generic impl's for `Size<T>`, `Rect<T>` and `Line<T>` which means if your node is the same size in all dimensions you can even write

```rust
let size : Size<Dimension> = points(100.0);
```

Available style helpers:

<table>
  <thead><tr><th>Type(s)</th><th colspan="2">Helpers that work with that type</th></tr></thead>
  <tbody>
    <tr>
      <td rowspan="3"><code>LengthPercentage</code></td>
      <td><code>zero()</code></td>
      <td>Generates a <code>Points</code> variant with the value <code>0.0</code></td>
    </tr>
    <tr>
      <td><code>points(val:&nbsp;f32)</code></td>
      <td>Generates a <code>Points</code> variant with the specified value</td>
    </tr>
    <tr>
      <td><code>percent(val:&nbsp;f32)</code></td>
      <td>Generates a <code>Percent</code> variant with the specified value.<br />Note that the scale of 0-1 not 0-100.</td>
    </tr>
    <tr>
      <td rowspan="2"><code>LengthPercentageAuto</code><br /><code>Dimension</code></td>
      <td colspan="2"><i>All helpers from <code>LengthPercentage</code> and...</i></td>
    </tr>
    <tr>
      <td><code>auto()</code></td>
      <td>Generates an <code>Auto</code> variant</td>
    </tr>
    <tr>
      <td rowspan="3"><code>MinTrackSizingFunction</code></td>
      <td colspan="2"><i>All helpers from <code>LengthPercentageAuto</code>/<code>Dimension</code> and...</i></td>
    </tr>
    <tr>
      <td><code>min_content()</code></td>
      <td>Generates an <code>MinContent</code> variant</td>
    </tr>
      <tr>
      <td><code>max_content()</code></td>
      <td>Generates an <code>MinContent</code> variant</td>
    </tr>
    <tr>
      <td rowspan="3"><code>MaxTrackSizingFunction</code></td>
      <td colspan="2"><i>All helpers from <code>MinTrackSizingFunction</code> and...</i></td>
    </tr>
    <tr>
      <td><code>fit_content(limit:&nbsp;LengthPercentage)</code></td>
      <td>Generates a <code>FitContent</code> variant with the specified limit.<br />Nest the <code>points</code> or <code>percent</code> helper inside this function to specified the limit.</td>
    </tr>
      <tr>
      <td><code>fr(fraction:&nbsp;f32)</code></td>
      <td>Generates a <code>Fraction</code> (<code>fr</code>) variant with the specified flex fraction </td>
    </tr>
    <tr>
      <td rowspan="3"><code>NonRepeatingTrackSizingFunction</code></td>
      <td colspan="2"><i>All helpers from <code>MaxTrackSizingFunction</code> and...</i></td>
    </tr>
    <tr>
      <td><code>minmax(min: MinTrackSizingFunction, max: MaxTrackSizingFunction)</code></td>
      <td>Equivalent to CSS <code>minmax()</code> function.</td>
    </tr>
    <tr>
      <td><code>flex(fraction:&nbsp;f32)</code></td>
      <td>Equivalent to CSS <code>minmax(0px, 1fr)</code>. This is likely what you want if you want evenly sized rows/columns.</td>
    </tr>
    <tr>
      <td rowspan="2"><code>TrackSizingFunction</code></td>
      <td colspan="2"><i>All helpers from <code>NonRepeatingTrackSizingFunction</code> and...</i></td>
    </tr>
    <tr>
      <td><code>repeat(rep: GridTrackRepetition, tracks: Vec&lt;TrackSizingFunction&gt;)</code></td>
      <td>Equivalent to css <code>repeat()</code> function.</td>
    </tr>
    <tr>
      <td><code>Vec&lt;TrackSizingFunction&gt;</code></td>
      <td><code>evenly_sized_tracks(count:&nbsp;u16)</code></td>
      <td>Equivalent to CSS <code>repeat(count, minmax(0px, 1fr)</code></td>
    </tr>
    <tr>
      <td rowspan="3"><code>AvailableSpace</code></td>
      <td><code>auto()</code></td>
      <td>Generates an <code>Auto</code> variant</td>
    </tr>
    <tr>
      <td><code>min_content()</code></td>
      <td>Generates an <code>MinContent</code> variant</td>
    </tr>
      <tr>
      <td><code>max_content()</code></td>
      <td>Generates an <code>MinContent</code> variant</td>
    </tr>
    <tr>
      <td><code>Size&lt;T&gt;</code></td>
      <td colspan="2">Any helper that works for <code>T</code> will also work for <code>Size&lt;T&gt;</code> and will set both <code>width</code> and <code>height</code> to that value</td>
    </tr>
    <tr>
      <td><code>Rect&lt;T&gt;</code></td>
      <td colspan="2">Any helper that works for <code>T</code> will also work for <code>Rect&lt;T&gt;</code> and will set <code>top</code>, <code>left</code>, <code>bottom</code>, and <code>right</code> to that value</td>
    </tr>
  </tbody>
</table>

### Breaking API changes

#### Changes to alignment style types

- `AlignContent` and `JustifyContent` has been merged.
  - `JustifyContent` is now an alias of `AlignContent` and contains the `Stretch` variant.
  - This variant will be *ignored* (falling back to `Start`) when applied Flexbox containers. It is valid value for Grid containers.
- `AlignItems` and `AlignSelf` have been merged.
  - The `Auto` variant of `AlignSelf` has been removed. You should now use `Option::None` if you wish to specify `AlignSelf::Auto`.
  - `AlignSelf` is now an alias of `AlignItems`.
  - `JustifyItems` and `JustifySelf` aliases have been added. These properties have no affect on Flexbox containers, but apply to Grid containers.
- `Default` impls have been removed from all alignment types. This is because the correct default varies by property, and the types are now shared between multiple properties. The `Style` struct still has a default for each alignment property, so this is considered unlikely to affect you in practice.

#### Strict style types

- New types `LengthPercentage` and `LengthPercentageAuto` have been added.
  - `LengthPercentage` is like `Dimension` but only contains the `Points` and `Percent` variants, which allows us to increase type safety for properties that don't support the `Auto` value.
  - `LengthPercentageAuto` is currently identical to `Dimension` but will allow us to expand dimension in future to support values like `MinContent`, `MaxContent` and `FitContent`.
- Some style properties have been updated to use either `LengthPercentage` or `LengthPercentageAuto` instead of `Dimension`. You will need to update your code, but it is recommended that you use the new style helpers (see above) rather than using the new types directly (although you certainly can use them directly if you want to).

#### Position properties renamed

- The `position` property is now renamed to `inset` and is now in line with [CSS inset specs](https://developer.mozilla.org/en-US/docs/Web/CSS/inset)
- The `position_type` property is now renamed to `position` and is now in line with [CSS position specs](https://developer.mozilla.org/en-US/docs/Web/CSS/position). The `PositionType` enum has been similarly renamed to `Position`.

#### Changes to `LayoutTree`

- Added generic associated type to `LayoutTree` for a `ChildIter`, an iterator on the children of a given node.
- Changed the `children` method of `LayoutTree` to return the `ChildIter` generic associated type to allow for custom tree storage implementations which do not store the children of a node contiguously.
- Added `child_count`  method to `LayoutTree` for querying the number of children of a node. Required because the `children` method now returns an iterator instead of an array.
- Added `is_childless` method to `LayoutTree` for querying whether a node has no children.

#### `AvailableSpace` has been moved

The `AvailableSpace` enum has been moved from the `layout` module to the `style` module. If you are importing it via the prelude then you will unaffected by the change.

### Fixes

- Flexbox nodes sized under a min-content constraint now size correctly (#291)
- Aspect ratio is now applied correctly in many circumstances
- Absolutely positioned items now apply margins correctly
- Min/max size are now applied correctly
- Inset applied incorrectly to relatively positioned flexbox children when both `top` and `bottom` or `left` and `right` were specified (#348)
- Fix case where column-gap style could be used in place of row-gap style (when using a percentage gap with an indefinite container size)

### Removed

- Removed `top_from_points`, `bot_from_points`, `top_from_percent`, and `bot_from_percent` methods removed from `Rect<Dimension>`. These functions were incredibly specific for an unusual use case, so we would be surprised if anyone was using them. Please use the new style helpers instead.
- Removed `min_main_size`, `max_main_size`, `min_cross_size`, `max_cross_size`, and `cross_size` methods from `Style`. Use the more general `cross` and `main` methods directly on the `size`, `min_size`, and `max_size` properties instead.
- Removed `main_margin_start`, `main_margin_end`, `cross_margin_start`, `cross_margin_end` from `Style`. Use the more general `main_start`, `main_end`, `cross_start`, and `cross_end` on the `margin` property instead.

## 0.2.2

### Fixes

- Border or padding on the horizontal axis could, in some cases, increase the height of nodes.

## 0.2.1

### Fixes

- In case of conflicts, `min_size` now overrides `max_size` which overrides `size` (#261). This is the behaviour specified in the CSS specification, and was also the behaviour in Taffy `v0.1.0`, but a regression was introduced in Taffy `v0.2.0`.
- `taffy::compute_layout` has been made public allowing Taffy to be used with custom storage (#263)

## 0.2.0

### New features

#### Flexbox "gap" and `AlignContent::SpaceEvenly`

The [gap](https://developer.mozilla.org/en-US/docs/Web/CSS/gap) property is now supported on flex containers. This can make it much easier to create even spacing or "gutters" between nodes.

Additionally we have a `SpaceEvenly` variant to the `AlignContent` enum to support evenly spaced justification in the cross axis (equivalent to  `align-content: space-evenly` in CSS)

#### Debug module and cargo feature

Two debugging features have been added:

- `taffy::debug::print_tree(&Taffy, root)` - This will print a debug representation of the computed layout of an entire node tree (starting at `root`), which can be useful for debugging layouts.
- A cargo feature `debug`. This enabled debug logging of the layout computation process itself (this is probably mainly useful for those working taffy itself).

### Performance improvements

A number of performance improvements have landed since taffy 0.1:

- Firstly, our custom `taffy::forest` storage implementation was ripped out and replaced with a much simpler implementation using the `slotmap` crate. This led to performance increases of up to 90%.
- Secondly, the caching implementation was improved by upping the number of cache slots from 2 to 4 and tweaking how computed results are allocated to cache slots to better match the actual usage patterns of the flexbox layout algorithm. This had a particularly dramatic effect on deep hierarchies (which often involve recomputing the same results repeatedly), fixing the exponential blowup that was previously exhibited on these trees and improving performance by over 1000x in some cases!

#### Benchmarks vs. Taffy 0.1

| Benchmark                                 | Taffy 0.1 | Taffy 0.2 | % change (0.1 -> 0.2) |
| ---                                       | ---       | ---       | ---                   |
| wide/1_000 nodes (2-level hierarchy)      | 699.18 µs | 445.01 µs | -36.279%              |
| wide/10_000 nodes (2-level hierarchy)     | 8.8244 ms | 7.1313 ms | -16.352%              |
| wide/100_000 nodes (2-level hierarchy)    | 204.48 ms | 242.93 ms | +18.803%              |
| deep/4000 nodes (12-level hierarchy))     | 5.2320 s  | 2.7363 ms | -99.947%              |
| deep/10_000 nodes (14-level hierarchy)    | 75.207 s  | 6.9415 ms | -99.991%              |
| deep/100_000 nodes (17-level hierarchy)   | -         | 102.72 ms | -                     |
| deep/1_000_000 nodes (20-level hierarchy) | -         | 799.35 ms | -                     |

(note that the table above contains multiple different units (milliseconds vs. microseconds vs. nanoseconds))

As you can see, we have actually regressed slightly in the "wide" benchmarks (where all nodes are siblings of a single parent node). Although it should be noted our results in these benchmarks are still very fast, especially on the 10,000 node benchmark which we consider to be the most realistic size where the result is measured in microseconds.

However, in the "deep" benchmarks we see dramatic improvements. The previous version of Taffy suffered from exponential blowup in the case of deeply nested hierarchies. This has resulted in somewhat silly improvements like the 10,000 node (14-level) hierarchy where Taffy 0.2 is a full 1 million times faster than Taffy 0.1. We've also included results with larger numbers of nodes (although you're unlikely to need that many) to demonstrate that this scalability continues up to even deeper levels of nesting.

#### Benchmarks vs. [Yoga](https://github.com/facebook/yoga)

Yoga benchmarks run via it's node.js bindings (the `yoga-layout-prebuilt` npm package), they were run a few times manually and it was verified that variance in the numbers of each run was minimal. It should be noted that this is using an old version of Yoga.

| Benchmark | Yoga | Taffy 0.2 |
| --- | --- | --- |
| yoga/10 nodes (1-level hierarchy) | 45.1670 µs | 33.297 ns |
| yoga/100 nodes (2-level hierarchy) | 134.1250 µs | 336.53 ns |
| yoga/1_000 nodes (3-level hierarchy) | 1.2221 ms | 3.8928 µs |
| yoga/10_000 nodes (4-level hierarchy) | 13.8672 ms | 36.162 µs |
| yoga/100_000 nodes (5-level hierarchy) | 141.5307 ms | 1.6404 ms |

(note that the table above contains multiple different units (milliseconds vs. microseconds vs. nanoseconds))

While we're trying not to get too excited (there could easily be an issue with our benchmarking methodology which make this an unfair comparison), we are pleased to see that we seem to be anywhere between 100x and 1000x times faster depending on the node count!

### Breaking API changes

#### Node creation changes

- `taffy::Node` is now unique only to the Taffy instance from which it was created.
- Renamed `Taffy.new_node(..)` -> `Taffy.new_with_children(..)`
- Renamed `Taffy.new_leaf()` -> `Taffy.new_leaf_with_measure()`
- Added `taffy::node::Taffy.new_leaf()` which allows the creation of new leaf-nodes without having to supply a measure function

#### Error handling/representation improvements

- Renamed `taffy::Error` -> `taffy::error::TaffyError`
- Replaced `taffy::error::InvalidChild` with a new `InvalidChild` variant of `taffy::error::TaffyError`
- Replaced `taffy::error::InvalidNode` with a new `InvalidNode` variant of `taffy::error::TaffyError`
- The following method new return `Err(TaffyError::ChildIndexOutOfBounds)` instead of panicking:
  - `taffy::Taffy::remove_child_at_index`
  - `taffy::Taffy::replace_child_at_index`
  - `taffy::Taffy::child_at_index`
- `Taffy::remove` now returns a `Result<usize, Error>`, to indicate if the operation was successful (and if it was, which ID was invalidated).

#### Some uses of `Option<f32>` replaced with a new `AvailableSpace` enum

A new enum `Taffy::layout::AvailableSpace` has been added.

The definition looks like this:

```rust
/// The amount of space available to a node in a given axis
pub enum AvailableSpace {
    /// The amount of space available is the specified number of pixels
    Definite(f32),
    /// The amount of space available is indefinite and the node should be laid out under a min-content constraint
    MinContent,
    /// The amount of space available is indefinite and the node should be laid out under a max-content constraint
    MaxContent,
}
```

This enum is now used instead of `Option<f32>` when calling `Taffy.compute_layout` (if you previously passing `Size::NONE` to `compute_layout`, then you will need to change this to `Size::MAX_CONTENT`).

And a different instance of it is passed as a new second parameter to `MeasureFunc`. `MeasureFunc`s may choose to use this parameter in their computation or ignore it as they see fit. The canonical example of when it makes sense to use it is when laying out text. If `MinContent` has been passed in the axis in which the text is flowing (i.e. the horizontal axis for left-to-right text), then you should line-break at every possible opportunity (e.g. all word boundaries), whereas if `MaxContent` has been passed then you shouldn't line break at all..

#### Builder methods are now `const` where possible

- Several convenience constants have been defined: notably `Style::DEFAULT`
- `Size<f32>.zero()` is now `Size::<f32>::ZERO`
- `Point<f32>.zero()` is now  `Point::<f32>::ZERO`
- `Size::undefined()` is now `Size::NONE`

#### Removals

- Removed `taffy::forest::Forest`. `taffy::node::Taffy` now handles it's own storage using a slotmap (which comes with a performance boost up to 90%).
- Removed `taffy::number::Number`. Use `Option<f32>` is used instead
  - the associated public `MinMax` and `OrElse` traits have also been removed; these should never have been public
- Removed unused dependencies `hashbrown`, `hash32`, and `typenum`. `slotmap` is now the only required dependency (`num_traits` and `arrayvec` are also required if you wish to use taffy in a `no_std` environment).

### Fixes

- Miscellaneous correctness fixes which align our implementation with Chrome:

  - Nodes can only ever have one parent
  - Fixed rounding of fractional values to follow latest Chrome - values are now rounded the same regardless of their position
  - Fixed computing free space when using both `flex-grow` and a minimum size
  - Padding is now only subtracted when determining the available space if the node size is unspecified, following [section 9.2.2 of the flexbox spec](https://www.w3.org/TR/css-flexbox-1/#line-sizing)
  - `MeasureFunc` (and hence `NodeData` and hence `Forest` and hence the public `Taffy` type) are now `Send` and `Sync`, enabling their use in async and parallel applications
- Taffy can now be vendored using `cargo-vendor` (README.md is now included in package).

## 0.1.0

### 0.1.0 Changed

- the `order` field of `Layout` is now public, and describes the relative z-ordering of nodes
- renamed crate from `stretch2` to `taffy`
- updated to the latest version of all dependencies to reduce upstream pain caused by duplicate dependencies
- renamed `stretch::node::Stretch` -> `taffy::node::Taffy`

### 0.1.0 Fixed

- fixed feature strategy for `alloc` and `std`: these can now be compiled together, with `std`'s types taking priority

### 0.1.0 Removed

- removed Javascript / Kotlin / Swift bindings
  - the maintainer team lacks expertise to keep these working
  - more serious refactors are planned, and this will be challenging to keep working through that process
  - if you are interested in helping us maintain bindings to other languages, [get in touch](https://github.com/DioxusLabs/taffy/discussions)!
- the `serde_camel_case` and `serde_kebab_case` features have been removed: they were poorly motivated and were not correctly additive (if both were enabled compilation would fail)
- removed the `Direction` and `Overflow` structs, and the corresponding `direction` and `overflow` fields from `Style`
  - these had no effect in the current code base and were actively misleading

## stretch2 0.4.3

This is the final release of `stretch`: migrate to the crate named `taffy` for future fixes and features!

These notes describe the differences between this release and `stretch` 0.3.2, the abandoned crate from which this library was forked.

### Changed

- updated [assorted dependencies](https://github.com/vislyhq/stretch/commit/a6491117379cea52dedc9584d892594a143e8cb0)

### Fixed

- fixed an exponential performance blow-up with deep nesting
- fixed percent height values, which were using parent width
- recomputing layout no longer moves children of non-zero-positioned parent
- fixed broken Swift bindings
