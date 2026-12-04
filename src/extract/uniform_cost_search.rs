// Uniform cost search with early termination: Phase 1 traverses the e-graph from the root e-classes
// in BFS order, and Phase 2 resolves e-classes cheapest-first, stopping as soon as all root
// e-classes are resolved (instead of resolving every reachable e-class).
//
// It uses the same engineering improvements as the A* extractors (see `optimizations.md`), so that
// comparisons with them are not skewed by implementation:
// - #1.1: Per-extraction state in sparse maps keyed by the `EGraph`'s e-class and e-node
//         indices (`FxHashMap<NodeIdx, u32>` and `FxHashMap<ClassIdx, EqcStatus>`), so that it
//         stays proportional to the explored part of the e-graph.
// - #1.2: Delay-counter `node_delay: FxHashMap<NodeIdx, u32>` (no per-node `FxHashSet` child
//         deduplication; evaluates `node_cost` once when `delay` reaches 0 so non-additive cost
//         functions are supported directly).
// - #1.3: Use `bottom_up_cost` directly from the priority queue payload (leaves skip `node_delay`,
//         and pops do not re-evaluate child costs).
// - #1.4: Bucketed `BTreeMap<Cost, Vec<NodeIdx>>` priority queue (replaces `BinaryHeap`).

use std::collections::VecDeque;
use std::{iter, mem};

use rustc_hash::{FxHashMap, FxHashSet};

use super::common::{node_cost, BucketQueue, EqcStatus};
use super::*;

pub struct UniformCostSearchExtractor;

impl Extractor for UniformCostSearchExtractor {
    fn extract(&self, egraph: &EGraph, roots: &[ClassIdx]) -> ExtractionResult {
        let mut eqc_state: FxHashMap<ClassIdx, EqcStatus> = Default::default();
        let mut node_delay: FxHashMap<NodeIdx, u32> = Default::default();
        let mut analysis_pending: BucketQueue<NodeIdx> = BucketQueue::new();
        let mut queue: VecDeque<ClassIdx> = VecDeque::new();

        let mut root_set: FxHashSet<ClassIdx> = Default::default();
        let single_root = if roots.len() == 1 {
            let root = roots[0];
            eqc_state.insert(root, EqcStatus::Parents(Vec::new()));
            queue.push_back(root);
            Some(root)
        } else {
            for &root in roots {
                if root_set.insert(root) {
                    eqc_state.insert(root, EqcStatus::Parents(Vec::new()));
                    queue.push_back(root);
                }
            }
            None
        };

        while let Some(class) = queue.pop_front() {
            for &node in egraph.nodes(class) {
                if egraph.is_leaf(node) {
                    analysis_pending.push(node_cost(egraph, node, iter::empty()), node);
                } else {
                    let children = egraph.children(node);
                    for &child in children {
                        match eqc_state.get_mut(&child) {
                            Some(EqcStatus::Parents(parents)) => parents.push(node),
                            Some(EqcStatus::Resolved(_)) => unreachable!(),
                            None => {
                                eqc_state.insert(child, EqcStatus::Parents(vec![node]));
                                queue.push_back(child);
                            }
                        }
                    }
                    node_delay.insert(node, children.len() as u32);
                }
            }
        }

        let mut result = ExtractionResult::default();
        while let Some((node, resolved_cost)) = analysis_pending.pop_with_cost() {
            let class = egraph.class_of(node);
            let status = eqc_state.get_mut(&class).unwrap();
            if matches!(status, EqcStatus::Resolved(_)) {
                continue;
            }
            let prev = mem::replace(status, EqcStatus::Resolved(resolved_cost));
            result.choose(class, node);
            match single_root {
                Some(target) => {
                    if class == target {
                        break;
                    }
                }
                None => {
                    if root_set.remove(&class) && root_set.is_empty() {
                        break;
                    }
                }
            }
            if let EqcStatus::Parents(parents) = prev {
                for parent in parents {
                    let delay = node_delay.get_mut(&parent).unwrap();
                    *delay -= 1;
                    if *delay == 0 {
                        if matches!(eqc_state[&egraph.class_of(parent)], EqcStatus::Resolved(_)) {
                            continue;
                        }
                        let child_costs = egraph.children(parent).iter();
                        let cost = node_cost(
                            egraph,
                            parent,
                            child_costs.map(|child| eqc_state[child].resolved_cost()),
                        );
                        analysis_pending.push(cost, parent);
                    }
                }
            }
        }

        result
    }
}
