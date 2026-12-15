// Calculates the cost where shared nodes are just costed once,
// For example (+ (* x x ) (* x x )) has one mulitplication
// included in the cost.

use rustc_hash::FxHashMap;

use super::common::UniqueQueue;
use super::*;

struct CostSet {
    // It's slightly faster if this is an HashMap rather than an fxHashMap.
    costs: HashMap<ClassIdx, Cost>,
    total: Cost,
    choice: NodeIdx,
}

pub struct FasterGreedyDagExtractor;

impl FasterGreedyDagExtractor {
    fn calculate_cost_set(
        egraph: &EGraph,
        node: NodeIdx,
        costs: &FxHashMap<ClassIdx, CostSet>,
        best_cost: Cost,
    ) -> CostSet {
        let cid = egraph.class_of(node);

        if egraph.is_leaf(node) {
            return CostSet {
                costs: HashMap::from([(cid, egraph.cost(node))]),
                total: egraph.cost(node),
                choice: node,
            };
        }

        // Get unique classes of children.
        let mut childrens_classes = egraph.children(node).to_vec();
        childrens_classes.sort();
        childrens_classes.dedup();

        let first_cost = costs.get(&childrens_classes[0]).unwrap();

        if childrens_classes.contains(&cid)
            || (childrens_classes.len() == 1 && (egraph.cost(node) + first_cost.total > best_cost))
        {
            // Shortcut. Can't be cheaper so return junk.
            return CostSet {
                costs: Default::default(),
                total: INFINITY,
                choice: node,
            };
        }

        // Clone the biggest set and insert the others into it.
        let id_of_biggest = childrens_classes
            .iter()
            .max_by_key(|s| costs.get(s).unwrap().costs.len())
            .unwrap();
        let mut result = costs.get(id_of_biggest).unwrap().costs.clone();
        for child_cid in &childrens_classes {
            if child_cid == id_of_biggest {
                continue;
            }

            let next_cost = &costs.get(child_cid).unwrap().costs;
            for (key, value) in next_cost.iter() {
                result.insert(*key, *value);
            }
        }

        let contains = result.contains_key(&cid);
        result.insert(cid, egraph.cost(node));

        let result_cost = if contains {
            INFINITY
        } else {
            result.values().sum()
        };

        CostSet {
            costs: result,
            total: result_cost,
            choice: node,
        }
    }
}

impl Extractor for FasterGreedyDagExtractor {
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
        let mut costs = FxHashMap::<ClassIdx, CostSet>::with_capacity_and_hasher(
            egraph.num_classes(),
            Default::default(),
        );

        while let Some(node) = analysis_pending.pop() {
            let class = egraph.class_of(node);
            if egraph.children(node).iter().all(|c| costs.contains_key(c)) {
                let lookup = costs.get(&class);
                let mut prev_cost = INFINITY;
                if lookup.is_some() {
                    prev_cost = lookup.unwrap().total;
                }

                let cost_set = Self::calculate_cost_set(egraph, node, &costs, prev_cost);
                if cost_set.total < prev_cost {
                    costs.insert(class, cost_set);
                    analysis_pending.extend(egraph.parents(class).iter().copied());
                }
            }
        }

        for (cid, cost_set) in costs {
            result.choose(cid, cost_set.choice);
        }

        result
    }
}
