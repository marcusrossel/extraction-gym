// Uniform cost search with early termination, as in `uniform_cost_search.rs`, except that it does
// not collect the parents of each reached e-class during the search. When an e-class is resolved,
// it walks the e-graph's parent list of that e-class instead, and skips the e-nodes it has not
// visited (those without a delay counter). It shares all other engineering with
// `uniform_cost_search.rs`.

use std::collections::VecDeque;
use std::iter;

use super::common::{node_cost, BucketQueue};
use super::*;

#[derive(Clone, Copy)]
enum EqcState {
    Unreached,
    Reached,
    Resolved(Cost),
}

impl EqcState {
    #[inline]
    fn cost(self) -> Cost {
        match self {
            EqcState::Resolved(cost) => cost,
            _ => panic!("Accessed the cost of an unresolved e-class."),
        }
    }
}

pub struct UniformCostSearchExtractor;

impl Extractor for UniformCostSearchExtractor {
    fn extract(&self, egraph: &EGraph, roots: &[ClassIdx]) -> ExtractionResult {
        // Indexed by `ClassIdx`.
        let mut eqc_state: Vec<EqcState> = vec![EqcState::Unreached; egraph.num_classes()];
        // Indexed by `NodeIdx`. For each visited branch e-node, the number of child occurrences
        // whose e-class is not resolved yet; 0 for e-nodes which were not visited or are no longer
        // waiting. The e-graph lists an e-node as a parent once per child occurrence, so resolving
        // a child e-class decrements the delay once for each time that e-class was counted.
        let mut node_delay: Vec<u32> = vec![0; egraph.num_nodes()];
        let mut analysis_pending: BucketQueue<NodeIdx> = BucketQueue::new();
        let mut queue: VecDeque<ClassIdx> = VecDeque::new();

        // With multiple roots, which e-classes are roots (indexed by `ClassIdx`), and how many of
        // them are not resolved yet.
        let mut is_root: Vec<bool> = Vec::new();
        let mut unresolved_roots = 0usize;
        let single_root = if roots.len() == 1 {
            let root = roots[0];
            eqc_state[root as usize] = EqcState::Reached;
            queue.push_back(root);
            Some(root)
        } else {
            is_root = vec![false; egraph.num_classes()];
            for &root in roots {
                if !is_root[root as usize] {
                    is_root[root as usize] = true;
                    eqc_state[root as usize] = EqcState::Reached;
                    queue.push_back(root);
                    unresolved_roots += 1;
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
                        match eqc_state[child as usize] {
                            EqcState::Reached => {}
                            EqcState::Resolved(_) => unreachable!(),
                            EqcState::Unreached => {
                                eqc_state[child as usize] = EqcState::Reached;
                                queue.push_back(child);
                            }
                        }
                    }
                    node_delay[node as usize] = children.len() as u32;
                }
            }
        }

        let mut result = ExtractionResult::new(egraph);
        while let Some((node, resolved_cost)) = analysis_pending.pop_with_cost() {
            let class = egraph.class_of(node);
            let state = &mut eqc_state[class as usize];
            if let EqcState::Resolved(_) = state {
                continue;
            }
            *state = EqcState::Resolved(resolved_cost);
            result.choose(class, node);
            match single_root {
                Some(target) => {
                    if class == target {
                        break;
                    }
                }
                None => {
                    if is_root[class as usize] {
                        unresolved_roots -= 1;
                        if unresolved_roots == 0 {
                            break;
                        }
                    }
                }
            }
            for &parent in egraph.parents(class) {
                // Parents which were not visited have no delay counter.
                let delay = &mut node_delay[parent as usize];
                if *delay == 0 {
                    continue;
                }
                *delay -= 1;
                if *delay == 0 {
                    if let EqcState::Resolved(_) = eqc_state[egraph.class_of(parent) as usize] {
                        continue;
                    }
                    let child_costs = egraph.children(parent).iter();
                    let cost = node_cost(
                        egraph,
                        parent,
                        child_costs.map(|&child| eqc_state[child as usize].cost()),
                    );
                    analysis_pending.push(cost, parent);
                }
            }
        }

        result
    }
}
