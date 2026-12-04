// Uniform cost search with early termination, as in `uniform_cost_search.rs`, except that it does
// not collect the parents of each reached e-class during the search. When an e-class is resolved,
// it walks the e-graph's parent list of that e-class instead, and skips the e-nodes it has not
// visited (those without a delay counter). It shares all other engineering with
// `uniform_cost_search.rs`.

use std::collections::VecDeque;
use std::iter;

use rustc_hash::{FxHashMap, FxHashSet};

use super::common::{node_cost, BucketQueue};
use super::*;

pub struct UniformCostSearchNoParentsExtractor;

impl Extractor for UniformCostSearchNoParentsExtractor {
    fn extract(&self, egraph: &EGraph, roots: &[ClassIdx]) -> ExtractionResult {
        // For each reached e-class, its cost once it is resolved.
        let mut eqc_cost: FxHashMap<ClassIdx, Option<Cost>> = Default::default();
        // For each visited branch e-node, the number of child occurrences whose e-class is not
        // resolved yet. The e-graph lists an e-node as a parent once per child occurrence, so
        // resolving a child e-class decrements the delay once for each time that e-class was
        // counted.
        let mut node_delay: FxHashMap<NodeIdx, u32> = Default::default();
        let mut analysis_pending: BucketQueue<NodeIdx> = BucketQueue::new();
        let mut queue: VecDeque<ClassIdx> = VecDeque::new();

        let mut root_set: FxHashSet<ClassIdx> = Default::default();
        let single_root = if roots.len() == 1 {
            let root = roots[0];
            eqc_cost.insert(root, None);
            queue.push_back(root);
            Some(root)
        } else {
            for &root in roots {
                if root_set.insert(root) {
                    eqc_cost.insert(root, None);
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
                        match eqc_cost.get(&child) {
                            Some(None) => {}
                            Some(Some(_)) => unreachable!(),
                            None => {
                                eqc_cost.insert(child, None);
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
            let cost = eqc_cost.get_mut(&class).unwrap();
            if cost.is_some() {
                continue;
            }
            *cost = Some(resolved_cost);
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
            for &parent in egraph.parents(class) {
                // Parents which were not visited have no delay counter.
                let Some(delay) = node_delay.get_mut(&parent) else {
                    continue;
                };
                *delay -= 1;
                if *delay == 0 {
                    if eqc_cost[&egraph.class_of(parent)].is_some() {
                        continue;
                    }
                    let child_costs = egraph.children(parent).iter();
                    let cost = node_cost(
                        egraph,
                        parent,
                        child_costs.map(|child| eqc_cost[child].unwrap()),
                    );
                    analysis_pending.push(cost, parent);
                }
            }
        }

        result
    }
}
