//! Grid Lanes layout: <https://drafts.csswg.org/css-grid-3/>
//!
//! Placeholder stub; the waterfall layout driver lands in the follow-up PR.

use crate::LayoutGridContainer;
use crate::tree::{LayoutInput, LayoutOutput, NodeId};

/// Computes the layout of a CSS Grid Level 3 Grid Lanes container (`display: grid-lanes`).
///
/// Stub implementation returning [`LayoutOutput::HIDDEN`]; the waterfall layout driver lands in
/// the next PR.
pub fn compute_grid_lanes_layout<Tree: LayoutGridContainer>(
    _tree: &mut Tree,
    _node: NodeId,
    _inputs: LayoutInput,
) -> LayoutOutput {
    LayoutOutput::HIDDEN
}
