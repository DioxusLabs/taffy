//! Computes the CSS block layout algorithm in the case that the block container being laid out contains only block-level boxes
use crate::geometry::{FloatInsets, Line, Point, Rect, Size};
use crate::style::{
    AlignContent, AlignContentKeyword, AlignItems, AlignItemsKeyword, AlignSelf, AlignmentSafety, AvailableSpace,
    CoreStyle, LengthPercentageAuto, Overflow, Position,
};
use crate::style_helpers::TaffyMaxContent;
use crate::tree::{
    AxisStaticPosition, LayoutPartialTree, LayoutPartialTreeExt, NodeId, OofCandidate, OofCandidates,
    OofPositioningArea,
};
use crate::tree::{Baselines, CollapsibleMarginSet, Layout, LayoutInput, LayoutOutput, RunMode, SizingMode};
use crate::util::MaybeMath;
use crate::util::debug::debug_log;
use crate::util::sys::Vec;
use crate::util::sys::f32_max;
use crate::util::{MaybeResolve, ResolveOrZero};
use crate::{
    BlockContainerStyle, BlockItemStyle, BoxGenerationMode, BoxSizing, Contain, Dimension, Direction,
    LayoutBlockContainer, RequestedAxis, TextAlign,
};

#[cfg(feature = "float_layout")]
use super::float::{BfcSlot, ContentSlot, FIT_TOLERANCE, FloatContext, FloatIntrinsicWidthCalculator};
#[cfg(feature = "float_layout")]
use crate::{Clear, Float, FloatDirection};

/// Compute the block-axis offset that `align-content` applies to the in-flow content of a block
/// container, given the free space between the container's content box and its content.
///
/// The entire stack of in-flow content is treated as a single alignment subject, so the
/// distribution keywords (`space-*`, `stretch`) invoke their single-subject fallbacks. This is
/// used both by block layout and by inline formatting contexts (line boxes) which are laid out
/// externally to Taffy.
pub fn compute_block_align_content_offset(align_content: AlignContent, free_space: f32) -> f32 {
    let keyword = apply_alignment_fallback(free_space, 1, align_content);
    compute_alignment_offset(free_space, 1, 0.0, keyword, false, true)
}

/// Context for positioning Block and Float boxes within a Block Formatting Context
pub struct BlockFormattingContext {
    /// The float positioning context that handles positioning floats within this Block Formatting Context
    #[cfg(feature = "float_layout")]
    float_context: FloatContext,
}

impl Default for BlockFormattingContext {
    fn default() -> Self {
        Self {
            #[cfg(feature = "float_layout")]
            float_context: FloatContext::new(),
        }
    }
}

impl BlockFormattingContext {
    /// Create a new `BlockFormattingContext` with the specified width constraint
    pub fn new() -> Self {
        Default::default()
    }

    /// Create an initial `BlockContext` for this `BlockFormattingContext`
    pub fn root_block_context(&mut self) -> BlockContext<'_> {
        BlockContext {
            bfc: self,
            y_offset: 0.0,
            insets: FloatInsets::ZERO,
            content_box_insets: FloatInsets::ZERO,
            float_content_contribution: f32::NEG_INFINITY,
            is_root: true,
            #[cfg(feature = "float_layout")]
            adjoining_floats: [false, false],
            #[cfg(feature = "float_layout")]
            top_adjoining_floats: None,
        }
    }
}

/// A mark of how many floats a Block Formatting Context held when it was taken.
/// See [`BlockContext::float_mark`].
#[cfg(feature = "float_layout")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FloatMark {
    /// The number of left floats
    left: usize,
    /// The number of right floats
    right: usize,
}

/// Context for each individual Block within a Block Formatting Context
///
/// Contains a mutable reference to the BlockFormattingContext + block-specific data
pub struct BlockContext<'bfc> {
    /// A mutable reference to the root BlockFormatttingContext that this BlockContext belongs to
    bfc: &'bfc mut BlockFormattingContext,
    /// The y-offset of the border-top of the block node, relative to the to the border-top of the
    /// root node of the Block Formatting Context it belongs to.
    y_offset: f32,
    /// The x-inset of the border-box in from each side of the block node, relative to the root node of the Block Formatting Context it belongs to.
    insets: FloatInsets,
    /// The x-insets of the content box
    content_box_insets: FloatInsets,
    /// The height that floats take up in the element (`f32::NEG_INFINITY` if the element's
    /// subtree does not contain any floats)
    float_content_contribution: f32,
    /// Whether the node is the root of the Block Formatting Context is belongs to.
    is_root: bool,
    /// Whether a float has been placed (on each side) whose position adjoins the current
    /// margin-collapse strut of this block (i.e. whose final position can still be moved by
    /// margins that collapse into that strut). Such floats force clearance on cleared elements
    /// whose margins adjoin the same strut.
    #[cfg(feature = "float_layout")]
    adjoining_floats: [bool; 2],
    /// The value of `adjoining_floats` frozen at the first point at which in-flow content was
    /// committed within this block (resolving the position of the block's top margin strut).
    /// `None` if no in-flow content has been committed yet.
    #[cfg(feature = "float_layout")]
    top_adjoining_floats: Option<[bool; 2]>,
}

impl BlockContext<'_> {
    /// Create a sub-`BlockContext` for a child block node
    pub fn sub_context(&mut self, additional_y_offset: f32, insets: FloatInsets) -> BlockContext<'_> {
        let insets = self.insets + insets;
        BlockContext {
            bfc: self.bfc,
            y_offset: self.y_offset + additional_y_offset,
            insets,
            content_box_insets: insets,
            float_content_contribution: f32::NEG_INFINITY,
            is_root: false,
            // Floats adjoining the parent's current strut also adjoin this block's top strut
            // (if this block's top margin collapses with its first child's, which is checked separately)
            #[cfg(feature = "float_layout")]
            adjoining_floats: self.adjoining_floats,
            #[cfg(feature = "float_layout")]
            top_adjoining_floats: None,
        }
    }

    /// Returns whether this block is the root block of it's Block Formatting Context
    pub fn is_bfc_root(&self) -> bool {
        self.is_root
    }
}

#[cfg(feature = "float_layout")]
impl BlockContext<'_> {
    /// Set the width of the overall Block Formatting Context. This is used to resolve positions
    /// that are relative to the right of the context such as right-floated boxes.
    ///
    /// Sub-blocks within a Block Formatting Context should use the `Self::sub_context` method to create
    /// a sub-`BlockContext` with `insets` instead.
    pub fn set_width(&mut self, available_width: f32) {
        self.bfc.float_context.set_width(available_width);
    }

    /// Set the x-axis content-box insets of the `BlockContext`. These are the difference between the border-box
    /// and the content-box of the box (padding + border + scrollbar_gutter).
    pub fn apply_content_box_inset(&mut self, content_box_x_insets: FloatInsets) {
        self.content_box_insets = self.insets + content_box_x_insets;
    }

    /// Whether the float context contains any floats
    #[inline(always)]
    pub fn has_floats(&self) -> bool {
        self.bfc.float_context.has_floats()
    }

    /// Whether the float context contains any floats that extend to or below min_y
    #[inline(always)]
    pub fn has_active_floats(&self, min_y: f32) -> bool {
        self.bfc.float_context.has_active_floats(min_y + self.y_offset)
    }

    /// Position a floated box with the context. `id` identifies the box in [`Self::floats_placed_since`].
    pub fn place_floated_box(
        &mut self,
        id: u64,
        floated_box: Size<f32>,
        min_y: f32,
        direction: FloatDirection,
        clear: Clear,
        adjoins_unresolved_strut: bool,
    ) -> Point<f32> {
        if adjoins_unresolved_strut {
            self.adjoining_floats[direction as usize] = true;
        }
        let mut pos = self.bfc.float_context.place_floated_box(
            id,
            floated_box,
            min_y + self.y_offset,
            self.content_box_insets,
            direction,
            clear,
        );
        pos.y -= self.y_offset;
        pos.x -= self.insets.left;

        self.float_content_contribution = self.float_content_contribution.max(pos.y + floated_box.height);

        pos
    }

    /// A mark of the floats placed in the Block Formatting Context so far, for [`Self::floats_placed_since`]
    pub fn float_mark(&self) -> FloatMark {
        let float_context = &self.bfc.float_context;
        FloatMark { left: float_context.left_floats().len(), right: float_context.right_floats().len() }
    }

    /// The id and position of each floated box placed since `mark` was taken: left floats in the
    /// order they were placed, then right floats. Positions are relative to this block, as
    /// returned by [`Self::place_floated_box`].
    pub fn floats_placed_since(&self, mark: FloatMark) -> impl Iterator<Item = (u64, Point<f32>)> + '_ {
        let float_context = &self.bfc.float_context;
        let left = float_context.left_floats()[mark.left..].iter().map(|placed| (placed, FloatDirection::Left));
        let right = float_context.right_floats()[mark.right..].iter().map(|placed| (placed, FloatDirection::Right));
        left.chain(right).map(move |(placed, direction)| {
            let pos = float_context.placed_position(placed, direction);
            (placed.id, Point { x: pos.x - self.insets.left, y: pos.y - self.y_offset })
        })
    }

    /// Search a space suitable for laying out non-floated content of the given height into
    pub fn find_content_slot(&self, min_y: f32, height: f32, clear: Clear, after: Option<usize>) -> ContentSlot {
        let mut slot = self.bfc.float_context.find_content_slot(
            min_y + self.y_offset,
            height,
            self.content_box_insets,
            clear,
            after,
        );
        slot.y -= self.y_offset;
        slot.x -= self.insets.left;
        slot
    }

    /// Search for a space suitable for laying out a box that establishes an independent
    /// formatting context (whose border box must not overlap floats)
    pub fn find_bfc_slot(
        &self,
        min_y: f32,
        min_height: f32,
        margins: FloatInsets,
        direction: Direction,
        clear: Clear,
        after: Option<usize>,
    ) -> BfcSlot {
        let mut slot = self.bfc.float_context.find_bfc_slot(
            min_y + self.y_offset,
            min_height,
            self.content_box_insets,
            margins,
            direction,
            clear,
            after,
        );
        slot.y -= self.y_offset;
        slot.x -= self.insets.left;
        slot
    }

    /// Get the bottom of lowest relevant float for the specific clear property
    pub fn cleared_threshold(&self, clear: Clear) -> Option<f32> {
        self.bfc.float_context.cleared_threshold(clear).map(|threshold| threshold - self.y_offset)
    }

    /// Whether a float that is adjoining the current margin-collapse strut has been placed
    /// on the side(s) relevant to the passed clear property
    pub fn has_adjoining_float(&self, clear: Clear) -> bool {
        match clear {
            Clear::Left => self.adjoining_floats[0],
            Clear::Right => self.adjoining_floats[1],
            Clear::Both => self.adjoining_floats[0] || self.adjoining_floats[1],
            Clear::None => false,
        }
    }

    /// Merge adjoining float flags propagated from a child block into this block's flags
    fn merge_adjoining_floats(&mut self, flags: [bool; 2]) {
        self.adjoining_floats[0] |= flags[0];
        self.adjoining_floats[1] |= flags[1];
    }

    /// Record that in-flow content has been committed within this block, resolving the position of
    /// the current margin-collapse strut. Floats placed before this point no longer adjoin the
    /// current strut. The flags for the block's top strut are frozen at the first commit.
    fn commit_strut(&mut self) {
        if self.top_adjoining_floats.is_none() {
            self.top_adjoining_floats = Some(self.adjoining_floats);
        }
        self.adjoining_floats = [false, false];
    }

    /// The adjoining float flags for this block's top margin strut: floats placed while the
    /// position of the block's top strut was still unresolved
    fn top_adjoining_floats(&self) -> [bool; 2] {
        self.top_adjoining_floats.unwrap_or(self.adjoining_floats)
    }

    /// Update the height that descendent floats consume with the height that floats consume
    /// within a particular child (`child_contribution` is relative to this block's border-top)
    pub fn add_child_floated_content_height_contribution(&mut self, child_contribution: f32) {
        self.float_content_contribution = self.float_content_contribution.max(child_contribution);
    }

    /// Returns the height that descendent floats consume
    pub fn floated_content_height_contribution(&self) -> f32 {
        self.float_content_contribution
    }
}

