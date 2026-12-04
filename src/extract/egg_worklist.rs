// The `Extractor` of egg's `main` branch (egraphs-good/egg#367, merged 2026-07-19; not part of any
// release up to egg 0.11.0, whose extractor corresponds to `BottomUpExtractor` instead).
//
// It is a FIFO worklist of e-classes, seeded with every e-class. Popping an e-class re-evaluates all
// of its e-nodes and picks the cheapest one whose child e-classes all have a cost (the first one on
// ties, like egg's `make_pass`). If that is the e-class' first cost or strictly improves on it, the
// e-class' parent e-classes are enqueued, unless they are already queued.
//
// Data structures follow the other optimized extractors: dense `u32` class and node indices, and
// borrowed `&ClassId` keys for `costs`.

use rustc_hash::FxHashMap;

use super::common::{node_cost, UniqueQueue};
use super::*;

pub struct EggWorklistExtractor;

impl Extractor for EggWorklistExtractor {
    fn extract(&self, egraph: &EGraph, _roots: &[ClassId]) -> ExtractionResult {
        let classes = egraph.classes();

        // The e-nodes of e-class `i` are `node_indices[node_offsets[i]..node_offsets[i + 1]]`.
        let mut node_indices: Vec<u32> = Vec::with_capacity(egraph.nodes.len());
        let mut node_offsets: Vec<usize> = Vec::with_capacity(classes.len() + 1);
        // Like egg, an e-class has one parent entry per child occurrence in any e-node.
        let mut parents: Vec<Vec<u32>> = vec![Vec::new(); classes.len()];
        for (class_idx, class) in classes.values().enumerate() {
            node_offsets.push(node_indices.len());
            for node_id in &class.nodes {
                let (node_idx, _, node) = egraph.nodes.get_full(node_id).unwrap();
                node_indices.push(node_idx as u32);
                for child in &node.children {
                    let child_class_idx = classes.get_index_of(egraph.nid_to_cid(child)).unwrap();
                    parents[child_class_idx].push(class_idx as u32);
                }
            }
        }
        node_offsets.push(node_indices.len());

        let mut result = ExtractionResult::default();
        let mut costs = FxHashMap::<&ClassId, Cost>::with_capacity_and_hasher(
            classes.len(),
            Default::default(),
        );
        let mut queue = UniqueQueue::<u32>::default();
        queue.extend(0..classes.len() as u32);

        while let Some(class_idx) = queue.pop() {
            let class_idx = class_idx as usize;
            let class_id = classes.get_index(class_idx).unwrap().0;

            let mut best: Option<(Cost, &NodeId)> = None;
            for &node_idx in &node_indices[node_offsets[class_idx]..node_offsets[class_idx + 1]] {
                let (node_id, node) = egraph.nodes.get_index(node_idx as usize).unwrap();
                let mut children_have_costs = true;
                let cost = node_cost(egraph, node, |cid| match costs.get(cid) {
                    Some(&cost) => cost,
                    None => {
                        children_have_costs = false;
                        INFINITY
                    }
                });
                if children_have_costs && best.is_none_or(|(best_cost, _)| cost < best_cost) {
                    best = Some((cost, node_id));
                }
            }

            let Some((cost, node_id)) = best else {
                continue;
            };
            if costs.get(class_id).is_none_or(|&old| cost < old) {
                costs.insert(class_id, cost);
                result.choose(class_id.clone(), node_id.clone());
                queue.extend(parents[class_idx].iter().copied());
            }
        }

        result
    }
}
