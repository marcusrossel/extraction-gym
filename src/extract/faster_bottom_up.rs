use super::common::{node_cost, UniqueQueue};
use super::*;

/// A faster bottom up extractor inspired by the faster-greedy-dag extractor.
/// It should return an extraction result with the same cost as the bottom-up extractor.
///
/// Bottom-up extraction works by iteratively computing the current best cost of each
/// node in the e-graph based on the current best costs of its children.
/// Extraction terminates when our estimates of the best cost for each node
/// reach a fixed point.
/// The baseline bottom-up implementation visits every node during each iteration
/// of the fixed point.
/// This algorithm instead only visits the nodes whose current cost estimate may change:
/// it does this by tracking parent-child relationships and storing relevant nodes
/// in a work list (UniqueQueue).
pub struct FasterBottomUpExtractor;

impl Extractor for FasterBottomUpExtractor {
    fn extract(&self, egraph: &EGraph, _roots: &[ClassIdx]) -> ExtractionResult {
        let mut analysis_pending = UniqueQueue::default();

        for class in egraph.classes() {
            for &node in egraph.nodes(class) {
                // start the analysis from leaves
                if egraph.is_leaf(node) {
                    analysis_pending.insert(node);
                }
            }
        }

        let mut result = ExtractionResult::new(egraph);
        let mut costs: Vec<Cost> = vec![INFINITY; egraph.num_classes()];

        while let Some(node) = analysis_pending.pop() {
            let class = egraph.class_of(node);
            let prev_cost = costs[class as usize];
            let child_costs = egraph.children(node).iter().map(|&c| costs[c as usize]);
            let cost = node_cost(egraph, node, child_costs);
            if cost < prev_cost {
                result.choose(class, node);
                costs[class as usize] = cost;
                analysis_pending.extend(egraph.parents(class).iter().copied());
            }
        }

        result
    }
}
