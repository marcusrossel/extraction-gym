use super::*;
use rustc_hash::FxHashMap;

struct CostSet {
    costs: FxHashMap<ClassIdx, Cost>,
    total: Cost,
    choice: NodeIdx,
}

pub struct GreedyDagExtractor;
impl Extractor for GreedyDagExtractor {
    fn extract(&self, egraph: &EGraph, _roots: &[ClassIdx]) -> ExtractionResult {
        let mut costs = FxHashMap::<ClassIdx, CostSet>::with_capacity_and_hasher(
            egraph.num_classes(),
            Default::default(),
        );

        let mut keep_going = true;

        let mut i = 0;
        while keep_going {
            i += 1;
            println!("iteration {}", i);
            keep_going = false;

            'node_loop: for node in 0..egraph.num_nodes() as NodeIdx {
                let cid = egraph.class_of(node);
                let mut cost_set = CostSet {
                    costs: Default::default(),
                    total: Cost::default(),
                    choice: node,
                };

                // compute the cost set from the children
                for child_cid in egraph.children(node) {
                    if let Some(child_cost_set) = costs.get(child_cid) {
                        // prevent a cycle
                        if child_cost_set.costs.contains_key(&cid) {
                            continue 'node_loop;
                        }
                        cost_set.costs.extend(child_cost_set.costs.clone());
                    } else {
                        continue 'node_loop;
                    }
                }

                // add this node
                cost_set.costs.insert(cid, egraph.cost(node));

                cost_set.total = cost_set.costs.values().sum();

                // if the cost set is better than the current one, update it
                if let Some(old_cost_set) = costs.get(&cid) {
                    if cost_set.total < old_cost_set.total {
                        costs.insert(cid, cost_set);
                        keep_going = true;
                    }
                } else {
                    costs.insert(cid, cost_set);
                    keep_going = true;
                }
            }
        }

        let mut result = ExtractionResult::new(egraph);
        for (cid, cost_set) in costs {
            result.choose(cid, cost_set.choice);
        }
        result
    }
}
