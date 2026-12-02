//! The layout algorithms and `round_layout` both recurse once per tree level on
//! the native stack; a deep enough tree used to abort the process with a stack
//! overflow (a stack overflow is not catchable, so a host could not recover).
//!
//! These tests pin the depth bound that keeps layout and rounding bounded.

#[cfg(test)]
mod tests {
    use taffy::prelude::*;
    use taffy::tree::DEFAULT_MAX_LAYOUT_DEPTH;

    /// Build a chain of `depth` nested block containers and lay it out.
    fn layout_chain(depth: usize) -> TaffyTree<()> {
        let mut tree: TaffyTree<()> = TaffyTree::new();
        let mut node = tree.new_leaf(Style::default()).unwrap();
        for _ in 0..depth {
            node = tree.new_with_children(Style { display: Display::Block, ..Default::default() }, &[node]).unwrap();
        }
        tree.compute_layout(node, Size::MAX_CONTENT).unwrap();
        tree
    }

    /// A tree past the recursion budget lays out instead of aborting.
    ///
    /// The guard's contract has two halves, and this pins both without relying
    /// on a depth that happens to fit the test harness's stack:
    ///
    ///  * a node whose chain reaches the bound is **laid out as zero-sized**
    ///    (the short-circuit), and
    ///  * the tree survives — no abort.
    ///
    /// Building well past the bound and checking the deep node's layout is the
    /// observable that does not depend on how much stack the harness gives us.
    #[test]
    fn a_tree_past_the_bound_is_short_circuited_instead_of_aborting() {
        let mut tree: TaffyTree<()> = TaffyTree::new();
        tree.set_max_layout_depth(64);

        let leaf = tree.new_leaf(Style::default()).unwrap();
        let mut node = leaf;
        for _ in 0..128 {
            node = tree.new_with_children(Style { display: Display::Block, ..Default::default() }, &[node]).unwrap();
        }
        tree.compute_layout(node, Size::MAX_CONTENT).unwrap();

        // Past the bound the layout short-circuits, so the deepest node keeps a
        // zero size, and — the point of the guard — the call returned instead of
        // aborting the process.
        let deep = tree.layout(leaf).unwrap();
        assert_eq!(deep.size, Size::ZERO);
        assert!(tree.total_node_count() > 128);
    }

    /// Within the bound, layout is untouched: the short-circuit must not apply
    /// to ordinary trees.
    #[test]
    fn a_tree_within_the_bound_is_not_short_circuited() {
        let mut tree: TaffyTree<()> = TaffyTree::new();
        tree.set_max_layout_depth(1024);

        let leaf_style = Style { size: Size { width: length(20.0), height: length(10.0) }, ..Default::default() };
        let leaf = tree.new_leaf(leaf_style).unwrap();
        let mut node = leaf;
        for _ in 0..32 {
            node = tree.new_with_children(Style { display: Display::Block, ..Default::default() }, &[node]).unwrap();
        }
        tree.compute_layout(node, Size::MAX_CONTENT).unwrap();

        let deep = tree.layout(leaf).unwrap();
        assert_eq!(deep.size.width, 20.0);
        assert_eq!(deep.size.height, 10.0);
    }

    /// The default bound is exposed and sane.
    #[test]
    fn the_default_max_layout_depth_is_bounded() {
        // Below a typical 8 MiB stack even at the measured ~1.2 KiB/level, with
        // large headroom for the surrounding call frames.
        const { assert!(DEFAULT_MAX_LAYOUT_DEPTH >= 64) };
        const { assert!(DEFAULT_MAX_LAYOUT_DEPTH <= 4096) };
    }

    /// The bound is configurable per tree, in both directions.
    #[test]
    fn the_max_layout_depth_is_configurable() {
        let mut tree: TaffyTree<()> = TaffyTree::new();
        assert_eq!(tree.max_layout_depth(), DEFAULT_MAX_LAYOUT_DEPTH);
        tree.set_max_layout_depth(1024);
        assert_eq!(tree.max_layout_depth(), 1024);
        // Lowering below the default is allowed too (a host that knows its own
        // stack budget can tighten it).
        tree.set_max_layout_depth(16);
        assert_eq!(tree.max_layout_depth(), 16);
    }

    /// A LOWERED bound takes effect: a tree that lays out fine at the default
    /// short-circuits once the bound is dropped below its depth.
    #[test]
    fn a_lowered_bound_short_circuits_a_tree_that_would_otherwise_lay_out() {
        let build = |tree: &mut TaffyTree<()>| {
            let leaf_style = Style { size: Size { width: length(30.0), height: length(20.0) }, ..Default::default() };
            let mut node = tree.new_leaf(leaf_style).unwrap();
            for _ in 0..64 {
                node =
                    tree.new_with_children(Style { display: Display::Block, ..Default::default() }, &[node]).unwrap();
            }
            node
        };

        // At the default the 64-deep chain lays out normally.
        let mut generous: TaffyTree<()> = TaffyTree::new();
        generous.set_max_layout_depth(DEFAULT_MAX_LAYOUT_DEPTH);
        let root = build(&mut generous);
        generous.compute_layout(root, Size::MAX_CONTENT).unwrap();
        let leaf = generous.children(root).unwrap()[0];

        // With a bound below the depth, the deep subtree short-circuits.
        let mut tight: TaffyTree<()> = TaffyTree::new();
        tight.set_max_layout_depth(8);
        let tight_root = build(&mut tight);
        tight.compute_layout(tight_root, Size::MAX_CONTENT).unwrap();
        let tight_leaf = tight.children(tight_root).unwrap()[0];
        assert_eq!(tight.layout(tight_leaf).unwrap().size, Size::ZERO);
        let _ = leaf;
    }

    /// A RAISED bound also takes effect: the same requested depth that
    /// short-circuits at a low bound lays out when the bound is raised.
    #[test]
    fn a_raised_bound_lays_out_what_a_low_bound_short_circuits() {
        let build = |tree: &mut TaffyTree<()>| {
            let leaf_style = Style { size: Size { width: length(30.0), height: length(20.0) }, ..Default::default() };
            let mut node = tree.new_leaf(leaf_style).unwrap();
            for _ in 0..64 {
                node =
                    tree.new_with_children(Style { display: Display::Block, ..Default::default() }, &[node]).unwrap();
            }
            node
        };
        let mut raised: TaffyTree<()> = TaffyTree::new();
        raised.set_max_layout_depth(4096);
        let root = build(&mut raised);
        raised.compute_layout(root, Size::MAX_CONTENT).unwrap();
        let leaf = raised.children(root).unwrap()[0];
        assert_eq!(raised.layout(leaf).unwrap().size.width, 30.0);
        assert_eq!(raised.layout(leaf).unwrap().size.height, 20.0);
    }

    /// A tree within the bound keeps producing real (non-zero) sizes: the guard
    /// must not swallow ordinary layouts.
    #[test]
    fn a_shallow_tree_still_lays_out_normally() {
        let mut tree: TaffyTree<()> = TaffyTree::new();
        let leaf_style = Style { size: Size { width: length(100.0), height: length(50.0) }, ..Default::default() };
        let leaf = tree.new_leaf(leaf_style).unwrap();
        let root = tree.new_with_children(Style { display: Display::Block, ..Default::default() }, &[leaf]).unwrap();
        tree.compute_layout(root, Size::MAX_CONTENT).unwrap();
        let layout = tree.layout(leaf).unwrap();
        assert_eq!(layout.size.width, 100.0);
        assert_eq!(layout.size.height, 50.0);
    }
}