#[cfg(not(feature = "float_layout"))]
impl BlockContext<'_> {
    #[inline(always)]
    /// Returns the height that descendent floats consume (always 0.0 when the float feature is disabled)
    fn float_content_contribution(&self) -> f32 {
        0.0
    }
}

use super::common::alignment::{apply_alignment_fallback, child_first_baseline, compute_alignment_offset};
#[cfg(feature = "content_size")]
use super::common::scrollable_overflow::{
    ScrollableOverflowContainer, compute_scrollable_overflow_contribution, finalize_scrollable_overflow,
};
use super::common::sizing_keyword::{SizingKeywordResolution, resolve_sizing_keyword};

/// Per-child data that is accumulated and modified over the course of the layout algorithm
struct BlockItem {
    /// The identifier for the associated node
    node_id: NodeId,

    /// The "source order" of the item. This is the index of the item within the children iterator,
    /// and controls the order in which the nodes are placed
    order: u32,

    /// Items that are tables don't have stretch sizing applied to them
    is_table: bool,

    /// Compressible replaced items resolve an auto width to their intrinsic size rather than
    /// being stretch-sized <https://www.w3.org/TR/CSS22/visudet.html#block-replaced-width>
    is_compressible_replaced: bool,

    /// For compressible replaced items, the cap on their min-content contribution from a
    /// percentage `width` or `max-width` resolved against zero
    /// <https://drafts.csswg.org/css-sizing-3/#replaced-percentage-min-contribution>
    min_content_width_cap: Option<f32>,

    /// Whether the child is a non-independent block or inline node
    is_in_same_bfc: bool,

    #[cfg(feature = "float_layout")]
    /// The `float` style of the node
    float: Float,
    #[cfg(feature = "float_layout")]
    /// The `clear` style of the node
    clear: Clear,

    /// The size style of this item. Used to detect and resolve sizing keywords
    /// (`min-content`, `max-content`, `fit-content`, `fit-content(...)`, and `stretch`).
    /// In the height (block) axis only `stretch` requires resolution: the intrinsic sizing
    /// keywords are all equal to the content size, which is what an auto height already
    /// resolves to.
    size_style: Size<Dimension>,

    /// The base size of this item
    size: Size<Option<f32>>,
    /// The minimum allowable size of this item
    min_size: Size<Option<f32>>,
    /// The maximum allowable size of this item
    max_size: Size<Option<f32>>,

    /// The overflow style of the item
    overflow: Point<Overflow>,
    /// The contain style of the item
    contain: Contain,
    /// The width of the item's scrollbars (if it has scrollbars)
    scrollbar_width: f32,

    /// The position style of the item
    position: Position,
    /// The `direction` style of the item (used to resolve `self-start`/`self-end`)
    direction: Direction,
    /// The `align-self` style of the item (used to derive the static position of out-of-flow items)
    align_self: Option<AlignSelf>,
    /// The `justify-self` style of the item (used to align in-flow items and to derive the static position of
    /// out-of-flow items)
    justify_self: Option<AlignSelf>,
    /// The final offset of this item
    inset: Rect<LengthPercentageAuto>,
    /// The margin of this item
    margin: Rect<LengthPercentageAuto>,
    /// The margin of this item
    padding: Rect<f32>,
    /// The margin of this item
    border: Rect<f32>,
    /// The sum of padding and border for this item
    padding_border_sum: Size<f32>,

    /// The computed border box size of this item
    computed_size: Size<f32>,
    /// The computed "static position" of this item. The static position is the position
    /// taking into account padding, border, margins, and scrollbar_gutters but not inset
    static_position: Point<f32>,
    /// Whether margins can be collapsed through this item
    can_be_collapsed_through: bool,

    /// Pending layout for in-flow non-floated items. Held back from `set_unrounded_layout` so the
    /// post-loop `align-content` pass in `compute_inner` can shift `location.y` before commit.
    final_layout: Option<Layout>,

    /// Out-of-flow candidates bubbled out of this (in-flow) item's subtree. Anchors are relative
    /// to the item's border box until they are translated at merge time.
    oof_candidates: OofCandidates,
}

/// Style and context conditions for collapsing this block's margins.
#[derive(Clone, Copy)]
struct BlockMarginCollapse {
    /// Whether each edge permits adjoining its children's margins.
    children_margins_adjoin_own_edges: Line<bool>,
    /// Whether the preferred height is indefinite.
    has_auto_height: bool,
    /// Whether the block can collapse through if its in-flow content also does.
    allows_collapse_through: bool,
}

impl BlockMarginCollapse {
    /// Whether the bottom margin may adjoin a child, before accounting for the used height.
    fn bottom_margin_may_collapse_with_children(self) -> bool {
        self.children_margins_adjoin_own_edges.end && self.has_auto_height
    }

    /// CSS2 §8.3.1: a positive min-height that determines the used height separates the bottom
    /// margins of an auto-height box and its last in-flow child. Max-height has no such effect.
    fn bottom_margin_collapses_with_children(self, height: f32, min_height: Option<f32>) -> bool {
        self.bottom_margin_may_collapse_with_children() && !min_height_separates_bottom_margin(height, min_height)
    }
}

/// Whether the minimum height makes the bottom margin non-adjoining.
#[inline]
fn min_height_separates_bottom_margin(height: f32, min_height: Option<f32>) -> bool {
    matches!(min_height, Some(h) if h > 0.0 && h >= height)
}

/// The block's style sizes resolved against its parent, after the box-sizing adjustment.
#[derive(Clone, Copy)]
struct BlockSizeConstraints {
    /// Preferred dimensions from `width` and `height`.
    preferred: Size<Option<f32>>,
    /// Minimum dimensions.
    min: Size<Option<f32>>,
    /// Maximum dimensions.
    max: Size<Option<f32>>,
}

/// Returns the requested size without traversing descendants if they cannot affect the needed margins.
#[inline]
fn try_compute_block_size(
    tree: &impl LayoutPartialTree,
    inputs: LayoutInput,
    known_dimensions: Size<Option<f32>>,
    raw_margin: Line<LengthPercentageAuto>,
    margin_collapse: BlockMarginCollapse,
    min_height: Option<f32>,
) -> Option<LayoutOutput> {
    if inputs.run_mode != RunMode::ComputeSize {
        return None;
    }

    let width = known_dimensions.width?;
    if inputs.axis == RequestedAxis::Horizontal {
        return Some(LayoutOutput::from_outer_size(Size { width, height: known_dimensions.height.unwrap_or(0.0) }));
    }

    let height = known_dimensions.height?;
    // Block parents need their children's margin struts and collapse-through state to size themselves.
    if margin_collapse.children_margins_adjoin_own_edges.start
        || margin_collapse.bottom_margin_collapses_with_children(height, min_height)
        || (margin_collapse.allows_collapse_through && height == 0.0)
    {
        return None;
    }

    let size = Size { width, height };
    if inputs.vertical_margins_are_collapsible == Line::FALSE && !margin_collapse.allows_collapse_through {
        return Some(LayoutOutput::from_outer_size(size));
    }

    let resolve_margin = |margin: LengthPercentageAuto| {
        CollapsibleMarginSet::from_margin(
            margin.resolve_or_zero(inputs.parent_size.width, |val, basis| tree.calc(val, basis)),
        )
    };
    Some(LayoutOutput {
        size,
        top_margin: resolve_margin(raw_margin.start),
        bottom_margin: resolve_margin(raw_margin.end),
        ..LayoutOutput::DEFAULT
    })
}

/// Computes the layout of [`LayoutPartialTree`] according to the block layout algorithm
pub fn compute_block_layout(
    tree: &mut impl LayoutBlockContainer,
    node_id: NodeId,
    inputs: LayoutInput,
    block_ctx: Option<&mut BlockContext<'_>>,
) -> LayoutOutput {
    compute_block::<false>(tree, node_id, inputs, block_ctx)
}

/// Computes a block's top margin strut without laying out children past the adjoining margins.
///
/// Use this when the caller already knows the block's size and does not need the remaining
/// layout outputs. The result is not a full layout and must not be stored in the layout cache.
pub fn compute_block_top_margin(
    tree: &mut impl LayoutBlockContainer,
    node_id: NodeId,
    inputs: LayoutInput,
    block_ctx: Option<&mut BlockContext<'_>>,
) -> CollapsibleMarginSet {
    let inputs = LayoutInput { run_mode: RunMode::ComputeSize, axis: RequestedAxis::Both, ..inputs };
    compute_block::<true>(tree, node_id, inputs, block_ctx).top_margin
}

