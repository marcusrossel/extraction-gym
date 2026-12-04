// Interleaved A* extraction, as in `a_star_interleaved.rs`, except that it does not collect the
// parents of each reached e-class during the search. When an e-class is resolved, it walks the
// e-graph's parent list of that e-class instead, and skips the e-nodes without a delay counter.
// See `a_star_interleaved.rs` for the documentation of the algorithm.
//
// This decrements the same delays as collecting parents would. An e-node only gets a delay counter
// when it is visited, and it counts the occurrences of those child e-classes which are unresolved
// at that time. The e-graph lists it once per child occurrence, so when such a child e-class is
// resolved later, the delay is decremented once per counted occurrence. A child e-class which was
// resolved before the e-node's visit was not counted, and when it was resolved, the e-node had no
// delay counter yet, so it was skipped.

use std::iter;

use rustc_hash::FxHashMap;

use super::common::{node_cost, BucketQueue};
use super::*;

enum Action {
    Visit(NodeIdx),
    Assign(NodeIdx, Cost),
}

struct EqcState {
    // The top-down cost by which the e-class was reached.
    td_cost: Cost,
    // The e-class' cost once it is resolved.
    cost: Option<Cost>,
}

struct InterleavedAStarExt<'a> {
    egraph: &'a EGraph,
    queue: BucketQueue<Action>,
    // For each visited e-node which is still waiting for child e-classes to be resolved, the number
    // of child occurrences which are unresolved (see the comment at the top of this file).
    node_delay: FxHashMap<NodeIdx, u32>,
    eqc_state: FxHashMap<ClassIdx, EqcState>,
    result: ExtractionResult,
}

impl<'a> InterleavedAStarExt<'a> {
    fn new(egraph: &'a EGraph) -> InterleavedAStarExt<'a> {
        InterleavedAStarExt {
            egraph,
            queue: BucketQueue::new(),
            node_delay: Default::default(),
            eqc_state: Default::default(),
            result: Default::default(),
        }
    }

    fn enqueue(&mut self, action: Action, cost: Cost) {
        self.queue.push(cost, action);
    }

    fn dequeue(&mut self) -> Option<Action> {
        self.queue.pop()
    }

    fn enqueue_visit_eqc(&mut self, eqc: ClassIdx, td_cost: Cost) {
        self.eqc_state.insert(
            eqc,
            EqcState {
                td_cost,
                cost: None,
            },
        );
        let egraph = self.egraph;
        for &node in egraph.nodes(eqc) {
            // Leaves get an assignment-action right away (see `a_star_interleaved.rs`).
            if egraph.is_leaf(node) {
                let leaf_cost = node_cost(egraph, node, iter::empty());
                self.enqueue(Action::Assign(node, leaf_cost), td_cost + leaf_cost);
            } else {
                self.enqueue(Action::Visit(node), td_cost + egraph.cost(node));
            }
        }
    }

    // Visits `node`, whose e-class is reached at `td_cost`.
    fn visit_node(&mut self, node: NodeIdx, td_cost: Cost) {
        let egraph = self.egraph;
        let node_td_cost = td_cost + egraph.cost(node);
        let mut delay = 0u32;

        for &child in egraph.children(node) {
            match self.eqc_state.get(&child) {
                Some(state) => {
                    if state.cost.is_none() {
                        delay += 1;
                    }
                }
                None => {
                    self.enqueue_visit_eqc(child, node_td_cost);
                    delay += 1;
                }
            }
        }

        if delay == 0 {
            let bottom_up_cost = self.bottom_up_cost(node);
            self.enqueue(
                Action::Assign(node, bottom_up_cost),
                td_cost + bottom_up_cost,
            );
        } else {
            self.node_delay.insert(node, delay);
        }
    }

    // The bottom-up cost of `node`, all of whose child e-classes must be resolved.
    fn bottom_up_cost(&self, node: NodeIdx) -> Cost {
        let child_costs = self.egraph.children(node).iter();
        node_cost(
            self.egraph,
            node,
            child_costs.map(|child| self.eqc_state[child].cost.unwrap()),
        )
    }

    fn update_parents(&mut self, eqc: ClassIdx) {
        let egraph = self.egraph;
        for &parent in egraph.parents(eqc) {
            // Parents which were not visited yet have no delay counter.
            let Some(delay) = self.node_delay.get_mut(&parent) else {
                continue;
            };
            *delay -= 1;
            if *delay == 0 {
                let parent_eqc_state = &self.eqc_state[&egraph.class_of(parent)];
                if parent_eqc_state.cost.is_some() {
                    continue;
                }
                let td_cost = parent_eqc_state.td_cost;
                let bottom_up_cost = self.bottom_up_cost(parent);
                self.enqueue(
                    Action::Assign(parent, bottom_up_cost),
                    td_cost + bottom_up_cost,
                );
            }
        }
    }

    fn run(&mut self, target: ClassIdx) {
        let egraph = self.egraph;
        let zero = NotNan::new(0.0).unwrap();
        self.enqueue_visit_eqc(target, zero);

        while let Some(action) = self.dequeue() {
            let node = match action {
                Action::Visit(node) | Action::Assign(node, _) => node,
            };
            let eqc = egraph.class_of(node);
            let state = self.eqc_state.get_mut(&eqc).expect(BAD_PATH);
            if state.cost.is_some() {
                continue;
            }
            match action {
                Action::Visit(node) => {
                    let td_cost = state.td_cost;
                    self.visit_node(node, td_cost);
                }
                Action::Assign(_, resolved_cost) => {
                    state.cost = Some(resolved_cost);
                    self.result.choose(eqc, node);
                    if eqc == target {
                        break;
                    }
                    self.update_parents(eqc);
                }
            }
        }
    }
}

const BAD_PATH: &str = "Reached bad path in `InterleavedAStarExt::run`.";

pub struct InterleavedAStarNoParentsExtractor;

impl Extractor for InterleavedAStarNoParentsExtractor {
    fn extract(&self, egraph: &EGraph, roots: &[ClassIdx]) -> ExtractionResult {
        // We only support extracting from a single root class. This is declared via the
        // `single_root_only` field of this extractor's `ExtractorDetail` in `main.rs`.
        assert_eq!(roots.len(), 1);
        let mut ext = InterleavedAStarExt::new(egraph);
        ext.run(roots[0]);
        ext.result
    }
}
