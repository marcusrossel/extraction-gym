use std::{iter, mem};

use rustc_hash::FxHashMap;

use super::common::{node_cost, BucketQueue, EqcStatus};
use super::*;

// The state associated with a reached e-class over the course of the extraction. Keeping both parts
// in a single record means that everything about an e-class can be looked up at once.
struct EqcState {
    // The top-down cost by which the e-class was reached. This is set when the e-class is enqueued
    // during the top-down phase, and never changes afterwards.
    td_cost: Cost,
    status: EqcStatus,
}

struct TwoPhaseAStarTopDownExtractor<'a> {
    egraph: &'a EGraph,
    eqc_state: FxHashMap<ClassIdx, EqcState>,
    // For each branch e-node, the number of *child occurrences* (not distinct child e-classes)
    // which are unresolved. This is set during the top-down phase and counted down during the
    // bottom-up phase. It stays consistent because an e-node is recorded as a parent once per
    // child occurrence as well (see `visit_children`), so resolving a child e-class decrements the
    // delay once for each time that e-class was counted.
    node_delay: FxHashMap<NodeIdx, u32>,
    queue: BucketQueue<NodeIdx>,
    leaves: BucketQueue<(NodeIdx, Cost)>,
}

impl<'a> TwoPhaseAStarTopDownExtractor<'a> {
    fn new(egraph: &'a EGraph) -> TwoPhaseAStarTopDownExtractor<'a> {
        TwoPhaseAStarTopDownExtractor {
            egraph,
            eqc_state: Default::default(),
            node_delay: Default::default(),
            queue: BucketQueue::new(),
            leaves: BucketQueue::new(),
        }
    }

    // Reaches the given e-class at the given top-down cost: records it with that cost and the given
    // parents, visits its leaves right away, and enqueues its branch e-nodes for a visit. This must
    // only be called for an e-class which has not been reached before (see `add_eqc_parent`).
    fn enqueue_eqc(&mut self, eqc: ClassIdx, td_cost: Cost, parents: Vec<NodeIdx>) {
        self.eqc_state.insert(
            eqc,
            EqcState {
                td_cost,
                status: EqcStatus::Parents(parents),
            },
        );
        let egraph = self.egraph;
        for &node in egraph.nodes(eqc) {
            // Visiting a leaf does nothing but add it to `leaves` at its merit, so we do that
            // directly instead of enqueuing it for a visit. This is the same as in the interleaved
            // A* extraction, where it is also needed for correctness (see
            // `InterleavedAStarExt::enqueue_visit_eqc` in `a_star_interleaved.rs`).
            if egraph.is_leaf(node) {
                let leaf_cost = node_cost(egraph, node, iter::empty());
                self.leaves.push(td_cost + leaf_cost, (node, leaf_cost));
            } else {
                self.queue.push(td_cost + egraph.cost(node), node);
            }
        }
    }

    // Records `node` as a parent of `eqc`. If `eqc` has not been reached yet, this reaches it (with
    // `node` as its only parent) at the given top-down cost. Otherwise, the e-class keeps the
    // top-down cost it was reached by first. No e-class is resolved during the top-down phase.
    fn add_eqc_parent(&mut self, eqc: ClassIdx, node: NodeIdx, td_cost: Cost) {
        match self.eqc_state.get_mut(&eqc) {
            Some(state) => match &mut state.status {
                EqcStatus::Parents(parents) => parents.push(node),
                EqcStatus::Resolved(_) => unreachable!(),
            },
            None => self.enqueue_eqc(eqc, td_cost, vec![node]),
        }
    }

    // Visits the given branch e-node: records it as a parent of each of its child e-classes (once
    // per child occurrence, matching its delay; see `node_delay`), reaching them if necessary.
    fn visit_children(&mut self, node: NodeIdx, td_cost: Cost) {
        let children = self.egraph.children(node);
        for &child in children {
            self.add_eqc_parent(child, node, td_cost);
        }
        self.node_delay.insert(node, children.len() as u32);
    }

    fn run(&mut self, target: ClassIdx) {
        let zero = NotNan::new(0.0).unwrap();
        self.enqueue_eqc(target, zero, Vec::new());
        // Only branch e-nodes are ever enqueued, as `enqueue_eqc` visits leaves right away.
        while let Some((node, td_cost)) = self.queue.pop_with_cost() {
            self.visit_children(node, td_cost);
        }
    }
}

struct TwoPhaseAStarBottomUpExtractor<'a> {
    egraph: &'a EGraph,
    eqc_state: FxHashMap<ClassIdx, EqcState>,
    node_delay: FxHashMap<NodeIdx, u32>,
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
            result: Default::default(),
        }
    }

    fn update_parents(&mut self, parents: Vec<NodeIdx>) {
        let egraph = self.egraph;
        for parent in parents {
            let delay = self.node_delay.get_mut(&parent).expect(BAD_PATH);
            *delay -= 1;
            if *delay == 0 {
                let parent_eqc_state = &self.eqc_state[&egraph.class_of(parent)];
                // If the parent's e-class has already been resolved (by another of its e-nodes),
                // the parent cannot become its minimal e-node, so there's no need to enqueue it.
                // Its delay then simply stays at 0, as it is never looked at again.
                if let EqcStatus::Resolved(_) = parent_eqc_state.status {
                    continue;
                }
                let child_costs = egraph.children(parent).iter();
                let bottom_up_cost = node_cost(
                    egraph,
                    parent,
                    child_costs.map(|child| self.eqc_state[child].status.resolved_cost()),
                );
                self.queue.push(
                    parent_eqc_state.td_cost + bottom_up_cost,
                    (parent, bottom_up_cost),
                );
            }
        }
    }

    fn run(&mut self, target: ClassIdx) {
        let egraph = self.egraph;
        while let Some((node, resolved_cost)) = self.queue.pop() {
            let eqc = egraph.class_of(node);
            // Every e-class which was reached during the top-down phase has a state.
            let state = self.eqc_state.get_mut(&eqc).expect(BAD_PATH);
            // Replacing the parents by the cost in the status is what marks the e-class as
            // resolved, so an e-class which already has the `Resolved` status has been assigned a
            // minimal e-node before. Thus, no separate map is needed to detect this. If the
            // e-node's e-class is already resolved, there's nothing to do.
            if matches!(state.status, EqcStatus::Resolved(_)) {
                continue;
            }
            let prev = mem::replace(&mut state.status, EqcStatus::Resolved(resolved_cost));
            self.result.choose(eqc, node);
            if eqc == target {
                break;
            }
            if let EqcStatus::Parents(parents) = prev {
                self.update_parents(parents);
            }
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