/// Shares style and sizing resolution between layout and the top margin query.
fn compute_block<const TOP_MARGIN_ONLY: bool>(
    tree: &mut impl LayoutBlockContainer,
    node_id: NodeId,
    inputs: LayoutInput,
    block_ctx: Option<&mut BlockContext<'_>>,
) -> LayoutOutput {
    let LayoutInput { known_dimensions, parent_size, vertical_margins_are_collapsible, .. } = inputs;
    let style = tree.get_block_container_style(node_id);

    // Pull these out earlier to avoid borrowing issues
    let overflow = style.overflow();
    let is_scroll_container = overflow.x.is_scroll_container() || overflow.y.is_scroll_container();
    let contain = style.contain();
    // css-align-3 §5.1.1: a non-`normal` `align-content` makes a block container establish an
    // independent formatting context. <https://drafts.csswg.org/css-align-3/#distribution-block>
    // Layout and paint containment also establish an independent formatting context.
    // <https://drafts.csswg.org/css-contain-2/#containment-layout>
    let establishes_new_bfc = is_scroll_container
        || style.align_content().keyword != AlignContentKeyword::Normal
        || contain.establishes_independent_formatting_context();
    let aspect_ratio = style.aspect_ratio();
    let padding = style.padding().resolve_or_zero(parent_size.width, |val, basis| tree.calc(val, basis));
    let border = style.border().resolve_or_zero(parent_size.width, |val, basis| tree.calc(val, basis));
    let raw_margin = style.margin().vertical_components();
    let padding_border_size = (padding + border).sum_axes();

    // Children can adjoin a block edge only in the same formatting context and without an intervening border or padding.
    let shares_margins_with_children = !establishes_new_bfc && !style.position().is_out_of_flow();
    let children_margins_adjoin_own_edges = Line {
        start: vertical_margins_are_collapsible.start
            && shares_margins_with_children
            && padding.top == 0.0
            && border.top == 0.0,
        end: vertical_margins_are_collapsible.end
            && shares_margins_with_children
            && padding.bottom == 0.0
            && border.bottom == 0.0,
    };
    if TOP_MARGIN_ONLY && !children_margins_adjoin_own_edges.start {
        let margin_top = raw_margin.start.resolve_or_zero(parent_size.width, |val, basis| tree.calc(val, basis));
        return LayoutOutput { top_margin: CollapsibleMarginSet::from_margin(margin_top), ..LayoutOutput::DEFAULT };
    }
    let box_sizing_adjustment =
        if style.box_sizing() == BoxSizing::ContentBox { padding_border_size } else { Size::ZERO };

    let min_size = style
        .min_size()
        .maybe_resolve(parent_size, |val, basis| tree.calc(val, basis))
        .maybe_apply_aspect_ratio(aspect_ratio)
        .maybe_add(box_sizing_adjustment);
    let max_size = style
        .max_size()
        .maybe_resolve(parent_size, |val, basis| tree.calc(val, basis))
        .maybe_apply_aspect_ratio(aspect_ratio)
        .maybe_add(box_sizing_adjustment);
    let inherent_size = inputs.sizing_mode == SizingMode::InherentSize;
    let preferred_size = if inherent_size || children_margins_adjoin_own_edges.end {
        style
            .size()
            .maybe_resolve(parent_size, |val, basis| tree.calc(val, basis))
            .maybe_apply_aspect_ratio(aspect_ratio)
            .maybe_add(box_sizing_adjustment)
    } else {
        Size::NONE
    };
    let margin_collapse = BlockMarginCollapse {
        children_margins_adjoin_own_edges,
        has_auto_height: preferred_size.height.is_none(),
        allows_collapse_through: style.is_block()
            && shares_margins_with_children
            && block_ctx.as_ref().is_some_and(|ctx| !ctx.is_bfc_root())
            && !(padding.top > 0.0 || padding.bottom > 0.0 || border.top > 0.0 || border.bottom > 0.0),
    };
    let size_constraints = BlockSizeConstraints { preferred: preferred_size, min: min_size, max: max_size };
    let clamped_style_size = if inherent_size { preferred_size.maybe_clamp(min_size, max_size) } else { Size::NONE };

    drop(style);

    // If both min and max in a given axis are set and max <= min then this determines the size in that axis
    let min_max_definite_size = min_size.zip_map(max_size, |min, max| match (min, max) {
        (Some(min), Some(max)) if max <= min => Some(min),
        _ => None,
    });

    let styled_based_known_dimensions =
        known_dimensions.or(min_max_definite_size).or(clamped_style_size).maybe_max(padding_border_size);

    if let Some(output) = try_compute_block_size(
        tree,
        inputs,
        styled_based_known_dimensions,
        raw_margin,
        margin_collapse,
        min_size.height,
    ) {
        return output;
    }

    // Unwrap the block formatting context if one was passed, or else create a new one
    debug_log!("BLOCK");
    let mut output = match block_ctx {
        Some(inherited_bfc) if !establishes_new_bfc => compute_inner::<TOP_MARGIN_ONLY>(
            tree,
            node_id,
            LayoutInput { known_dimensions: styled_based_known_dimensions, ..inputs },
            inherited_bfc,
            margin_collapse,
            size_constraints,
        ),
        _ => {
            let mut root_bfc = BlockFormattingContext::new();
            let mut root_ctx = root_bfc.root_block_context();
            compute_inner::<TOP_MARGIN_ONLY>(
                tree,
                node_id,
                LayoutInput { known_dimensions: styled_based_known_dimensions, ..inputs },
                &mut root_ctx,
                margin_collapse,
                size_constraints,
            )
        }
    };

    // Layout containment suppresses the box's baseline for baseline-alignment purposes
    if contain.suppresses_baseline() {
        output.baselines = Baselines::NONE;
    }

    output
}

