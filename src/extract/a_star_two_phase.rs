// Two-phase A* extraction, as in `a_star_two_phase.rs`, except that it does not collect the parents
// of each reached e-class during the top-down phase. When an e-class is resolved, it walks the
// e-graph's parent list of that e-class instead, and skips the e-nodes it has not visited (those
// without a delay counter). See `a_star_two_phase.rs` for the documentation of the algorithm.

use std::iter;

use super::common::{node_cost, BucketQueue};
use super::*;

#[derive(Clone, Copy)]
struct EqcState {
    // The top-down cost by which the e-class was reached, or `None` if it was not reached.
    td_cost: Option<Cost>,
    // The e-class' cost once it is resolved.
    cost: Option<Cost>,
}

struct TwoPhaseAStarTopDownExtractor<'a> {
    egraph: &'a EGraph,
    // Indexed by `ClassIdx`.
    eqc_state: Vec<EqcState>,
    // Indexed by `NodeIdx`. For each visited branch e-node, the number of child occurrences whose
    // e-class is not resolved yet; 0 for e-nodes which were not visited or are no longer waiting.
    // The e-graph lists an e-node as a parent once per child occurrence, so resolving a child
    // e-class decrements the delay once for each time that e-class was counted.
    node_delay: Vec<u32>,
    queue: BucketQueue<NodeIdx>,
    leaves: BucketQueue<(NodeIdx, Cost)>,
}

impl<'a> TwoPhaseAStarTopDownExtractor<'a> {
    fn new(egraph: &'a EGraph) -> TwoPhaseAStarTopDownExtractor<'a> {
        TwoPhaseAStarTopDownExtractor {
            egraph,
            eqc_state: vec![
                EqcState {
                    td_cost: None,
                    cost: None,
                };
                egraph.num_classes()
            ],
            node_delay: vec![0; egraph.num_nodes()],
            queue: BucketQueue::new(),
            leaves: BucketQueue::new(),
        }
    }

    fn enqueue_eqc(&mut self, eqc: ClassIdx, td_cost: Cost) {
        self.eqc_state[eqc as usize].td_cost = Some(td_cost);
        let egraph = self.egraph;
        for &node in egraph.nodes(eqc) {
            if egraph.is_leaf(node) {
                let leaf_cost = node_cost(egraph, node, iter::empty());
                self.leaves.push(td_cost + leaf_cost, (node, leaf_cost));
            } else {
                self.queue.push(td_cost + egraph.cost(node), node);
            }
        }
    }

    // Reaches `eqc` at the given top-down cost, unless it has been reached before.
    fn reach_eqc(&mut self, eqc: ClassIdx, td_cost: Cost) {
        if self.eqc_state[eqc as usize].td_cost.is_none() {
            self.enqueue_eqc(eqc, td_cost);
        }
    }

    fn visit_children(&mut self, node: NodeIdx, td_cost: Cost) {
        let children = self.egraph.children(node);
        for &child in children {
            self.reach_eqc(child, td_cost);
        }
        self.node_delay[node as usize] = children.len() as u32;
    }

    fn run(&mut self, target: ClassIdx) {
        let zero = NotNan::new(0.0).unwrap();
        self.enqueue_eqc(target, zero);
        while let Some((node, td_cost)) = self.queue.pop_with_cost() {
            self.visit_children(node, td_cost);
        }
    }
}

struct TwoPhaseAStarBottomUpExtractor<'a> {
    egraph: &'a EGraph,
    eqc_state: Vec<EqcState>,
    node_delay: Vec<u32>,
    queue: BucketQueue<(NodeIdx, Cost)>,
    result: ExtractionResult,
}

impl<'a> TwoPhaseAStarBottomUpExtractor<'a> {
    fn init(top_down: TwoPhaseAStarTopDownExtractor<'a>) -> TwoPhaseAStarBottomUpExtractor<'a> {
        TwoPhaseAStarBottomUpExtractor {
            egraph: top_down.egraph,
            eqc_state: top_down.eqc_state,
            node_delay: top_down.node_delay,
            queue: top_down.leaves,
            result: ExtractionResult::new(top_down.egraph),
        }
    }

    fn update_parents(&mut self, eqc: ClassIdx) {
        let egraph = self.egraph;
        for &parent in egraph.parents(eqc) {
            // Parents which were not visited have no delay counter.
            let delay = &mut self.node_delay[parent as usize];
            if *delay == 0 {
                continue;
            }
            *delay -= 1;
            if *delay == 0 {
                let parent_eqc_state = &self.eqc_state[egraph.class_of(parent) as usize];
                if parent_eqc_state.cost.is_some() {
                    continue;
                }
                let child_costs = egraph.children(parent).iter();
                let bottom_up_cost = node_cost(
                    egraph,
                    parent,
                    child_costs.map(|&child| self.eqc_state[child as usize].cost.unwrap()),
                );
                self.queue.push(
                    parent_eqc_state.td_cost.unwrap() + bottom_up_cost,
                    (parent, bottom_up_cost),
                );
            }
        }
    }

    fn run(&mut self, target: ClassIdx) {
        let egraph = self.egraph;
        while let Some((node, resolved_cost)) = self.queue.pop() {
            let eqc = egraph.class_of(node);
            let state = &mut self.eqc_state[eqc as usize];
            debug_assert!(state.td_cost.is_some(), "{BAD_PATH}");
            if state.cost.is_some() {
                continue;
            }
            state.cost = Some(resolved_cost);
            self.result.choose(eqc, node);
            if eqc == target {
                break;
            }
            self.update_parents(eqc);
        }
    }
}

const BAD_PATH: &str = "Reached bad path in `TwoPhaseAStarBottomUpExtractor::run`.";

pub struct TwoPhaseAStarExtractor;

impl Extractor for TwoPhaseAStarExtractor {
    fn extract(&self, egraph: &EGraph, roots: &[ClassIdx]) -> ExtractionResult {
        // We only support extracting from a single root class. This is declared via the
        // `single_root_only` field of this extractor's `ExtractorDetail` in `main.rs`.
        assert_eq!(roots.len(), 1);
        let target = roots[0];
        let mut top_down = TwoPhaseAStarTopDownExtractor::new(egraph);
        top_down.run(target);
        let mut bottom_up = TwoPhaseAStarBottomUpExtractor::init(top_down);
        bottom_up.run(target);
        bottom_up.result
    }
}
