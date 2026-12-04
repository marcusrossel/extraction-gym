use std::mem;

use rustc_hash::FxHashMap;

use super::common::{node_cost, BucketQueue, EqcStatus};
use super::*;

// An action scheduled by the queue, carrying a dense `u32` index into `egraph.nodes`: visiting an
// e-node, or assigning an e-node to its e-class. Assignments carry their exact `bottom_up_cost`
// directly so leaves and ready branch e-nodes never need to write or read a `Resolved` entry in
// `node_delay`. The e-class of the e-node is not stored, as it is looked up when the action is
// dequeued (see `InterleavedAStarExt::run`).
enum Action {
    Visit(u32),
    Assign(u32, Cost),
}

// The state associated with a reached e-class over the course of the extraction. Keeping both parts
// in a single record means that everything about an e-class can be looked up at once.
struct EqcState {
    // The top-down cost by which the e-class was reached. This is set when the e-class' visit is
    // enqueued, and never changes afterwards.
    td_cost: Cost,
    status: EqcStatus,
}

struct InterleavedAStarExt<'a> {
    egraph: &'a EGraph,
    queue: BucketQueue<Action>,
    // For each visited e-node which is still waiting for child e-classes to be resolved, the number
    // of *child occurrences* (not distinct child e-classes) which are unresolved. This stays
    // consistent because an e-node is recorded as a parent once per child occurrence as well (see
    // `visit_node`), so resolving a child e-class decrements the delay once for each time that
    // e-class was counted.
    node_delay: FxHashMap<u32, u32>,
    eqc_state: FxHashMap<&'a ClassId, EqcState>,
    eqc_min: IndexMap<ClassId, NodeId>,
}

