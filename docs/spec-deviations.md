# Spec deviations

Places where Taffy deliberately follows browser behaviour instead of the text of the CSS specifications.

Each entry states what the specification says and what Taffy does instead, and names the browsers Taffy matches.
Cases where the specification is silent or ambiguous are not listed.

## Block

No known deviations.

## Flexbox

Spec: [CSS Flexible Box Layout Level 1](https://www.w3.org/TR/css-flexbox-1/).

### Flex base size is floored by padding and border

- **Spec** ([§9.2](https://www.w3.org/TR/css-flexbox-1/#algo-main-item)): when determining the flex base size, the calculations that floor the content box size at zero are ignored.
- **Taffy, Chrome and Firefox**: the flex base size is floored by the item's main-axis padding and border, so the content box is never negative.

### No line-wide flex fraction in the intrinsic main size

- **Spec** ([§9.9.1](https://www.w3.org/TR/css-flexbox-1/#intrinsic-main-sizes)): the max-content main size of a flex container is computed by finding the largest max-content flex fraction among the items of a line, and applying that fraction to every item of the line.
- **Taffy, Chrome and Firefox**: each item uses its own max-content flex fraction.

### Flex factors between 0 and 1 in the intrinsic main size

- **Spec** ([§9.9.1](https://www.w3.org/TR/css-flexbox-1/#intrinsic-main-sizes)): the product added to an item's flex base size uses the item's flex grow factor (or scaled flex shrink factor) as specified.
- **Taffy and browsers**: a flex grow or flex shrink factor below 1 is treated as 1 in that product. A flex grow factor of exactly 0 still removes the item's growth.

### A wrapping row container is at least as large as its largest item

- **Spec** ([§9.9.1](https://www.w3.org/TR/css-flexbox-1/#intrinsic-main-sizes)): the max-content main size of a flex container is the largest sum of its items' sizes within a single line.
- **Taffy and Chrome**: for a row container that wraps, that size is also floored by the unclamped contribution of its largest item. This matters when another item on the line has a negative margin. Firefox does not apply this floor.

### `safe` is not applied to `justify-content` for absolutely positioned children

- **Spec** ([CSS Box Alignment Level 3 §4.4](https://www.w3.org/TR/css-align-3/#overflow-values)): `safe` aligns an overflowing alignment subject as if the alignment were `start`.
- **Taffy and Chrome**: when computing the main-axis static position of an absolutely positioned child of a flex container, the `safe` keyword of `justify-content` is ignored. The cross axis (`align-self`) does honour `safe`.

## Grid

Spec: [CSS Grid Layout Level 2](https://www.w3.org/TR/css-grid-2/).

### Scroll containers do not use limited min-content contributions

- **Spec** ([§12.5](https://www.w3.org/TR/css-grid-2/#algo-content)): if the grid container is being sized under a min- or max-content constraint, items' limited min-content contributions are used in place of their minimum contributions when sizing tracks with an intrinsic minimum.
- **Taffy and browsers**: that rule is only applied to items that are not scroll containers (`overflow: hidden` counts as a scroll container). A scroll container keeps its minimum contribution, so its automatic minimum size of zero takes precedence.

### `max-content` minimums take priority over `auto` minimums

- **Spec** ([§12.5](https://www.w3.org/TR/css-grid-2/#track-size-max-content-min)): when the grid container is being sized under a max-content constraint, an item's max-content contribution is distributed to the spanned tracks with a min track sizing function of `auto` or `max-content` alike.
- **Taffy, Chrome and Firefox**: if any spanned track has a `max-content` min track sizing function then space is distributed only to those tracks. Tracks with an `auto` min track sizing function receive it only otherwise.

### Distributing space to flexible tracks

- **Spec** ([§12.5](https://www.w3.org/TR/css-grid-2/#algo-spanning-flex-items)): space is distributed to the flexible tracks an item spans according to the ratios of their flex factors. The sum of flex factors is taken over all of the spanned flexible tracks, and if it is below one the distribution is a blend of flex-factor-proportional and equal distribution.
- **Taffy and Chrome**: the sum is taken over only the tracks affected by the current step, and whenever that sum is non-zero the space is distributed purely by flex-factor ratio. Space is distributed equally only when the sum is zero.

### Indefinite percentage maximum sizes of form controls

- **Spec** ([CSS Box Sizing Level 3 §5.2.2](https://drafts.csswg.org/css-sizing-3/#min-content-zero)): a percentage `max-width` or `max-height` that resolves against an indefinite size is treated as zero when computing the min-content contribution of a replaced element or a form control.
- **Taffy and browsers**: this applies to replaced elements only, not to form controls ([csswg-drafts#6348](https://github.com/w3c/csswg-drafts/issues/6348)).

## Grid Lanes

Spec: [CSS Grid Layout Level 3](https://drafts.csswg.org/css-grid-3/).

### Stacking-axis alignment container of the last item in a track

- **Spec** ([§6.4](https://drafts.csswg.org/css-grid-3/#stacking-self-alignment)): the alignment container of the last item in a track ends at the lowest outer edge among the last items of all tracks.
- **Taffy and Chrome**: it ends at the end of the container's content box.

### Stacking-axis lines of absolutely positioned children

- **Spec** ([§8](https://drafts.csswg.org/css-grid-3/#abspos)): in the stacking axis, lines 1 and -1 are the start and end edges of the stacking range.
- **Taffy and Chrome**: placements in the stacking axis resolve to the edges of the container's padding box.

### Negative margins and the gap

- **Spec** ([§4.4](https://drafts.csswg.org/css-grid-3/#grid-lanes-layout-algorithm)): an item's outer size is floored at zero, and the gap is then added to it to advance the running position of its tracks.
- **Taffy and Chrome**: the gap is added to the item's outer size first and the sum is floored at zero, so an item whose margin box is negative reduces the gap that follows it. The running position still never decreases.

### Hypothetical track sizes of an intrinsic auto-repeat

- **Spec** ([§3.1.1](https://drafts.csswg.org/css-grid-3/#intrinsic-auto-repeat)): the tracks of the expanded track listing are initialized and their intrinsic sizes resolved, and the hypothetical size of a repeated track is the largest of its resulting sizes, which is the base size of those tracks.
- **Taffy and Chrome**: the growth limit of those tracks is used instead, so an `auto` track repeats at the max-content size of the items rather than at their min-content size.

### Flexible and outside intrinsic tracks with an intrinsic auto-repeat (not yet implemented)

- **Spec** ([§3.1.1](https://drafts.csswg.org/css-grid-3/#intrinsic-auto-repeat)): an auto-repeat accepts any track size, including flexible ones, and may be combined with intrinsically sized or flexible tracks outside of the repeat.
- **Taffy and Chrome**: an auto-repeat that contains a flexible track, or that is combined with an intrinsically sized or flexible track outside of the repeat, makes the track listing invalid, and it is treated as `none`. This is not an intentional deviation: the spec behaviour is not implemented yet.

### Tracks considered occupied by `auto-fit`

- **Spec** ([§3.3.1](https://drafts.csswg.org/css-grid-3/#repeat-auto-fit)): tracks occupied by definitely placed items are considered occupied, and with N as the sum of the spans of the auto-placed items, so are the first N of the remaining tracks.
- **Taffy and Chrome**: the first N tracks are considered occupied whether or not a definitely placed item is already in them, so a definitely placed item in one of the first N tracks leaves one fewer track uncollapsed for the auto-placed items.

### Orientation of a container with only a row template

- **Spec** ([§2.3](https://drafts.csswg.org/css-grid-3/#grid-lanes-orientation)): the initial `normal` orientation uses row tracks if `grid-template-rows` is set and `grid-template-columns` is `none`, and column tracks otherwise.
- **Taffy**: there is no `normal` value. `grid_lanes_direction` defaults to `GridLanesDirection::Column`, which ignores `grid-template-rows`. An embedder that wants the spec's (and Chrome's) behaviour is expected to resolve `normal` itself and set `GridLanesDirection::Row` for a container that only has a row template.

### Where Taffy follows the spec rather than Chrome

- **Container baseline in the stacking axis** ([§6.5](https://drafts.csswg.org/css-grid-3/#grid-lanes-baseline-alignment)): the baseline comes from the first item of each track, and one is synthesized only if none of those items has a baseline. Chrome uses a later item of a track when the track's first item has no baseline.
- **Hypothetical track sizes of an intrinsic auto-repeat are per track of the repeat** ([§3.1.1](https://drafts.csswg.org/css-grid-3/#intrinsic-auto-repeat)): the hypothetical size of a repeated track is the largest among its own repetitions. Chrome shares the largest size between all tracks of the repeat that have the same track sizing function.
- **The last track of the hypothetical track listing is included** ([§3.1.1](https://drafts.csswg.org/css-grid-3/#intrinsic-auto-repeat)): every track of the expanded track listing counts towards the hypothetical size of its repeated track. Chrome leaves out the last one.

Both auto-repeat differences only show when an item spans a fixed track outside of the repeat as well as tracks of the repeat.

## Leaf

No known deviations.