/// Computes the layout of [`LayoutBlockContainer`] according to the block layout algorithm
fn compute_inner<const TOP_MARGIN_ONLY: bool>(
    tree: &mut impl LayoutBlockContainer,
    node_id: NodeId,
    inputs: LayoutInput,
    #[allow(unused_mut)] mut block_ctx: &mut BlockContext<'_>,
    margin_collapse: BlockMarginCollapse,
    size_constraints: BlockSizeConstraints,
) -> LayoutOutput {
    let LayoutInput { known_dimensions, parent_size, available_space, run_mode, .. } = inputs;

    let style = tree.get_block_container_style(node_id);
    let raw_padding = style.padding();
    let raw_border = style.border();
    let raw_margin = style.margin();
    let aspect_ratio = style.aspect_ratio();
    let padding = raw_padding.resolve_or_zero(parent_size.width, |val, basis| tree.calc(val, basis));
    let border = raw_border.resolve_or_zero(parent_size.width, |val, basis| tree.calc(val, basis));
    let direction = style.direction();

    // Scrollbar gutters are reserved when the `overflow` property is set to `Overflow::Scroll`.
    // However, the axis are switched (transposed) because a node that scrolls vertically needs
    // *horizontal* space to be reserved for a scrollbar
    let scrollbar_gutter = {
        let offsets = style.overflow().transpose().map(|overflow| match overflow {
            Overflow::Scroll => style.scrollbar_width(),
            _ => 0.0,
        });
        match direction {
            Direction::Ltr => Rect { top: 0.0, left: 0.0, right: offsets.x, bottom: offsets.y },
            Direction::Rtl => Rect { top: 0.0, left: offsets.x, right: 0.0, bottom: offsets.y },
        }
    };
    let padding_border = padding + border;
    let padding_border_size = padding_border.sum_axes();
    let content_box_inset = padding_border + scrollbar_gutter;

    // Apply content box inset
    #[cfg(feature = "float_layout")]
    block_ctx.apply_content_box_inset(FloatInsets::new(content_box_inset.left, content_box_inset.right));

    let BlockSizeConstraints { preferred: size, min: min_size, max: max_size } = size_constraints;

    // css-sizing-4: a definite size in one axis transfers through `aspect-ratio`
    // to make the other definite. Deriving it from `known_dimensions` self-gates
    // the transfer — a block parent fills an axis only when it's a real
    // constraint (e.g. the stretched width at final layout) and leaves it None
    // while probing intrinsic sizes, so measure passes stay content-based. Only a
    // newly-filled axis is adopted (and clamped); an incoming known size is left
    // as the parent resolved it (re-clamping would undo padding/border overrides).
    let known_dimensions = {
        let derived = known_dimensions.maybe_apply_aspect_ratio(aspect_ratio).maybe_clamp(min_size, max_size);
        Size { width: known_dimensions.width.or(derived.width), height: known_dimensions.height.or(derived.height) }
    };
    let percentage_basis_dimensions = Size {
        width: known_dimensions.width,
        height: known_dimensions.height.filter(|_| inputs.known_dimensions_are_definite.height),
    };
    let container_content_box_size = percentage_basis_dimensions.maybe_sub(content_box_inset.sum_axes());

    #[cfg(feature = "content_size")]
    let is_scroll_container = {
        let overflow = style.overflow();
        overflow.x.is_scroll_container() || overflow.y.is_scroll_container()
    };
    let children_margins_adjoin_own_edges = margin_collapse.children_margins_adjoin_own_edges;
    let own_margins_collapse_with_children = Line {
        start: children_margins_adjoin_own_edges.start,
        end: margin_collapse.bottom_margin_may_collapse_with_children(),
    };
    let text_align = style.text_align();
    let align_content = style.align_content();
    let justify_items = style.justify_items();
    drop(style);

    // 1. Generate items
    let lazy_items = TOP_MARGIN_ONLY && known_dimensions.width.is_some();
    let mut items = if lazy_items { Vec::new() } else { generate_item_list(tree, node_id, container_content_box_size) };

    // 2. Compute container width
    let container_outer_width = known_dimensions.width.unwrap_or_else(|| {
        let available_width = available_space.width.maybe_sub(content_box_inset.horizontal_axis_sum());
        let intrinsic_width = determine_content_based_container_width(tree, &items, available_width)
            + content_box_inset.horizontal_axis_sum();
        intrinsic_width.maybe_clamp(min_size.width, max_size.width).maybe_max(Some(padding_border_size.width))
    });

    let known_outer_size = Size {
        width: Some(container_outer_width),
        height: known_dimensions.height.maybe_max(padding_border_size.height),
    };
    if let Some(output) = try_compute_block_size(
        tree,
        inputs,
        known_outer_size,
        raw_margin.vertical_components(),
        margin_collapse,
        min_size.height,
    ) {
        return output;
    }

    // Under `SizingMode::ContentSize` the container's own `height`/`min-height` are ignored,
    // so they cannot serve as the percentage basis for children either
    // (https://drafts.csswg.org/css-flexbox/#min-size-auto: the content size suggestion
    // must not be influenced by the item's specified height).
    let container_percentage_resolution_height = percentage_basis_dimensions
        .height
        .or(if inputs.sizing_mode == SizingMode::InherentSize { size.height.maybe_max(min_size.height) } else { None });

    // 3. Perform final item layout and return content height
    //
    // Percentage padding and borders resolve against the *containing block's* width
    // (`parent_size`), not the box's own width. These only differ when the box has a
    // non-stretch width. Fall back to the box's own width when the parent size is
    // unknown (e.g. at the root of the layout tree).
    let percentage_resolution_width = parent_size.width.unwrap_or(container_outer_width);
    let resolved_padding =
        raw_padding.resolve_or_zero(Some(percentage_resolution_width), |val, basis| tree.calc(val, basis));
    let resolved_border =
        raw_border.resolve_or_zero(Some(percentage_resolution_width), |val, basis| tree.calc(val, basis));
    let resolved_content_box_inset = resolved_padding + resolved_border + scrollbar_gutter;
    let items_source = if lazy_items {
        BlockItems::Lazy { node_id, indices: 0..tree.child_count(node_id) }
    } else {
        BlockItems::Buffered(items.iter_mut())
    };
    #[cfg_attr(not(feature = "content_size"), allow(unused_mut))]
    let (
        mut inflow_overflow_rect,
        mut intrinsic_outer_height,
        first_child_top_margin_set,
        last_child_bottom_margin_set,
        mut first_baseline,
    ) = perform_final_layout_on_in_flow_children::<TOP_MARGIN_ONLY, _>(
        tree,
        run_mode,
        items_source,
        container_content_box_size,
        container_outer_width,
        container_percentage_resolution_height,
        content_box_inset,
        resolved_content_box_inset,
        resolved_border,
        #[cfg(feature = "content_size")]
        resolved_padding,
        text_align,
        justify_items,
        direction,
        own_margins_collapse_with_children,
        children_margins_adjoin_own_edges,
        #[cfg(feature = "content_size")]
        is_scroll_container,
        block_ctx,
    );

    if TOP_MARGIN_ONLY {
        return LayoutOutput { top_margin: first_child_top_margin_set, ..LayoutOutput::DEFAULT };
    }
    // Root BFCs contain floats: the content height extends to the bottom margin edge of any
    // floated descendant, and the container's bottom padding and border sit below that
    #[cfg(feature = "float_layout")]
    if block_ctx.is_bfc_root() {
        intrinsic_outer_height = intrinsic_outer_height
            .max(block_ctx.floated_content_height_contribution() + resolved_content_box_inset.bottom);
    }

    let container_outer_height = known_dimensions
        .height
        .unwrap_or(intrinsic_outer_height.maybe_clamp(min_size.height, max_size.height))
        .maybe_max(Some(padding_border_size.height));
    let final_outer_size = Size { width: container_outer_width, height: container_outer_height };

    let own_bottom_margin_collapses_with_children =
        margin_collapse.bottom_margin_collapses_with_children(container_outer_height, min_size.height);

    // Apply `align-content` to in-flow non-floated items if requested. The per-item layouts were
    // held back in `item.final_layout` so that this step can shift `location.y` before tree commit.
    //
    // For block layout the entire stack of in-flow children is treated as a single alignment
    // subject. That means distribution keywords (`space-between`, `space-around`,
    // `space-evenly`, `stretch`) must invoke the single-subject fallback unconditionally —
    // which is what passing `num_items = 1` to `apply_alignment_fallback` does. The whole
    // group then shifts by one offset, with zero inter-item gap.
    if align_content.keyword != AlignContentKeyword::Normal {
        let container_inner_height = container_outer_height - resolved_content_box_inset.vertical_axis_sum();
        let inflow_content_height = intrinsic_outer_height - resolved_content_box_inset.vertical_axis_sum();
        let free_space = container_inner_height - inflow_content_height;
        let group_offset = compute_block_align_content_offset(align_content, free_space);
        first_baseline = first_baseline.map(|baseline| baseline + group_offset);
        for item in items.iter_mut() {
            if let Some(layout) = item.final_layout.as_mut() {
                layout.location.y += group_offset;
            }
            // The static positions of out-of-flow children move with the in-flow content
            if item.position.is_out_of_flow() {
                item.static_position.y += group_offset;
            }
        }
        let any_in_flow = items.iter().any(|item| item.final_layout.is_some());
        if any_in_flow {
            #[cfg(feature = "content_size")]
            {
                inflow_overflow_rect = Rect::ZERO;
                let overflow_container = ScrollableOverflowContainer {
                    parent_is_scroll_container: is_scroll_container,
                    parent_size: final_outer_size - resolved_border.sum_axes() - scrollbar_gutter.sum_axes(),
                    reversed: Point { x: direction.is_rtl(), y: false },
                    padding: resolved_padding,
                };
                for item in items.iter() {
                    if let Some(layout) = item.final_layout.as_ref() {
                        let contribution_location = Point {
                            x: layout.location.x - resolved_border.left - scrollbar_gutter.left,
                            y: layout.location.y - resolved_border.top,
                        };
                        inflow_overflow_rect = inflow_overflow_rect.union(compute_scrollable_overflow_contribution(
                            contribution_location,
                            layout.size,
                            layout.scrollable_overflow_rect.rect(),
                            layout.border,
                            item.overflow,
                            item.contain,
                            &overflow_container,
                            layout.margin.map(|value| value.min(0.0)),
                        ));
                    }
                }
            }
        }
    }

    // Determine whether this node can be collapsed through
    let all_in_flow_children_can_be_collapsed_through = items.iter().all(|item| {
        #[cfg(feature = "float_layout")]
        if item.float.is_floated() {
            return true;
        }
        item.position.is_out_of_flow() || item.can_be_collapsed_through
    });
    // CSS2 §8.3.1: a box's top and bottom margins collapse through it only if its *used* height
    // is zero, so `height`/`min-height`/`max-height` are judged by the height they resolve to
    // (e.g. `height: 1px; max-height: 0` collapses, `min-height: 1%` under an auto-height
    // parent collapses) rather than by their computed values.
    let can_be_collapsed_through = margin_collapse.allows_collapse_through
        && container_outer_height == 0.0
        && all_in_flow_children_can_be_collapsed_through;

    let mut output = LayoutOutput {
        size: final_outer_size,
        #[cfg(feature = "content_size")]
        scrollable_overflow_rect: crate::tree::ScrollableOverflow::ZERO,
        baselines: Baselines::from_first(first_baseline),
        top_margin: if own_margins_collapse_with_children.start {
            first_child_top_margin_set
        } else {
            let margin_top = raw_margin.top.resolve_or_zero(parent_size.width, |val, basis| tree.calc(val, basis));
            CollapsibleMarginSet::from_margin(margin_top)
        },
        bottom_margin: if own_bottom_margin_collapses_with_children {
            last_child_bottom_margin_set
        } else {
            let margin_bottom =
                raw_margin.bottom.resolve_or_zero(parent_size.width, |val, basis| tree.calc(val, basis));
            CollapsibleMarginSet::from_margin(margin_bottom)
        },
        margins_can_collapse_through: can_be_collapsed_through,
        oof_candidates: OofCandidates::NONE,
        oof_positioning_area: None,
    };

    // Short-circuit if computing size.
    //
    // Note: it is important that we return the margin-collapsing related outputs here as Parent block containers
    // rely on the `top_margin`/`bottom_margin` of their children to compute their own intrinsic height.
    if run_mode == RunMode::ComputeSize {
        return output;
    }

    // Commit deferred child layouts to the tree.
    for item in items.iter() {
        if let Some(layout) = item.final_layout.as_ref() {
            tree.set_unrounded_layout(item.node_id, layout);
        }
    }

    // 4. Collect out-of-flow candidates in document order (direct out-of-flow children plus
    // candidates bubbled from in-flow children's subtrees). These are laid out by the
    // out-of-flow positioning pass (`compute_oof_layout`), which runs after this algorithm.
    let mut candidates = OofCandidates::new();
    for item in items.iter_mut() {
        if item.position.is_out_of_flow() {
            // The static-position rectangle of an out-of-flow child of a block container spans
            // the container's content box in the inline axis, and is a zero-height line at the
            // child's hypothetical position in the block axis. The child's self-alignment
            // properties determine how it is aligned within that rectangle.
            // <https://www.w3.org/TR/css-position-3/#staticpos-rect>
            let inline_area = Line {
                start: resolved_content_box_inset.left,
                end: container_outer_width - resolved_content_box_inset.right,
            };
            let block_area = Line { start: item.static_position.y, end: item.static_position.y };
            // A `justify_self` of `None` takes the container's `justify-items`. Block containers have
            // no `align-items`, so an `align_self` of `None` behaves as `normal`.
            let justify_self =
                item.justify_self.unwrap_or(justify_items).resolve_self_relative(item.direction, direction, true);
            let align_self =
                item.align_self.unwrap_or(AlignItems::NORMAL).resolve_self_relative(item.direction, direction, false);
            candidates.push(OofCandidate {
                node: item.node_id,
                order: item.order,
                position: item.position,
                static_position: Point {
                    x: AxisStaticPosition::from_alignment(justify_self, inline_area, direction.is_rtl()),
                    y: AxisStaticPosition::from_alignment(align_self, block_area, false),
                },
            });
        } else if !item.oof_candidates.is_empty() {
            // Translate anchors from item-relative to container-relative coordinates
            if let Some(layout) = item.final_layout.as_ref() {
                item.oof_candidates.translate(layout.location);
            }
            candidates.append(&mut item.oof_candidates);
        }
    }

    let absolute_position_inset = resolved_border + scrollbar_gutter;
    let absolute_position_area = final_outer_size - absolute_position_inset.sum_axes();
    let absolute_position_offset = Point { x: absolute_position_inset.left, y: absolute_position_inset.top };
    output.oof_candidates = candidates;
    output.oof_positioning_area =
        Some(OofPositioningArea { size: absolute_position_area, offset: absolute_position_offset });

    #[cfg(feature = "content_size")]
    {
        let client_width =
            (final_outer_size.width - resolved_border.horizontal_axis_sum() - scrollbar_gutter.horizontal_axis_sum())
                .max(0.0);
        if direction.is_rtl() {
            inflow_overflow_rect = inflow_overflow_rect.union(Rect { right: client_width, ..Rect::ZERO });
        }
        if is_scroll_container {
            inflow_overflow_rect = inflow_overflow_rect.union(Rect {
                left: if direction.is_rtl() { (client_width - resolved_padding.left).min(0.0) } else { 0.0 },
                right: if direction.is_rtl() { client_width } else { resolved_padding.right },
                top: 0.0,
                bottom: resolved_padding.bottom,
            });
        }
        output.scrollable_overflow_rect = finalize_scrollable_overflow(
            inflow_overflow_rect,
            final_outer_size - resolved_border.sum_axes() - scrollbar_gutter.sum_axes(),
            Point { x: direction.is_rtl(), y: false },
            is_scroll_container,
        );
    }

    // 5. Perform hidden layout on hidden children
    let len = tree.child_count(node_id);
    for order in 0..len {
        let child = tree.get_child_id(node_id, order);
        let child_style = tree.get_block_child_style(child);
        if child_style.box_generation_mode() == BoxGenerationMode::None {
            drop(child_style);
            tree.set_unrounded_layout(child, &Layout::with_order(order as u32));
            tree.perform_child_layout(
                child,
                Size::NONE,
                Size::NONE,
                Size::MAX_CONTENT,
                SizingMode::InherentSize,
                Line::FALSE,
            );
        }
    }

    output
}

/// Materialize the items needed by full layout or intrinsic width measurement.
#[inline]
fn generate_item_list(
    tree: &impl LayoutBlockContainer,
    node: NodeId,
    node_inner_size: Size<Option<f32>>,
) -> Vec<BlockItem> {
    tree.child_ids(node)
        .map(|child_node_id| (child_node_id, tree.get_block_child_style(child_node_id)))
        .filter(|(_, style)| style.box_generation_mode() != BoxGenerationMode::None)
        .enumerate()
        .map(|(order, (child_node_id, child_style))| {
            generate_item(tree, child_node_id, child_style, node_inner_size, order)
        })
        .collect()
}

/// Keep item sizing identical for the full layout and the top margin walk.
#[inline]
fn generate_item(
    tree: &impl LayoutBlockContainer,
    child_node_id: NodeId,
    child_style: impl BlockItemStyle,
    node_inner_size: Size<Option<f32>>,
    order: usize,
) -> BlockItem {
    let aspect_ratio = child_style.aspect_ratio();
    let padding = child_style.padding().resolve_or_zero(node_inner_size.width, |val, basis| tree.calc(val, basis));
    let border = child_style.border().resolve_or_zero(node_inner_size.width, |val, basis| tree.calc(val, basis));
    let pb_sum = (padding + border).sum_axes();
    let box_sizing_adjustment = if child_style.box_sizing() == BoxSizing::ContentBox { pb_sum } else { Size::ZERO };

    let position = child_style.position();
    let overflow = child_style.overflow();

    #[cfg(feature = "float_layout")]
    let float = child_style.float();
    #[cfg(feature = "float_layout")]
    let is_not_floated = float == Float::None;

    #[cfg(not(feature = "float_layout"))]
    let is_not_floated = true;

    let is_block = child_style.is_block();
    let is_table = child_style.is_table();
    let is_compressible_replaced = child_style.is_compressible_replaced();
    let min_content_width_cap = if is_compressible_replaced {
        let calc = |val, basis| tree.calc(val, basis);
        let width = child_style.size().width.maybe_resolve(Some(0.0), calc);
        let max_width = child_style.max_size().width.maybe_resolve(Some(0.0), calc);
        width.map_or(max_width, |width| Some(width.maybe_min(max_width))).maybe_add(box_sizing_adjustment.width)
    } else {
        None
    };
    let is_scroll_container = overflow.x.is_scroll_container() || overflow.y.is_scroll_container();
    let contain = child_style.contain();

    let is_in_same_bfc: bool = is_block
        && !is_table
        && !child_style.is_replaced()
        && !position.is_out_of_flow()
        && is_not_floated
        && !is_scroll_container
        && !contain.establishes_independent_formatting_context()
        && child_style.align_content().keyword == AlignContentKeyword::Normal;

    BlockItem {
        node_id: child_node_id,
        order: order as u32,
        is_table,
        is_compressible_replaced,
        min_content_width_cap,
        is_in_same_bfc,
        #[cfg(feature = "float_layout")]
        float,
        #[cfg(feature = "float_layout")]
        clear: child_style.clear(),
        size_style: child_style.size(),
        size: child_style
            .size()
            .maybe_resolve(node_inner_size, |val, basis| tree.calc(val, basis))
            .maybe_apply_aspect_ratio(aspect_ratio)
            .maybe_add(box_sizing_adjustment),
        min_size: child_style
            .min_size()
            .maybe_resolve(node_inner_size, |val, basis| tree.calc(val, basis))
            .maybe_apply_aspect_ratio(aspect_ratio)
            .maybe_add(box_sizing_adjustment),
        max_size: child_style
            .max_size()
            .maybe_resolve(node_inner_size, |val, basis| tree.calc(val, basis))
            .maybe_apply_aspect_ratio(aspect_ratio)
            .maybe_add(box_sizing_adjustment),
        overflow,
        contain,
        scrollbar_width: child_style.scrollbar_width(),
        position,
        direction: child_style.direction(),
        align_self: child_style.align_self(),
        justify_self: child_style.justify_self(),
        inset: child_style.inset(),
        margin: child_style.margin(),
        padding,
        border,
        padding_border_sum: pb_sum,

        // Fields to be computed later (for now we initialise with dummy values)
        computed_size: Size::zero(),
        static_position: Point::zero(),
        can_be_collapsed_through: false,
        final_layout: None,
        oof_candidates: OofCandidates::new(),
    }
}

