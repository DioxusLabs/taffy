# Spec deviations

Places where Taffy deliberately follows browser behaviour instead of the text of the CSS specifications.

## Grid Lanes

Taffy matches Chrome in the following cases where Chrome differs from [CSS Grid Level 3](https://drafts.csswg.org/css-grid-3/).

### Stacking-axis alignment container of the last item in a track

- **Spec** ([§6.4](https://drafts.csswg.org/css-grid-3/#stacking-self-alignment)): the alignment container of the last item in a track ends at the lowest outer edge among the last items of all tracks.
- **Chrome and Taffy**: it ends at the end of the container's content box.

### Stacking-axis lines of absolutely positioned children

- **Spec** ([§8](https://drafts.csswg.org/css-grid-3/#abspos)): in the stacking axis, lines 1 and -1 are the start and end edges of the stacking range.
- **Chrome and Taffy**: placements in the stacking axis resolve to the edges of the container's padding box.

### Negative margins and the gap

- **Spec** ([§4.4](https://drafts.csswg.org/css-grid-3/#grid-lanes-layout-algorithm)): an item's outer size is floored at zero, and the gap is then added to it to advance the running position of its tracks.
- **Chrome and Taffy**: the gap is added to the item's outer size first and the sum is floored at zero, so an item whose margin box is negative reduces the gap that follows it. The running position still never decreases.
