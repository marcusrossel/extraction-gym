// Uniform cost search with early termination: Phase 1 traverses the e-graph from the root e-classes
// in BFS order, and Phase 2 resolves e-classes cheapest-first, stopping as soon as all root
// e-classes are resolved (instead of resolving every reachable e-class).
//
// It uses the same engineering improvements as the optimized A* extractors (see
// `a_star_optimizations.md`), so that comparisons with them are not skewed by implementation:
// - #2.1: Delay-counter `node_delay: FxHashMap<u32, u32>` (no per-node `FxHashSet` child
//         deduplication; evaluates `node_cost` once when `delay` reaches 0 so non-additive cost
//         functions are supported directly).
// - #2.2: Use `bottom_up_cost` directly from the priority queue payload (leaves skip `node_delay`,
//         and pops do not re-evaluate child costs).
// - #3.1: Dense `u32` `IndexMap` node indices (`get_full` / `get_index`) with sparse
//         `FxHashMap<u32, u32>` and `FxHashMap<&ClassId, EqcStatus>` (avoids repeated
//         `egraph.nodes` SipHash lookups and `ClassId`/`NodeId` clones).
// - #4.4: Bucketed `BTreeMap<Cost, Vec<u32>>` priority queue (replaces `BinaryHeap` + `PrioQueue`).

use std::collections::VecDeque;
use std::mem;

use rustc_hash::{FxHashMap, FxHashSet};

use super::common::{node_cost, BucketQueue, EqcStatus};
use super::*;

pub struct UniformCostSearchOptimizedExtractor;

impl Extractor for UniformCostSearchOptimizedExtractor {
    fn extract(&self, egraph: &EGraph, roots: &[ClassId]) -> ExtractionResult {
        let mut eqc_state: FxHashMap<&ClassId, EqcStatus> = Default::default();
        let mut node_delay: FxHashMap<u32, u32> = Default::default();
        let mut analysis_pending: BucketQueue<u32> = BucketQueue::new();
        let mut queue: VecDeque<&ClassId> = VecDeque::new();

        let mut root_set: FxHashSet<&ClassId> = Default::default();
        let single_root = if roots.len() == 1 {
            let root = &roots[0];
            eqc_state.insert(root, EqcStatus::Parents(Vec::new()));
            queue.push_back(root);
            Some(root)
        } else {
            for root in roots {
                if root_set.insert(root) {
                    eqc_state.insert(root, EqcStatus::Parents(Vec::new()));
                    queue.push_back(root);
                }
            }
            None
        };

        while let Some(cid) = queue.pop_front() {
            for node_id in &egraph.classes()[cid].nodes {
                let (idx, _, node) = egraph.nodes.get_full(node_id).unwrap();
                let node_idx = idx as u32;
                if node.children.is_empty() {
                    analysis_pending.push(node_cost(egraph, node, |_| unreachable!()), node_idx);
                } else {
                    for child in &node.children {
                        let c = egraph.nid_to_cid(child);
                        match eqc_state.get_mut(c) {
                            Some(EqcStatus::Parents(parents)) => parents.push(node_idx),
                            Some(EqcStatus::Resolved(_)) => unreachable!(),
                            None => {
                                eqc_state.insert(c, EqcStatus::Parents(vec![node_idx]));
                                queue.push_back(c);
                            }
                        }
                    }
                    node_delay.insert(node_idx, node.children.len() as u32);
                }
            }
        }

        let mut result = ExtractionResult::default();
        while let Some((node_idx, resolved_cost)) = analysis_pending.pop_with_cost() {
            let (nid, node) = egraph.nodes.get_index(node_idx as usize).unwrap();
            let class_id = &node.eclass;
            let status = eqc_state.get_mut(class_id).unwrap();
            if matches!(status, EqcStatus::Resolved(_)) {
                continue;
            }
            let prev = mem::replace(status, EqcStatus::Resolved(resolved_cost));
            result.choose(class_id.clone(), nid.clone());
            match single_root {
                Some(target) => {
                    if class_id == target {
                        break;
                    }
                }
                None => {
                    if root_set.remove(class_id) && root_set.is_empty() {
                        break;
                    }
                }
            }
            if let EqcStatus::Parents(parents) = prev {
                for parent in parents {
                    let delay = node_delay.get_mut(&parent).unwrap();
                    *delay -= 1;
                    if *delay == 0 {
                        let (_, parent_node) = egraph.nodes.get_index(parent as usize).unwrap();
                        if matches!(eqc_state[&parent_node.eclass], EqcStatus::Resolved(_)) {
                            continue;
                        }
                        let cost =
                            node_cost(egraph, parent_node, |cid| eqc_state[cid].resolved_cost());
                        analysis_pending.push(cost, parent);
                    }
                }
            }
        }

        result
    }
}
