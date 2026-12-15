// Dijkstra-style extraction over the whole e-graph: starting from every leaf, it resolves every
// e-class once, cheapest first, regardless of the roots. Unlike UCS, it neither restricts itself to
// the e-classes reachable from the roots nor stops once they are resolved.
//
// It uses the same engineering as the A* and UCS extractors (see `optimizations.md`): delay counters
// per child occurrence (#1.2), the cost carried in the queue entry (#1.3), and the bucket queue
// (#1.4). As it touches the whole e-graph anyway, its state is kept in arrays rather than hash maps
// (unlike #3.1), and it uses the e-graph's parent lists rather than collecting its own, like
// `egg-worklist`.

use std::iter;

use super::common::{node_cost, BucketQueue};
use super::*;

pub struct PrioQueueExtractor;

impl Extractor for PrioQueueExtractor {
    fn extract(&self, egraph: &EGraph, _roots: &[ClassIdx]) -> ExtractionResult {
        // For each e-node, the number of child occurrences whose e-class is not resolved yet. The
        // e-graph lists an e-node as a parent once per child occurrence, so resolving a child
        // e-class decrements the delay once for each time that e-class was counted.
        let mut delay: Vec<u32> = vec![0; egraph.num_nodes()];
        let mut queue: BucketQueue<NodeIdx> = BucketQueue::new();
        for class in egraph.classes() {
            for &node in egraph.nodes(class) {
                let num_children = egraph.children(node).len();
                delay[node as usize] = num_children as u32;
                // start the analysis from leaves
                if num_children == 0 {
                    queue.push(node_cost(egraph, node, iter::empty()), node);
                }
            }
        }

        let mut result = ExtractionResult::new(egraph);
        let mut costs: Vec<Option<Cost>> = vec![None; egraph.num_classes()];

        // The queue is ordered by bottom-up cost, so an e-node's priority is its cost.
        while let Some((node, cost)) = queue.pop_with_cost() {
            let class = egraph.class_of(node);
            if costs[class as usize].is_some() {
                continue;
            }

            result.choose(class, node);
            costs[class as usize] = Some(cost);
            for &parent in egraph.parents(class) {
                // A parent whose e-class is already resolved cannot become its minimal e-node.
                if costs[egraph.class_of(parent) as usize].is_some() {
                    continue;
                }

                let delay = &mut delay[parent as usize];
                *delay -= 1;
                if *delay == 0 {
                    let child_costs = egraph.children(parent).iter();
                    let cost = node_cost(
                        egraph,
                        parent,
                        child_costs.map(|&c| costs[c as usize].unwrap()),
                    );
                    queue.push(cost, parent);
                }
            }
        }

        result
    }
}
