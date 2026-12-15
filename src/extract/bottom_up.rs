use super::common::node_cost;
use super::*;

pub struct BottomUpExtractor;
impl Extractor for BottomUpExtractor {
    fn extract(&self, egraph: &EGraph, _roots: &[ClassIdx]) -> ExtractionResult {
        let mut result = ExtractionResult::new(egraph);
        let mut costs: Vec<Cost> = vec![INFINITY; egraph.num_classes()];
        let mut did_something = false;

        loop {
            for class in egraph.classes() {
                for &node in egraph.nodes(class) {
                    let child_costs = egraph.children(node).iter().map(|&c| costs[c as usize]);
                    let cost = node_cost(egraph, node, child_costs);
                    if cost < costs[class as usize] {
                        result.choose(class, node);
                        costs[class as usize] = cost;
                        did_something = true;
                    }
                }
            }

            if did_something {
                did_something = false;
            } else {
                break;
            }
        }

        result
    }
}
