use std::iter;

use rustc_hash::FxHashSet;

use super::common::{node_cost, PrioQueue};
use super::*;

pub struct PrioQueueExtractor;

impl Extractor for PrioQueueExtractor {
    fn extract(&self, egraph: &EGraph, _roots: &[ClassIdx]) -> ExtractionResult {
        let mut parents: Vec<Vec<NodeIdx>> = vec![Vec::new(); egraph.num_classes()];
        let mut analysis_pending: PrioQueue<NodeIdx, Cost> = PrioQueue::new();

        // counts how many child classes of this node still require to be constructed
        // (it counts multiple references to the same e-class only once)
        let mut child_counter: Vec<usize> = vec![0; egraph.num_nodes()];

        let mut result = ExtractionResult::default();
        let mut costs: Vec<Option<Cost>> = vec![None; egraph.num_classes()];

        for class in egraph.classes() {
            for &node in egraph.nodes(class) {
                let child_classes: FxHashSet<ClassIdx> =
                    egraph.children(node).iter().copied().collect();

                child_counter[node as usize] = child_classes.len();

                for c in child_classes {
                    parents[c as usize].push(node);
                }

                // start the analysis from leaves
                if egraph.is_leaf(node) {
                    let cost = node_cost(egraph, node, iter::empty());
                    analysis_pending.insert(node, cost);
                }
            }
        }

        while let Some((node, _cost)) = analysis_pending.pop() {
            let class = egraph.class_of(node);
            if costs[class as usize].is_some() {
                continue;
            }

            let child_costs = egraph.children(node).iter();
            let cost = node_cost(
                egraph,
                node,
                child_costs.map(|&c| costs[c as usize].unwrap_or(INFINITY)),
            );
            result.choose(class, node);
            costs[class as usize] = Some(cost);
            for &p in &parents[class as usize] {
                if costs[egraph.class_of(p) as usize].is_some() {
                    continue;
                }

                let ctr = &mut child_counter[p as usize];
                *ctr -= 1;
                if *ctr == 0 {
                    let child_costs = egraph.children(p).iter();
                    let cost = node_cost(
                        egraph,
                        p,
                        child_costs.map(|&c| costs[c as usize].unwrap_or(INFINITY)),
                    );
                    analysis_pending.insert(p, cost);
                }
            }
        }

        result
    }
}