/// A top margin query can stop before making items for the remaining children.
enum BlockItems<'a> {
    /// An existing list of items whose layout will be committed by the caller.
    Buffered(core::slice::IterMut<'a, BlockItem>),
    /// Children whose items are needed only for the duration of the current iteration.
    Lazy {
        /// Container whose children are being visited.
        node_id: NodeId,
        /// Remaining child indices; an iterator borrowing the tree would block child layout calls.
        indices: core::ops::Range<usize>,
    },
}

/// Resolve the `stretch` sizing keyword for an item's height style. In the block axis the
/// intrinsic sizing keywords (`min-content`, `max-content`, `fit-content`, `fit-content(...)`)
/// are all equal to the content size, which is what an auto height already resolves to, so
/// only `stretch` requires explicit resolution.
///
/// Each of the item's block-axis margins is subtracted from the stretch size unless it is
/// flagged in `margins_treated_as_zero`: when stretching a block-level box, a margin that
/// could collapse through the corresponding edge of the containing block (which has neither
/// border nor padding on that side and does not establish a new BFC) is treated as zero.
/// <https://github.com/w3c/csswg-drafts/issues/11044#issuecomment-2599101601>
/// <https://github.com/w3c/csswg-drafts/issues/13260>
#[inline]
fn resolve_stretch_height(
    height_style: Dimension,
    container_inner_height: Option<f32>,
    item_margin: Rect<f32>,
    margins_treated_as_zero: Line<bool>,
) -> Option<f32> {
    if !height_style.is_stretch() {
        return None;
    }
    let mut height = container_inner_height?;
    if !margins_treated_as_zero.start {
        height -= item_margin.top;
    }
    if !margins_treated_as_zero.end {
        height -= item_margin.bottom;
    }
    Some(height)
}

/// Compute the offset applied to a box by its `inset` if it is `position: relative` (CSS2.2 9.4.3).
///
/// Percentages resolve against the containing block's content box (`parent_size`); a percentage
/// that cannot be resolved behaves as `auto`. If both insets in an axis are non-auto, `top` wins
/// over `bottom`, and `left` wins over `right` in LTR (`right` over `left` in RTL).
#[inline]
fn resolve_relative_offset(
    item: &BlockItem,
    parent_size: Size<Option<f32>>,
    direction: Direction,
    tree: &impl LayoutPartialTree,
) -> Point<f32> {
    if item.position != Position::Relative {
        return Point::ZERO;
    }
    let inset = item.inset.zip_size(parent_size, |p, s| p.maybe_resolve(s, |val, basis| tree.calc(val, basis)));
    let x = if direction.is_rtl() {
        inset.right.map(|x| -x).or(inset.left)
    } else {
        inset.left.or(inset.right.map(|x| -x))
    };
    Point { x: x.unwrap_or(0.0), y: inset.top.or(inset.bottom.map(|x| -x)).unwrap_or(0.0) }
}

/// Compute the content-based width in the case that the width of the container is not known
#[inline]
fn determine_content_based_container_width(
    tree: &mut impl LayoutPartialTree,
    items: &[BlockItem],
    available_width: AvailableSpace,
) -> f32 {
    let available_space = Size { width: available_width, height: AvailableSpace::MinContent };

    let mut max_child_width = 0.0;
    #[cfg(feature = "float_layout")]
    let mut float_contribution = FloatIntrinsicWidthCalculator::new(available_width);
    for item in items.iter().filter(|item| !item.position.is_out_of_flow()) {
        let known_dimensions = item.size.maybe_clamp(item.min_size, item.max_size);

        let item_x_margin_sum = item
            .margin
            .resolve_or_zero(available_space.width.into_option(), |val, basis| tree.calc(val, basis))
            .horizontal_axis_sum();
        let width = known_dimensions.width.unwrap_or_else(|| {
            let item_available_width =
                match resolve_sizing_keyword(item.size_style.width, None, None, |val, basis| tree.calc(val, basis)) {
                    Some(SizingKeywordResolution::Measure(available_width)) => available_width,
                    Some(SizingKeywordResolution::Exact(width)) => AvailableSpace::Definite(width),
                    None => available_space.width.maybe_sub(item_x_margin_sum),
                };
            let width = tree.measure_child_size(
                item.node_id,
                known_dimensions,
                Size::NONE,
                Size { width: item_available_width, height: available_space.height },
                SizingMode::InherentSize,
                crate::AbsoluteAxis::Horizontal,
                // Must match the value passed when laying the item out (see `Cache`)
                if item.is_in_same_bfc { Line::TRUE } else { Line::FALSE },
            );
            // The cap is the item's min-content contribution, so its fit-content contribution is
            // min(max-content, max(cap, available))
            match (item.min_content_width_cap, item_available_width) {
                (Some(cap), AvailableSpace::MinContent) => width.min(cap).maybe_max(item.min_size.width),
                (Some(cap), AvailableSpace::Definite(available)) => {
                    width.min(cap.max(available)).maybe_max(item.min_size.width)
                }
                _ => width,
            }
        });

        let width = f32_max(width, item.padding_border_sum.width) + item_x_margin_sum;

        #[cfg(feature = "float_layout")]
        if let Some(direction) = item.float.float_direction() {
            float_contribution.add_float(width, direction, item.clear);
            continue;
        }

        max_child_width = f32_max(max_child_width, width);
    }

    #[cfg(feature = "float_layout")]
    {
        max_child_width = max_child_width.max(float_contribution.result());
    }

    max_child_width
}

/// Resolve the known dimensions an in-flow block-level item is laid out with
#[allow(clippy::too_many_arguments)]
fn block_item_known_dimensions(
    tree: &mut impl LayoutBlockContainer,
    item: &BlockItem,
    stretch_width: f32,
    container_inner_width: f32,
    container_percentage_resolution_height: Option<f32>,
    item_non_auto_margin: Rect<f32>,
    children_margins_adjoin_own_edges: Line<bool>,
    parent_size: Size<Option<f32>>,
    is_stretch: bool,
    is_fit_content: bool,
) -> Size<Option<f32>> {
    // Unless stretched, tables and compressible replaced elements resolve their own width
    // <https://www.w3.org/TR/CSS22/visudet.html#block-replaced-width>
    if (item.is_table || item.is_compressible_replaced) && !is_stretch {
        Size::NONE
    } else {
        // The automatic width of a block-level box whose `justify-self` is neither `normal` nor `stretch`
        // is equivalent to `fit-content` rather than `stretch`
        let width_style = if is_fit_content && item.size_style.width.is_auto() {
            Dimension::fit_content()
        } else {
            item.size_style.width
        };

        // Items with a sizing keyword width (min-content, max-content, fit-content,
        // fit-content(...), stretch) resolve their width either directly or by measuring
        // the item under the corresponding available space constraint
        let keyword_width =
            resolve_sizing_keyword(width_style, Some(stretch_width), Some(container_inner_width), |val, basis| {
                tree.calc(val, basis)
            })
            .map(|resolution| match resolution {
                SizingKeywordResolution::Exact(width) => width,
                SizingKeywordResolution::Measure(item_available_width) => tree.measure_child_size(
                    item.node_id,
                    Size::NONE,
                    parent_size,
                    Size { width: item_available_width, height: AvailableSpace::MaxContent },
                    SizingMode::InherentSize,
                    crate::AbsoluteAxis::Horizontal,
                    // Must match the value passed when laying the item out (see `Cache`)
                    if item.is_in_same_bfc { Line::TRUE } else { Line::FALSE },
                ),
            });

        let keyword_height = resolve_stretch_height(
            item.size_style.height,
            container_percentage_resolution_height,
            item_non_auto_margin,
            children_margins_adjoin_own_edges,
        );

        item.size
            .map_width(|width| {
                Some(
                    width
                        .or(keyword_width)
                        .unwrap_or(stretch_width)
                        .maybe_clamp(item.min_size.width, item.max_size.width),
                )
            })
            .map_height(|height| height.or(keyword_height))
            .maybe_clamp(item.min_size, item.max_size)
    }
}

/// A nonzero used height rules out collapse-through, but the bottom strut must also be independent
/// of the children before the caller can request just the top strut.
#[inline]
fn block_item_size_for_top_margin_query(item: &BlockItem, known_dimensions: Size<Option<f32>>) -> Option<Size<f32>> {
    let width = known_dimensions.width?.max(item.padding_border_sum.width);
    let height = known_dimensions.height?.max(item.padding_border_sum.height);
    (height > 0.0
        && (item.size.height.is_some()
            || item.padding.bottom != 0.0
            || item.border.bottom != 0.0
            || min_height_separates_bottom_margin(height, item.min_size.height)))
    .then_some(Size { width, height })
}

