// The `Extractor` of egg's `main` branch (egraphs-good/egg#367, merged 2026-07-19; not part of any
// release up to egg 0.11.0, whose extractor corresponds to `BottomUpExtractor` instead).
//
// It is a FIFO worklist of e-classes, seeded with every e-class. Popping an e-class re-evaluates
// all of its e-nodes and picks the cheapest one whose child e-classes all have a cost (the first
// one on ties, like egg's `make_pass`). If that is the e-class' first cost or strictly improves on
// it, the e-class' parent e-classes are enqueued, unless they are already queued.
//
// The implementation differs from egg's only in engineering (see `optimizations.md`): it queues
// the same e-classes in the same order and picks the same e-nodes.
// - E-classes and e-nodes are referred to by dense `u32` indices, computed once up front. Each
//   e-node's child e-classes are stored as class indices, so re-evaluating an e-node does no
//   hashing. This also matches egg more closely: egg's e-nodes refer to their child e-classes by
//   id, whereas the serialized format refers to child e-nodes, which have to be mapped to their
//   e-class.
// - Costs, choices and the worklist's "already queued" flags are arrays indexed by e-class.
//   `ExtractionResult.choices` is filled once at the end, not on every improvement.
// - Each parent e-class is listed once per child e-class, even if several of its e-nodes refer to
//   the child, or one e-node refers to it several times. The duplicates would only ever be
//   skipped as already queued, so this does not change the order in which e-classes are queued.
//
// Arrays the size of the e-graph are fine here, unlike in the A* and UCS extractors (see #3.1b in
// `optimizations.md`): the worklist is seeded with every e-class, so the whole e-graph is touched
// anyway.

use std::collections::VecDeque;
use std::mem;

use super::common::node_cost_from;
use super::*;

pub struct EggWorklistExtractor;

impl Extractor for EggWorklistExtractor {
    fn extract(&self, egraph: &EGraph, _roots: &[ClassId]) -> ExtractionResult {
        let classes = egraph.classes();
        let num_classes = classes.len();
        let num_nodes = egraph.nodes.len();

        // The e-nodes of e-class `i` are `node_indices[node_offsets[i]..node_offsets[i + 1]]`, and
        // `node_class` maps an e-node's index to its e-class' index.
        let mut node_indices: Vec<u32> = Vec::with_capacity(num_nodes);
        let mut node_offsets: Vec<usize> = Vec::with_capacity(num_classes + 1);
        let mut node_class: Vec<u32> = vec![0; num_nodes];
        for (class_idx, class) in classes.values().enumerate() {
            node_offsets.push(node_indices.len());
            for node_id in &class.nodes {
                let node_idx = egraph.nodes.get_index_of(node_id).unwrap();
                node_indices.push(node_idx as u32);
                node_class[node_idx] = class_idx as u32;
            }
        }
        node_offsets.push(node_indices.len());

        // The child e-classes of the e-node `node_indices[j]` are
        // `child_classes[child_offsets[j]..child_offsets[j + 1]]`, in child order.
        let mut child_classes: Vec<u32> = Vec::new();
        let mut child_offsets: Vec<usize> = Vec::with_capacity(num_nodes + 1);
        let mut parents: Vec<Vec<u32>> = vec![Vec::new(); num_classes];
        for class_idx in 0..num_classes {
            let class_idx_u32 = class_idx as u32;
            for &node_idx in &node_indices[node_offsets[class_idx]..node_offsets[class_idx + 1]] {
                child_offsets.push(child_classes.len());
                for child in &egraph.nodes[node_idx as usize].children {
                    let child_class = node_class[egraph.nodes.get_index_of(child).unwrap()];
                    child_classes.push(child_class);
                    // All e-nodes of an e-class are handled in one go, so any duplicate entry for
                    // this e-class would directly follow its first one.
                    let child_parents = &mut parents[child_class as usize];
                    if child_parents.last() != Some(&class_idx_u32) {
                        child_parents.push(class_idx_u32);
                    }
                }
            }
        }
        child_offsets.push(child_classes.len());

        // `choices[i]` is the index of e-class `i`'s chosen e-node, valid once `costs[i]` is set.
        let mut costs: Vec<Option<Cost>> = vec![None; num_classes];
        let mut choices: Vec<u32> = vec![0; num_classes];
        let mut queue: VecDeque<u32> = (0..num_classes as u32).collect();
        let mut queued: Vec<bool> = vec![true; num_classes];

        while let Some(class_idx) = queue.pop_front() {
            let class_idx = class_idx as usize;
            queued[class_idx] = false;

            let mut best: Option<(Cost, u32)> = None;
            for j in node_offsets[class_idx]..node_offsets[class_idx + 1] {
                let children = &child_classes[child_offsets[j]..child_offsets[j + 1]];
                if !children.iter().all(|&c| costs[c as usize].is_some()) {
                    continue;
                }
                let node_idx = node_indices[j];
                let node = &egraph.nodes[node_idx as usize];
                let cost =
                    node_cost_from(node, children.iter().map(|&c| costs[c as usize].unwrap()));
                if best.is_none_or(|(best_cost, _)| cost < best_cost) {
                    best = Some((cost, node_idx));
                }
            }

            let Some((cost, node_idx)) = best else {
                continue;
            };
            if costs[class_idx].is_none_or(|old| cost < old) {
                costs[class_idx] = Some(cost);
                choices[class_idx] = node_idx;
                for &parent in &parents[class_idx] {
                    if !mem::replace(&mut queued[parent as usize], true) {
                        queue.push_back(parent);
                    }
                }
            }
        }

        let mut result = ExtractionResult::default();
        for (class_id, (cost, &node_idx)) in classes.keys().zip(costs.iter().zip(&choices)) {
            if cost.is_some() {
                let (node_id, _) = egraph.nodes.get_index(node_idx as usize).unwrap();
                result.choose(class_id.clone(), node_id.clone());
            }
        }
        result
    }
}