impl<'a> InterleavedAStarExt<'a> {
    fn new(egraph: &'a EGraph) -> InterleavedAStarExt<'a> {
        InterleavedAStarExt {
            egraph,
            queue: BucketQueue::new(),
            node_delay: Default::default(),
            eqc_state: Default::default(),
            eqc_min: Default::default(),
        }
    }

    fn enqueue(&mut self, action: Action, cost: Cost) {
        self.queue.push(cost, action);
    }

    fn dequeue(&mut self) -> Option<Action> {
        self.queue.pop()
    }

    fn enqueue_visit_eqc(&mut self, eqc: &'a ClassId, td_cost: Cost, parents: Vec<u32>) {
        self.eqc_state.insert(
            eqc,
            EqcState {
                td_cost,
                status: EqcStatus::Parents(parents),
            },
        );
        let egraph = self.egraph;
        for node_id in &egraph.classes()[eqc].nodes {
            let (idx, _, node) = egraph.nodes.get_full(node_id).unwrap();
            let node_idx = idx as u32;
            // Visiting a leaf does nothing but enqueue its assignment-action, so we enqueue that
            // directly and never enqueue a visit-action for a leaf in the first place. This is not
            // just a shortcut, but needed for correctness: a visit-action is enqueued at the
            // top-down cost through its e-node, which bounds the cost of every term through a
            // *branch* e-node from below, but not through a leaf, whose margin may exceed its cost.
            // A visit-action for such a leaf could come after the assignment-action of a costlier
            // e-node of the same e-class, which would then be assigned instead. (With the additive
            // cost used here, a leaf's margin is its cost, but other cost functions need not be.)
            if node.children.is_empty() {
                let leaf_cost = node_cost(egraph, node, |_| unreachable!());
                self.enqueue(Action::Assign(node_idx, leaf_cost), td_cost + leaf_cost);
            } else {
                self.enqueue(Action::Visit(node_idx), td_cost + node.cost);
            }
        }
    }

    // Visits `node`, whose e-class is reached at `td_cost`.
    fn visit_node(&mut self, node: u32, n: &'a Node, td_cost: Cost) {
        let egraph = self.egraph;
        let node_td_cost = td_cost + n.cost;
        let mut delay = 0u32;

        // A child e-class which occurs multiple times is handled once per occurrence: `node` is
        // recorded as its parent and counted in the delay each time. The two must stay in step for
        // the delay count to be correct (see `node_delay`). No e-class becomes resolved during this
        // loop, so a child e-class is either skipped for all of its occurrences or counted for all
        // of them.
        for child in &n.children {
            let child = egraph.nid_to_cid(child);
            match self.eqc_state.get_mut(child) {
                Some(state) => match &mut state.status {
                    // (1) If the child e-class is already resolved, there's nothing to do (its cost
                    //     is fetched after the loop, if needed).
                    EqcStatus::Resolved(_) => {}
                    // (2) If it is not resolved, record `node` as its parent - reaching it with
                    //     `node` as its only parent, if it has not been reached yet - and count it
                    //     in the delay.
                    EqcStatus::Parents(parents) => {
                        parents.push(node);
                        delay += 1;
                    }
                },
                None => {
                    self.enqueue_visit_eqc(child, node_td_cost, vec![node]);
                    delay += 1;
                }
            }
        }

        if delay == 0 {
            // If all of `node`'s children are resolved, we can add an assignment-action for it
            // immediately.
            let bottom_up_cost =
                node_cost(egraph, n, |cid| self.eqc_state[cid].status.resolved_cost());
            self.enqueue(
                Action::Assign(node, bottom_up_cost),
                td_cost + bottom_up_cost,
            );
        } else {
            self.node_delay.insert(node, delay);
        }
    }

    // Notifies the parents of a just-resolved e-class that one of their child e-classes has been
    // resolved: a parent whose delay reaches zero is now fully resolved itself and gets an
    // assignment-action enqueued, and any other parent merely has its delay decremented.
    fn update_parents(&mut self, parents: Vec<u32>) {
        for parent in parents {
            let delay = self.node_delay.get_mut(&parent).expect(BAD_PATH);
            *delay -= 1;
            if *delay == 0 {
                let (_, parent_node) = self.egraph.nodes.get_index(parent as usize).unwrap();
                let parent_eqc_state = &self.eqc_state[&parent_node.eclass];
                // If the parent's e-class has already been resolved (by another of its e-nodes),
                // the parent cannot become its minimal e-node, so there's no need to enqueue an
                // assignment-action for it. Its delay then simply stays at 0, as it is never looked
                // at again.
                if let EqcStatus::Resolved(_) = parent_eqc_state.status {
                    continue;
                }
                let bottom_up_cost = node_cost(self.egraph, parent_node, |cid| {
                    self.eqc_state[cid].status.resolved_cost()
                });
                self.enqueue(
                    Action::Assign(parent, bottom_up_cost),
                    parent_eqc_state.td_cost + bottom_up_cost,
                );
            }
        }
    }

    fn run(&mut self, target: &'a ClassId) {
        let egraph = self.egraph;
        let zero = NotNan::new(0.0).unwrap();
        self.enqueue_visit_eqc(target, zero, Vec::new());

        while let Some(action) = self.dequeue() {
            let node = match action {
                Action::Visit(node) | Action::Assign(node, _) => node,
            };
            let (nid, n) = egraph.nodes.get_index(node as usize).unwrap();
            let eqc = &n.eclass;
            // Every e-class with an e-node in the queue has been reached, and so has a state.
            let state = self.eqc_state.get_mut(eqc).expect(BAD_PATH);
            // If `node`'s e-class has already been resolved (by another of its e-nodes), `node`
            // cannot become its minimal e-node, so there's nothing to do: neither to assign `node`,
            // nor to explore below it. Skipping visits does not affect which e-nodes get assigned:
            // the minimality of an assignment only depends on the visits of e-nodes of
            // *unresolved* e-classes. It does mean that `td_cost` is not necessarily the cost of
            // the cheapest path to an e-class, as that path may run through an e-node skipped
            // here. Replacing the parents by the cost in the status is what marks the e-class as
            // resolved, so an e-class which already has the `Resolved` status has been assigned a
            // minimal e-node before. Thus, no separate map is needed to detect this.
            if matches!(state.status, EqcStatus::Resolved(_)) {
                continue;
            }
            match action {
                // Only branch e-nodes get visit-actions (see `enqueue_visit_eqc`).
                Action::Visit(node) => {
                    let td_cost = state.td_cost;
                    self.visit_node(node, n, td_cost);
                }
                Action::Assign(_, resolved_cost) => {
                    let prev = mem::replace(&mut state.status, EqcStatus::Resolved(resolved_cost));
                    self.eqc_min.insert(eqc.clone(), nid.clone());
                    if eqc == target {
                        break;
                    }
                    if let EqcStatus::Parents(parents) = prev {
                        self.update_parents(parents);
                    }
                }
            }
        }
    }
}

const BAD_PATH: &str = "Reached bad path in `InterleavedAStarExt::run`.";

pub struct InterleavedAStarExtractor;

impl Extractor for InterleavedAStarExtractor {
    fn extract(&self, egraph: &EGraph, roots: &[ClassId]) -> ExtractionResult {
        // We only support extracting from a single root class. This is declared via the
        // `single_root_only` field of this extractor's `ExtractorDetail` in `main.rs`.
        assert_eq!(roots.len(), 1);
        let target = &roots[0];
        let mut ext = InterleavedAStarExt::new(egraph);
        ext.run(target);
        ExtractionResult {
            choices: ext.eqc_min,
        }
    }
}