/// Compute each child's final size and position
#[inline]
#[allow(clippy::too_many_arguments)]
fn perform_final_layout_on_in_flow_children<const TOP_MARGIN_ONLY: bool, Tree: LayoutBlockContainer>(
    tree: &mut Tree,
    run_mode: RunMode,
    mut items: BlockItems<'_>,
    item_size_basis: Size<Option<f32>>,
    container_outer_width: f32,
    container_percentage_resolution_height: Option<f32>,
    content_box_inset: Rect<f32>,
    resolved_content_box_inset: Rect<f32>,
    resolved_border: Rect<f32>,
    #[cfg(feature = "content_size")] resolved_padding: Rect<f32>,
    text_align: TextAlign,
    justify_items: AlignItems,
    direction: Direction,
    own_margins_collapse_with_children: Line<bool>,
    children_margins_adjoin_own_edges: Line<bool>,
    #[cfg(feature = "content_size")] is_scroll_container: bool,
    block_ctx: &mut BlockContext<'_>,
) -> (Rect<f32>, f32, CollapsibleMarginSet, CollapsibleMarginSet, Option<f32>) {
    // Resolve container_inner_width for sizing child nodes using initial content_box_inset
    let container_inner_width = (container_outer_width - resolved_content_box_inset.horizontal_axis_sum()).max(0.0);
    #[cfg(feature = "content_size")]
    let overflow_container = ScrollableOverflowContainer {
        parent_is_scroll_container: is_scroll_container,
        parent_size: Size { width: container_inner_width + resolved_padding.horizontal_axis_sum(), height: 0.0 },
        reversed: Point { x: direction.is_rtl(), y: false },
        padding: resolved_padding,
    };
    let container_percentage_resolution_height =
        container_percentage_resolution_height.maybe_sub(resolved_content_box_inset.vertical_axis_sum());
    let parent_size = Size { width: Some(container_inner_width), height: container_percentage_resolution_height };
    // Vertical available space in block flow is indefinite, NOT a min-content
    // constraint: MaxContent is taffy's representation of "indefinite".
    // Passing MinContent here made every descendant grid believe it was being
    // sized under a min-content constraint, in which the maximize-tracks step
    // has zero free space — so auto rows containing only scroll-container
    // items (overflow != visible, automatic minimum size = 0) collapsed to
    // zero height. Browsers size such rows to the item's content.
    let available_space =
        Size { width: AvailableSpace::Definite(container_inner_width), height: AvailableSpace::MaxContent };

    // TODO: handle nested blocks with different widths
    #[cfg(feature = "float_layout")]
    if block_ctx.is_bfc_root() {
        block_ctx.set_width(container_outer_width);
        block_ctx.apply_content_box_inset(FloatInsets::new(
            resolved_content_box_inset.left,
            resolved_content_box_inset.right,
        ));
    }

    // If this block's top margin does not collapse with its children's then the position of its
    // top margin strut is resolved relative to it, and floats adjoining ancestor struts do not
    // adjoin this block's strut.
    #[cfg(feature = "float_layout")]
    if !own_margins_collapse_with_children.start {
        block_ctx.commit_strut();
    }

    #[cfg_attr(not(feature = "content_size"), allow(unused_mut))]
    let mut inflow_overflow_rect = Rect::ZERO;
    let mut committed_y_offset = resolved_content_box_inset.top;
    let mut y_offset_for_absolute = resolved_content_box_inset.top;
    let mut first_child_top_margin_set = CollapsibleMarginSet::ZERO;
    let mut active_collapsible_margin_set = CollapsibleMarginSet::ZERO;
    let mut is_collapsing_with_first_margin_set = true;
    let mut first_baseline: Option<f32> = None;
    // Whether the active margin set contains the margins of a self-collapsing element with
    // clearance. Such margins collapse with the margins of following siblings but the resulting
    // margin does not collapse with the bottom margin of the parent block.
    let mut active_margin_set_has_clearance = false;

    #[cfg(feature = "float_layout")]
    let mut has_active_floats = block_ctx.has_active_floats(committed_y_offset);
    #[cfg(not(feature = "float_layout"))]
    let has_active_floats = false;

    loop {
        let mut generated_item;
        let item = match &mut items {
            BlockItems::Buffered(items) => {
                let Some(item) = items.next() else { break };
                item
            }
            BlockItems::Lazy { node_id, indices } => {
                let Some(index) = indices.next() else { break };
                let child = tree.get_child_id(*node_id, index);
                let style = tree.get_block_child_style(child);
                if style.box_generation_mode() == BoxGenerationMode::None {
                    continue;
                }
                generated_item = generate_item(tree, child, style, item_size_basis, index);
                &mut generated_item
            }
        };
        if item.position.is_out_of_flow() {
            let x = match direction {
                Direction::Ltr => resolved_content_box_inset.left,
                Direction::Rtl => container_outer_width - resolved_content_box_inset.right,
            };
            item.static_position = Point { x, y: y_offset_for_absolute }
        } else {
            let item_margin = item
                .margin
                .map(|margin| margin.resolve_to_option(container_inner_width, |val, basis| tree.calc(val, basis)));
            let item_non_auto_margin = item_margin.map(|m| m.unwrap_or(0.0));
            let item_non_auto_x_margin_sum = item_non_auto_margin.horizontal_axis_sum();

            let scrollbar_size = Size {
                width: if item.overflow.y == Overflow::Scroll { item.scrollbar_width } else { 0.0 },
                height: if item.overflow.x == Overflow::Scroll { item.scrollbar_width } else { 0.0 },
            };

            // Handle floated boxes
            #[cfg(feature = "float_layout")]
            if let Some(float_direction) = item.float.float_direction() {
                has_active_floats = true;

                // A float with `width: auto` is shrink-to-fit (fit-content) sized: the available
                // space clamped between its min-content and max-content sizes.
                let available_width = (container_inner_width - item_non_auto_x_margin_sum).max(0.0);
                let (item_known_width, item_available_width) = match resolve_sizing_keyword(
                    item.size_style.width,
                    Some(available_width),
                    Some(container_inner_width),
                    |val, basis| tree.calc(val, basis),
                ) {
                    Some(SizingKeywordResolution::Measure(available)) => (None, available),
                    Some(SizingKeywordResolution::Exact(width)) => (Some(width), AvailableSpace::Definite(width)),
                    None => (None, AvailableSpace::Definite(available_width)),
                };
                let item_known_height = resolve_stretch_height(
                    item.size_style.height,
                    container_percentage_resolution_height,
                    item_non_auto_margin,
                    // The margins of a float never collapse
                    Line::FALSE,
                );
                let mut item_layout = tree.perform_child_layout(
                    item.node_id,
                    Size { width: item_known_width, height: item_known_height },
                    parent_size,
                    Size { width: item_available_width, height: AvailableSpace::MaxContent },
                    SizingMode::InherentSize,
                    // A float establishes a new block formatting context: its margins do not
                    // collapse with the margins of its children
                    Line::FALSE,
                );
                item.oof_candidates = item_layout.oof_candidates.take();
                let margin_box = item_layout.size + item_non_auto_margin.sum_axes();

                // Floats that occur between collapsing margins are positioned as if they had an otherwise
                // empty anonymous block parent taking part in the flow, so the pending collapsible margins
                // contribute to the float's minimum y position (unless those margins collapse with the
                // container's own top margin, in which case they are applied outside the container).
                //
                // In the latter case the position of the float is not fully resolved: margins contributed
                // by later siblings can still collapse into the strut and move the container (and float).
                // Such floats force clearance on cleared elements whose margins adjoin the same strut.
                let adjoins_unresolved_strut =
                    is_collapsing_with_first_margin_set && own_margins_collapse_with_children.start;
                let y_offset_for_float = if adjoins_unresolved_strut {
                    committed_y_offset
                } else {
                    committed_y_offset + active_collapsible_margin_set.resolve()
                };

                let mut location = block_ctx.place_floated_box(
                    item.node_id.into(),
                    margin_box,
                    y_offset_for_float,
                    float_direction,
                    item.clear,
                    adjoins_unresolved_strut,
                );

                // Ensure that content that appears after a float does not get positioned before/above the float
                //
                // FIXME: this isn't quite right, because a second float at the same location
                // shouldn't cause content to push down to it's level
                // committed_y_offset = committed_y_offset.max(location.y);
                // y_offset_for_absolute = y_offset_for_absolute.max(location.y);

                // Convert the margin-box location returned by float placement into a border-box location
                // for the output Layout
                location.y += item_non_auto_margin.top;
                location.x += item_non_auto_margin.left;

                // A relatively positioned float is placed as a float first, then offset by its
                // inset. The offset does not affect the placement of other content (CSS 2.2 9.4.3).
                let inset_offset = resolve_relative_offset(item, parent_size, direction, tree);
                location.x += inset_offset.x;
                location.y += inset_offset.y;

                // println!("BLOCK FLOATED BOX ({:?}) {:?}", item.node_id, float_direction);
                // println!("w:{} h:{} x:{}, y:{}", margin_box.width, margin_box.height, location.x, location.y);

                // Deferred to the post-loop pass in `compute_inner` (like in-flow items) so that
                // `align-content` can shift `location.y` before the layout is committed.
                item.final_layout = Some(Layout {
                    order: item.order,
                    size: item_layout.size,
                    #[cfg(feature = "content_size")]
                    scrollable_overflow_rect: item_layout.scrollable_overflow_rect,
                    scrollbar_size,
                    location,
                    padding: item.padding,
                    border: item.border,
                    margin: item_non_auto_margin,
                });

                #[cfg(feature = "content_size")]
                {
                    // TODO: Should the overflow of floated boxes count as "inflow_overflow_rect"
                    // or should it be counted separately?
                    let contribution_location = Point {
                        x: location.x - resolved_content_box_inset.left + resolved_padding.left,
                        y: location.y - resolved_border.top,
                    };
                    inflow_overflow_rect = inflow_overflow_rect.union(compute_scrollable_overflow_contribution(
                        contribution_location,
                        item_layout.size,
                        item_layout.scrollable_overflow_rect.rect(),
                        item.border,
                        item.overflow,
                        item.contain,
                        &overflow_container,
                        item_non_auto_margin.map(|value| value.min(0.0)),
                    ));
                }

                continue;
            }

            // Handle non-floated boxes

            // `justify-self` on an in-flow block-level box (css-align-3 §6.1.1). `None` takes the
            // container's `justify-items`, and `normal` lays the box out according to the default
            // block layout rules. `stretch` does too: the default rules already stretch an
            // auto-width box, so it only differs from `normal` for tables and replaced boxes, which
            // would otherwise resolve their own width.
            let justify_self =
                item.justify_self.unwrap_or(justify_items).resolve_self_relative(item.direction, direction, true);
            let is_stretch = justify_self.keyword == AlignItemsKeyword::Stretch;
            // The (resolved) `justify-self` if it is neither `normal` nor `stretch`
            let non_stretch_justify_self = match justify_self.keyword {
                AlignItemsKeyword::Normal | AlignItemsKeyword::Stretch => None,
                _ => Some(justify_self),
            };

            // The inputs to lay the item out with, given the stretch width available to it
            let item_inputs = |tree: &mut Tree, stretch_width: f32| LayoutInput {
                run_mode,
                sizing_mode: SizingMode::InherentSize,
                axis: RequestedAxis::Both,
                known_dimensions: block_item_known_dimensions(
                    tree,
                    item,
                    stretch_width,
                    container_inner_width,
                    container_percentage_resolution_height,
                    item_non_auto_margin,
                    children_margins_adjoin_own_edges,
                    parent_size,
                    is_stretch,
                    non_stretch_justify_self.is_some(),
                ),
                known_dimensions_are_definite: Size { width: true, height: true },
                parent_size,
                available_space: available_space.map_width(|_| AvailableSpace::Definite(stretch_width)),
                vertical_margins_are_collapsible: if item.is_in_same_bfc { Line::TRUE } else { Line::FALSE },
            };

            let mut y_margin_offset: f32 = 0.0;
            #[cfg(feature = "float_layout")]
            let mut item_avoids_floats = false;
            #[cfg(feature = "float_layout")]
            let mut item_pushed_below_float = false;

            let (stretch_width, float_avoiding_position, float_avoiding_width) = if item.is_in_same_bfc {
                let stretch_width = (container_inner_width - item_non_auto_x_margin_sum).max(0.0);
                let position = Point { x: 0.0, y: 0.0 };
                let width = 0.0;

                (stretch_width, position, width)
            } else {
                'block: {
                    // Set y_margin_offset (different bfc child)
                    if !is_collapsing_with_first_margin_set || !own_margins_collapse_with_children.start {
                        y_margin_offset =
                            active_collapsible_margin_set.collapse_with_margin(item_non_auto_margin.top).resolve();
                    };
                    let min_y = committed_y_offset + y_margin_offset;

                    // In addition to the running flag, check the float context directly:
                    // floats placed by the subtree of a preceding in-flow sibling (in the same
                    // BFC) are not reflected in the flag
                    #[cfg(feature = "float_layout")]
                    if has_active_floats || block_ctx.has_active_floats(min_y) {
                        let x_margins = FloatInsets::new(item_non_auto_margin.left, item_non_auto_margin.right);
                        // An auto width resolves to at least the negation of the margin sum
                        // (so that the margin box width is non-negative, per CSS2 §10.3.3)
                        let min_auto_width = -item_non_auto_x_margin_sum;

                        // Find the highest slot (at or below `min_y`) with enough horizontal space
                        // for the item's border box, which must not overlap any float
                        // The item's height isn't known until it is laid out, so only its styled
                        // (minimum) height is checked against floats below its top edge
                        let min_height = item
                            .size
                            .height
                            .maybe_clamp(item.min_size.height, item.max_size.height)
                            .or(item.min_size.height)
                            .unwrap_or(0.0)
                            .max(item.padding_border_sum.height);
                        let fits_in_slot = |slot: &BfcSlot| {
                            let width = item
                                .size
                                .width
                                .unwrap_or(slot.stretch_width.max(min_auto_width).max(0.0))
                                .maybe_clamp(item.min_size.width, item.max_size.width)
                                // The border box is never narrower than its padding and borders
                                .max(item.padding_border_sum.width);
                            width <= slot.border_width + FIT_TOLERANCE
                        };

                        // The item may be taller than its minimum height, and so extend down beside
                        // further floats that narrow the slot. Lay it out (with the same inputs as
                        // its final layout, so that it is cached) and narrow the slot to the floats
                        // beside its height until its height no longer reaches further floats. Like
                        // Gecko and Servo, only retry when the slot gets strictly narrower: slot widths
                        // come from float edges, so this terminates.
                        // An item that resolves its own width (a table or replaced box that isn't
                        // stretched) may be laid out wider than the width tested by `fits_in_slot`
                        // (e.g. a table is never narrower than its min-content width), so its
                        // laid-out width is checked against the slot too.
                        // Returns `None` if the item doesn't fit beside the floats at this position.
                        let check_laid_out_width = (item.is_table || item.is_compressible_replaced) && !is_stretch;
                        let fit_to_slot = |tree: &mut Tree, mut slot: BfcSlot, after: Option<usize>| {
                            if slot.height == f32::INFINITY && !check_laid_out_width {
                                return Some(slot);
                            }
                            let mut stretch_width = slot.stretch_width.max(min_auto_width).max(0.0);
                            loop {
                                let inputs = item_inputs(tree, stretch_width);
                                let Size { width, height } = tree.compute_child_layout(item.node_id, inputs).size;
                                if check_laid_out_width && width > slot.border_width + FIT_TOLERANCE {
                                    return None;
                                }
                                if height <= slot.height {
                                    return Some(slot);
                                }
                                slot = block_ctx.find_bfc_slot(
                                    min_y,
                                    height.max(min_height),
                                    x_margins,
                                    direction,
                                    item.clear,
                                    after,
                                );
                                if !fits_in_slot(&slot) {
                                    return None;
                                }
                                let narrower_stretch_width = slot.stretch_width.max(min_auto_width).max(0.0);
                                if narrower_stretch_width >= stretch_width {
                                    if check_laid_out_width && width > slot.border_width + FIT_TOLERANCE {
                                        return None;
                                    }
                                    return Some(slot);
                                }
                                stretch_width = narrower_stretch_width;
                            }
                        };

                        let mut slot_segment = None;
                        let slot = loop {
                            let slot = block_ctx.find_bfc_slot(
                                min_y,
                                min_height,
                                x_margins,
                                direction,
                                item.clear,
                                slot_segment,
                            );
                            let Some(segment_id) = slot.segment_id else { break slot };
                            if fits_in_slot(&slot) {
                                if let Some(slot) = fit_to_slot(tree, slot, slot_segment) {
                                    break slot;
                                }
                            }
                            slot_segment = Some(segment_id);
                        };

                        // If the item had to move down to avoid floats then it "separates from the
                        // float": similarly to clearance, its top margin no longer collapses with
                        // the parent's margins.
                        if slot.y > min_y {
                            item_pushed_below_float = true;
                        }

                        has_active_floats = slot.segment_id.is_some();
                        item_avoids_floats = true;
                        let stretch_width = slot.stretch_width.max(min_auto_width).max(0.0);
                        break 'block (stretch_width, Point { x: slot.x, y: slot.y }, slot.border_width);
                    }

                    if !has_active_floats {
                        let stretch_width = (container_inner_width - item_non_auto_x_margin_sum).max(0.0);
                        break 'block (
                            stretch_width,
                            Point { x: resolved_content_box_inset.left, y: min_y },
                            container_inner_width,
                        );
                    }

                    unreachable!("One of the above cases will always be hit");
                }
            };

            let inputs = item_inputs(tree, stretch_width);

            #[cfg(feature = "float_layout")]
            let clear_threshold = block_ctx.cleared_threshold(item.clear);
            #[cfg(feature = "float_layout")]
            let clear_pos = clear_threshold.unwrap_or(f32::NEG_INFINITY);
            #[cfg(not(feature = "float_layout"))]
            let clear_pos = f32::NEG_INFINITY;

            // The height consumed by floats within a same-BFC child, relative to the child's
            // border-top. Added to the parent's contribution once the child's position is known.
            #[cfg(feature = "float_layout")]
            let mut child_float_contribution = f32::NEG_INFINITY;

            let mut item_layout = if item.is_in_same_bfc {
                // Replaced elements may not have a known width (they are sized by their
                // measure function rather than stretch-sized)
                let width = inputs.known_dimensions.width.unwrap_or(stretch_width).max(item.padding_border_sum.width);

                // TODO: account for auto margins
                let inset_left = item_non_auto_margin.left + content_box_inset.left;
                let inset_right = container_outer_width - width - inset_left;
                let insets = FloatInsets::new(inset_left, inset_right);

                // Compute child layout. The child's position is estimated from its top margin collapsed with
                // the preceding margins (the child's own collapsed-through margins are not yet known).
                let estimated_y = committed_y_offset
                    + active_collapsible_margin_set.collapse_with_margin(item_non_auto_margin.top).resolve();
                let mut child_block_ctx = block_ctx.sub_context(estimated_y.max(clear_pos), insets);
                // The item's resolved styles can stand in for the child's only when they share a percentage basis.
                let known_size = if run_mode == RunMode::ComputeSize
                    && item_size_basis == parent_size
                    && item.padding.top == 0.0
                    && item.border.top == 0.0
                {
                    block_item_size_for_top_margin_query(item, inputs.known_dimensions)
                        .filter(|_| tree.child_count(item.node_id) != 0)
                } else {
                    None
                };
                let output = if let Some(size) = known_size {
                    let top_margin =
                        tree.compute_block_child_top_margin(item.node_id, inputs, Some(&mut child_block_ctx));
                    LayoutOutput { size, top_margin, ..LayoutOutput::DEFAULT }
                } else {
                    tree.compute_block_child_layout(item.node_id, inputs, Some(&mut child_block_ctx))
                };

                // Extract float contribution from child block context
                #[cfg(feature = "float_layout")]
                {
                    child_float_contribution = child_block_ctx.floated_content_height_contribution();
                    let child_top_adjoining_floats = child_block_ctx.top_adjoining_floats();
                    // Floats placed while the position of the child's top margin strut was unresolved
                    // also adjoin this block's current strut
                    block_ctx.merge_adjoining_floats(child_top_adjoining_floats);
                }

                output
            } else {
                tree.compute_child_layout(item.node_id, inputs)
            };
            item.oof_candidates = item_layout.oof_candidates.take();
            let final_size = item_layout.size;

            let top_margin_set = item_layout.top_margin.collapse_with_margin(item_margin.top.unwrap_or(0.0));
            let bottom_margin_set = item_layout.bottom_margin.collapse_with_margin(item_margin.bottom.unwrap_or(0.0));

            // Set y_margin_offset (same bfc child)
            if item.is_in_same_bfc
                && (!is_collapsing_with_first_margin_set || !own_margins_collapse_with_children.start)
            {
                y_margin_offset = active_collapsible_margin_set.collapse_with_set(top_margin_set).resolve()
            };

            // Compute clearance (CSS2.2 9.5.2). Clearance is introduced if the hypothetical position of the
            // item's top border edge (the position it would have with normal margin collapsing) is not past
            // the bottom of the relevant floats. When clearance is introduced the item's border edge is
            // placed at `max(float bottom, hypothetical position)`.
            #[cfg(feature = "float_layout")]
            let mut has_clearance = false;
            #[cfg(not(feature = "float_layout"))]
            let has_clearance = false;
            #[cfg(feature = "float_layout")]
            if item.is_in_same_bfc {
                if let Some(threshold) = clear_threshold {
                    // The hypothetical position always includes the item's collapsed top margin set, even
                    // when those margins collapse with the container's own top margin (and are thus applied
                    // outside the container): in that case they still move the container (and hence the item)
                    // relative to the floats.
                    let hypothetical_y =
                        committed_y_offset + active_collapsible_margin_set.collapse_with_set(top_margin_set).resolve();
                    // Clearance is forced (regardless of the hypothetical position) if a relevant float is
                    // adjoining the margin-collapse strut that the item's top margin would collapse into:
                    // if the margins were allowed to collapse they would pull the float down with the item,
                    // so clearance is inserted to separate the two, placing the item just below the float.
                    let forced_clearance = block_ctx.has_adjoining_float(item.clear);
                    if forced_clearance || hypothetical_y < threshold {
                        has_clearance = true;
                        // Clearance stops the item's top margin collapsing with preceding margins. If those
                        // preceding margins collapse with the container's own top margin they are applied
                        // outside the container (moving it down), so the item's cleared position within the
                        // container must be reduced by that amount to keep its absolute position correct.
                        let escaped_margin =
                            if is_collapsing_with_first_margin_set && own_margins_collapse_with_children.start {
                                active_collapsible_margin_set.resolve()
                            } else {
                                0.0
                            };
                        y_margin_offset = threshold - committed_y_offset - escaped_margin;
                    }
                }
            }

            let can_be_collapsed_through = item_layout.margins_can_collapse_through && !has_clearance;
            // The top margin of an item with clearance does not collapse with the container's top margin,
            // so clearance terminates collapsing without contributing the item's own margins.
            #[cfg(feature = "float_layout")]
            if is_collapsing_with_first_margin_set && item_pushed_below_float {
                // The item's top margin "separated from the float" and must not
                // propagate to the parent
                is_collapsing_with_first_margin_set = false;
            }
            if is_collapsing_with_first_margin_set && has_clearance {
                is_collapsing_with_first_margin_set = false;
            } else if is_collapsing_with_first_margin_set {
                if can_be_collapsed_through {
                    first_child_top_margin_set = first_child_top_margin_set
                        .collapse_with_set(top_margin_set)
                        .collapse_with_set(bottom_margin_set);
                } else {
                    first_child_top_margin_set = first_child_top_margin_set.collapse_with_set(top_margin_set);
                    is_collapsing_with_first_margin_set = false;
                }
            }

            if TOP_MARGIN_ONLY {
                if !is_collapsing_with_first_margin_set {
                    #[cfg(feature = "float_layout")]
                    if !can_be_collapsed_through {
                        block_ctx.commit_strut();
                    }
                    break;
                }
                // Until this strut is resolved, a collapsing child does not advance the block offset.
                active_collapsible_margin_set = first_child_top_margin_set;
                continue;
            }

            // Expand auto margins to fill available space
            // Note: Vertical auto-margins for relatively positioned block items simply resolve to 0.
            // See: https://www.w3.org/TR/CSS21/visudet.html#abs-non-replaced-width
            let free_x_space = f32_max(0.0, stretch_width - final_size.width);
            let x_axis_auto_margin_size = {
                let auto_margin_count = item_margin.left.is_none() as u8 + item_margin.right.is_none() as u8;
                if auto_margin_count > 0 { free_x_space / auto_margin_count as f32 } else { 0.0 }
            };
            let resolved_margin = Rect {
                left: item_margin.left.unwrap_or(x_axis_auto_margin_size),
                right: item_margin.right.unwrap_or(x_axis_auto_margin_size),
                top: item_margin.top.unwrap_or(0.0),
                bottom: item_margin.bottom.unwrap_or(0.0),
            };

            // Resolve item inset
            let inset_offset = resolve_relative_offset(item, parent_size, direction, tree);

            item.computed_size = item_layout.size;
            item.can_be_collapsed_through = can_be_collapsed_through;
            item.static_position = if item.is_in_same_bfc {
                let uncleared_y = committed_y_offset + active_collapsible_margin_set.resolve();
                Point {
                    x: match direction {
                        Direction::Ltr => resolved_content_box_inset.left,
                        Direction::Rtl => container_outer_width - resolved_content_box_inset.right - final_size.width,
                    },
                    y: uncleared_y.max(clear_pos),
                }
            } else {
                // TODO: handle inset and margins
                Point {
                    x: match direction {
                        Direction::Ltr => float_avoiding_position.x,
                        Direction::Rtl => float_avoiding_position.x + float_avoiding_width - final_size.width,
                    },
                    y: float_avoiding_position.y,
                }
            };
            let mut location = if item.is_in_same_bfc {
                Point {
                    x: match direction {
                        Direction::Ltr => resolved_content_box_inset.left + inset_offset.x + resolved_margin.left,
                        Direction::Rtl => {
                            container_outer_width
                                - resolved_content_box_inset.right
                                - final_size.width
                                - resolved_margin.right
                                + inset_offset.x
                        }
                    },
                    y: committed_y_offset + y_margin_offset + inset_offset.y,
                }
            } else {
                // When the item avoids floats, its non-auto margins are already accounted for in the
                // slot's border-box position/width (margins may overlap floats), so only the auto
                // portion of the resolved margin is added here.
                #[cfg(feature = "float_layout")]
                let (extra_margin_left, extra_margin_right) = if item_avoids_floats {
                    (
                        resolved_margin.left - item_non_auto_margin.left,
                        resolved_margin.right - item_non_auto_margin.right,
                    )
                } else {
                    (resolved_margin.left, resolved_margin.right)
                };
                #[cfg(not(feature = "float_layout"))]
                let (extra_margin_left, extra_margin_right) = (resolved_margin.left, resolved_margin.right);

                // TODO: handle inset and margins
                Point {
                    x: match direction {
                        Direction::Ltr => float_avoiding_position.x + extra_margin_left + inset_offset.x,
                        Direction::Rtl => {
                            float_avoiding_position.x + float_avoiding_width - final_size.width - extra_margin_right
                                + inset_offset.x
                        }
                    },
                    y: float_avoiding_position.y + inset_offset.y,
                }
            };

            // Floats within the child are positioned relative to the child's border-top, so the
            // child's (margin-collapsed) position, rather than its relative offset, is added.
            #[cfg(feature = "float_layout")]
            if item.is_in_same_bfc {
                block_ctx.add_child_floated_content_height_contribution(
                    location.y - inset_offset.y + child_float_contribution,
                );
            }

            // Apply alignment. `justify-self` aligns the item's margin box within its alignment
            // container and takes precedence over legacy `text-align`, but auto margins (which have
            // already absorbed the free space) take precedence over `justify-self`.
            let has_auto_x_margin = item_margin.left.is_none() || item_margin.right.is_none();
            let item_outer_width = item_layout.size.width + resolved_margin.horizontal_axis_sum();
            if let (Some(justify_self), false) = (non_stretch_justify_self, has_auto_x_margin) {
                // The alignment container is the containing block, except that a BFC-establishing
                // box placed next to a float aligns within the space left over by the float (in
                // which case the slot is already inset by the item's margins).
                #[cfg(feature = "float_layout")]
                let (container_start, free_x_space) = if item_avoids_floats {
                    (float_avoiding_position.x - resolved_margin.left, float_avoiding_width - item_layout.size.width)
                } else {
                    (resolved_content_box_inset.left, container_inner_width - item_outer_width)
                };
                #[cfg(not(feature = "float_layout"))]
                let (container_start, free_x_space) =
                    (resolved_content_box_inset.left, container_inner_width - item_outer_width);

                let keyword = if matches!(justify_self.safety, AlignmentSafety::Safe) && free_x_space < 0.0 {
                    AlignItemsKeyword::Start
                } else {
                    justify_self.keyword
                };
                let align_to_end = match keyword {
                    AlignItemsKeyword::Center => None,
                    AlignItemsKeyword::End | AlignItemsKeyword::FlexEnd | AlignItemsKeyword::SelfEnd => Some(true),
                    _ => Some(false),
                };
                let offset = match align_to_end {
                    None => free_x_space / 2.0,
                    Some(end) if end != direction.is_rtl() => free_x_space,
                    Some(_) => 0.0,
                };
                location.x = container_start + resolved_margin.left + inset_offset.x + offset;
            } else if non_stretch_justify_self.is_none() && item_outer_width < container_inner_width {
                let free_x_space = container_inner_width - item_outer_width;
                match (text_align, direction) {
                    (TextAlign::Auto, _) => {
                        // Do nothing
                    }
                    (TextAlign::LegacyLeft, Direction::Ltr) => {
                        // Do nothing. Left aligned by default.
                    }
                    (TextAlign::LegacyLeft, Direction::Rtl) => location.x -= free_x_space,
                    (TextAlign::LegacyRight, Direction::Ltr) => location.x += free_x_space,
                    (TextAlign::LegacyRight, Direction::Rtl) => {
                        // Do nothing. Right aligned by default.
                    }
                    (TextAlign::LegacyCenter, Direction::Ltr) => location.x += free_x_space / 2.0,
                    (TextAlign::LegacyCenter, Direction::Rtl) => location.x -= free_x_space / 2.0,
                }
            }

            // A block container's first baseline is the first baseline of its first in-flow child
            // that has one. The child's relative offset does not affect it.
            if first_baseline.is_none() {
                let child_baseline =
                    child_first_baseline(item_layout.baselines.first, item_layout.size.height, item.overflow.y);
                first_baseline = child_baseline.map(|baseline| location.y - inset_offset.y + baseline);
            }

            // Used auto margins include float-avoidance offsets, unlike the alignment margins above.
            #[cfg(feature = "float_layout")]
            let resolved_margin = {
                let mut margin = resolved_margin;
                if item_avoids_floats {
                    if item_margin.left.is_none() {
                        margin.left += float_avoiding_position.x - resolved_content_box_inset.left;
                    }
                    if item_margin.right.is_none() {
                        margin.right += container_outer_width
                            - resolved_content_box_inset.right
                            - float_avoiding_position.x
                            - float_avoiding_width;
                    }
                }
                margin
            };

            // Defer `set_unrounded_layout` to the post-loop pass in `compute_inner` so that
            // `align-content` can shift `location.y` before the layout is committed to the tree.
            item.final_layout = Some(Layout {
                order: item.order,
                size: item_layout.size,
                #[cfg(feature = "content_size")]
                scrollable_overflow_rect: item_layout.scrollable_overflow_rect,
                scrollbar_size,
                location,
                padding: item.padding,
                border: item.border,
                margin: resolved_margin,
            });

            #[cfg(feature = "content_size")]
            {
                let contribution_location = Point {
                    x: location.x - resolved_content_box_inset.left + resolved_padding.left,
                    y: location.y - resolved_border.top,
                };
                inflow_overflow_rect = inflow_overflow_rect.union(compute_scrollable_overflow_contribution(
                    contribution_location,
                    final_size,
                    item_layout.scrollable_overflow_rect.rect(),
                    item.border,
                    item.overflow,
                    item.contain,
                    &overflow_container,
                    resolved_margin.map(|value| value.min(0.0)),
                ));
            }

            // Update active_collapsible_margin_set
            if item.can_be_collapsed_through {
                active_collapsible_margin_set = active_collapsible_margin_set
                    .collapse_with_set(top_margin_set)
                    .collapse_with_set(bottom_margin_set);
                y_offset_for_absolute = committed_y_offset + item_layout.size.height + y_margin_offset;
            } else {
                committed_y_offset = location.y - inset_offset.y + item_layout.size.height;
                // A self-collapsing item with clearance is not collapsed through (its margins do not collapse
                // with margins of preceding siblings), but its top and bottom margins still collapse with each
                // other and with the margins of following siblings.
                if has_clearance && item_layout.margins_can_collapse_through {
                    // The element's border edge stays at the cleared position, but its collapsed margin
                    // extends below it: the border edge sits `top margin` inside the collapsed margin, so
                    // following content is offset by `collapsed margin - top margin` from the border edge.
                    committed_y_offset -= top_margin_set.resolve();
                    active_collapsible_margin_set = top_margin_set.collapse_with_set(bottom_margin_set);
                    active_margin_set_has_clearance = true;
                } else {
                    active_collapsible_margin_set = bottom_margin_set;
                    active_margin_set_has_clearance = false;
                }
                y_offset_for_absolute = committed_y_offset + active_collapsible_margin_set.resolve();
                // Committing in-flow content resolves the position of the current margin-collapse strut,
                // so floats placed before this point no longer force clearance
                #[cfg(feature = "float_layout")]
                block_ctx.commit_strut();
            }
        }
    }

    // The margins of a self-collapsing element with clearance do not collapse with the bottom
    // margin of the parent block: they extend the parent's content height instead of escaping it
    let last_child_bottom_margin_set =
        if active_margin_set_has_clearance { CollapsibleMarginSet::ZERO } else { active_collapsible_margin_set };
    let bottom_y_margin_offset = if active_margin_set_has_clearance {
        active_collapsible_margin_set.resolve()
    } else if own_margins_collapse_with_children.end
        || (is_collapsing_with_first_margin_set && own_margins_collapse_with_children.start)
    {
        0.0
    } else {
        last_child_bottom_margin_set.resolve()
    };

    committed_y_offset += resolved_content_box_inset.bottom + bottom_y_margin_offset;
    let content_height = f32_max(0.0, committed_y_offset);
    (inflow_overflow_rect, content_height, first_child_top_margin_set, last_child_bottom_margin_set, first_baseline)
}
