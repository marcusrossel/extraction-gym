// `egg-worklist` (see `egg_worklist.rs`), restricted to the e-classes reachable from the roots.
// `egg-worklist` is the `Extractor` of egg's `main` branch (egraphs-good/egg#367, merged
// 2026-07-19; not part of any release up to egg 0.11.0, whose extractor corresponds to
// `BottomUpExtractor` instead).
//
// It runs in two phases, like `a_star_two_phase.rs`. The top-down phase finds the e-classes
// reachable from the roots, by a depth-first search over the children of all of their e-nodes.
// The bottom-up phase is egg's algorithm, restricted to those e-classes: a FIFO worklist of
// e-classes, seeded with every reached e-class in e-class order. Popping an e-class re-evaluates
// all of its e-nodes and picks the cheapest one whose child e-classes all have a cost (the first
// one on ties, like egg's `make_pass`). If that is the e-class' first cost or strictly improves on
// it, the e-class' parent e-classes are enqueued, unless they are already queued or were not
// reached. Every child of an e-node in a reached e-class is reached too, so the restriction does
// not change the cost of any reached e-class.
//
// Apart from the restriction to reached e-classes, the algorithm is egg's: given the same order of
// e-classes and parents, it queues the same e-classes in the same order and picks the same e-nodes.
// That order does differ, though. egg seeds the queue with every e-class in `egraph.classes()`
// order (hash-map order) and lists parents in the order of the e-graph's history of additions and
// merges, while here both follow the order of e-classes in the input file. Order never changes the
// costs, but it can change which of several equally cheap e-nodes is chosen, and how often an
// e-class is re-evaluated.
//
// The implementation is cheaper than egg's `find_costs`, for these reasons:
// - Costs, choices and the "already queued" flags are arrays indexed by e-class. egg keeps them in
//   FxHash maps and an FxHash set keyed by e-class `Id` (`costs`, `in_queue`), as its e-class ids
//   are not dense.
// - There are no union-find lookups, as the gym's `EGraph` only contains canonical e-classes. egg
//   calls `egraph.find` for every popped e-class, for every child of every evaluated e-node (both
//   to check that it has a cost and to read the cost), and for every parent entry.
// - Parent lists are exact: one entry per child occurrence. egg's are never cleaned up, so after
//   e-classes are merged they also contain stale and duplicate entries, each of which costs a
//   `find` before it is skipped as already queued.
// - E-node costs are fixed and additive (`common::node_cost`), so evaluating an e-node is an array
//   read per child and a sum, rather than a call to a generic `CostFunction`.
// See also `optimizations.md`.
//
// The chosen e-nodes are kept directly in the `ExtractionResult`, which is an array indexed by
// e-class.

use std::collections::VecDeque;
use std::mem;

use super::common::node_cost;
use super::*;

pub struct EggWorklistReachExtractor;

impl Extractor for EggWorklistReachExtractor {
    fn extract(&self, egraph: &EGraph, roots: &[ClassIdx]) -> ExtractionResult {
        let num_classes = egraph.num_classes();

        // Top-down phase.
        let mut reached: Vec<bool> = vec![false; num_classes];
        let mut todo: Vec<ClassIdx> = Vec::new();
        for &root in roots {
            if !mem::replace(&mut reached[root as usize], true) {
                todo.push(root);
            }
        }
        while let Some(class) = todo.pop() {
            for &node in egraph.nodes(class) {
                for &child in egraph.children(node) {
                    if !mem::replace(&mut reached[child as usize], true) {
                        todo.push(child);
                    }
                }
            }
        }

        // Bottom-up phase.

        // An e-class has a chosen e-node in `result` exactly when `costs` has its cost.
        let mut costs: Vec<Option<Cost>> = vec![None; num_classes];
        let mut result = ExtractionResult::new(egraph);
        // Only reached e-classes are ever queued, so `queued` is only meaningful for those.
        let mut queue: VecDeque<ClassIdx> =
            egraph.classes().filter(|&c| reached[c as usize]).collect();
        let mut queued: Vec<bool> = vec![true; num_classes];

        while let Some(class) = queue.pop_front() {
            queued[class as usize] = false;

            let mut best: Option<(Cost, NodeIdx)> = None;
            for &node in egraph.nodes(class) {
                let children = egraph.children(node);
                if !children.iter().all(|&c| costs[c as usize].is_some()) {
                    continue;
                }
                let cost = node_cost(
                    egraph,
                    node,
                    children.iter().map(|&c| costs[c as usize].unwrap()),
                );
                if best.is_none_or(|(best_cost, _)| cost < best_cost) {
                    best = Some((cost, node));
                }
            }

            let Some((cost, node)) = best else {
                continue;
            };
            if costs[class as usize].is_none_or(|old| cost < old) {
                costs[class as usize] = Some(cost);
                result.choose(class, node);
                // Like egg, a parent e-class is listed once per child occurrence. Its duplicates
                // are skipped as already queued. (Deduplicating the parent e-classes up front was
                // about 10% slower overall.) Parent e-classes which were not reached are skipped.
                for &parent in egraph.parents(class) {
                    let parent_class = egraph.class_of(parent);
                    if reached[parent_class as usize]
                        && !mem::replace(&mut queued[parent_class as usize], true)
                    {
                        queue.push_back(parent_class);
                    }
                }
            }
        }

        result
    }
}
