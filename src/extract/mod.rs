use indexmap::IndexMap;
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::HashMap;

pub use crate::*;
pub use egraph::*;

pub mod a_star_interleaved;
pub mod a_star_interleaved_no_parents;
pub mod a_star_two_phase;
pub mod a_star_two_phase_no_parents;
pub mod bottom_up;
pub(crate) mod common;
pub mod egg_worklist;
mod egraph;
pub mod faster_bottom_up;
pub mod faster_greedy_dag;
#[cfg(feature = "ilp-cbc")]
pub mod faster_ilp_cbc;
pub mod global_greedy_dag;
pub mod greedy_dag;
#[cfg(feature = "ilp-cbc")]
pub mod ilp_cbc;
pub mod prio_queue;
pub(crate) mod serialized;
pub mod uniform_cost_search;
pub mod uniform_cost_search_no_parents;

// Allowance for floating point values to be considered equal
pub const EPSILON_ALLOWANCE: f64 = 0.00001;

pub trait Extractor: Sync {
    fn extract(&self, egraph: &EGraph, roots: &[ClassIdx]) -> ExtractionResult;

    fn boxed(self) -> Box<dyn Extractor>
    where
        Self: Sized + 'static,
    {
        Box::new(self)
    }
}

/// The e-node chosen for each e-class. Extractors only need to choose e-nodes for the e-classes
/// reachable from the roots, so this is a sparse map rather than an array over all e-classes.
#[derive(Default, Clone)]
pub struct ExtractionResult {
    pub choices: FxHashMap<ClassIdx, NodeIdx>,
}

#[derive(Clone, Copy)]
enum Status {
    Doing,
    Done,
}

impl ExtractionResult {
    pub fn check(&self, egraph: &EGraph, roots: &[ClassIdx]) {
        // should be a root
        assert!(!roots.is_empty());

        // All roots should be selected.
        for root in roots {
            assert!(self.choices.contains_key(root));
        }

        // No cycles
        assert!(self.find_cycles(egraph, roots).is_empty());

        // Nodes should match the class they are selected into.
        for (&class, &node) in &self.choices {
            assert!(egraph.class_of(node) == class);
        }

        // All the nodes the roots depend upon should be selected.
        let mut todo: Vec<ClassIdx> = roots.to_vec();
        let mut visited: FxHashSet<ClassIdx> = Default::default();
        while let Some(class) = todo.pop() {
            if !visited.insert(class) {
                continue;
            }
            assert!(self.choices.contains_key(&class));
            todo.extend_from_slice(egraph.children(self.choices[&class]));
        }
    }

    pub fn choose(&mut self, class: ClassIdx, node: NodeIdx) {
        self.choices.insert(class, node);
    }

    pub fn find_cycles(&self, egraph: &EGraph, roots: &[ClassIdx]) -> Vec<ClassIdx> {
        let mut status = FxHashMap::<ClassIdx, Status>::default();
        let mut cycles = vec![];
        for &root in roots {
            self.cycle_dfs(egraph, root, &mut status, &mut cycles)
        }
        cycles
    }

    fn cycle_dfs(
        &self,
        egraph: &EGraph,
        class: ClassIdx,
        status: &mut FxHashMap<ClassIdx, Status>,
        cycles: &mut Vec<ClassIdx>,
    ) {
        match status.get(&class).cloned() {
            Some(Status::Done) => (),
            Some(Status::Doing) => cycles.push(class),
            None => {
                status.insert(class, Status::Doing);
                for &child in egraph.children(self.choices[&class]) {
                    self.cycle_dfs(egraph, child, status, cycles)
                }
                status.insert(class, Status::Done);
            }
        }
    }

    pub fn tree_cost(&self, egraph: &EGraph, roots: &[ClassIdx]) -> Cost {
        self.tree_cost_rec(egraph, roots, &mut FxHashMap::default())
    }

    fn tree_cost_rec(
        &self,
        egraph: &EGraph,
        classes: &[ClassIdx],
        memo: &mut FxHashMap<ClassIdx, Cost>,
    ) -> Cost {
        let mut cost = Cost::default();
        for &class in classes {
            if let Some(c) = memo.get(&class) {
                cost += *c;
                continue;
            }
            let node = self.choices[&class];
            let inner = egraph.cost(node) + self.tree_cost_rec(egraph, egraph.children(node), memo);
            memo.insert(class, inner);
            cost += inner;
        }
        cost
    }

    pub fn dag_cost(&self, egraph: &EGraph, roots: &[ClassIdx]) -> Cost {
        // The costs of the chosen e-nodes, in the order in which their e-classes are first reached.
        let mut costs: Vec<Cost> = Vec::new();
        let mut visited: FxHashSet<ClassIdx> = Default::default();
        let mut todo: Vec<ClassIdx> = roots.to_vec();
        while let Some(class) = todo.pop() {
            let node = self.choices[&class];
            if !visited.insert(class) {
                continue;
            }
            costs.push(egraph.cost(node));
            todo.extend_from_slice(egraph.children(node));
        }
        costs.into_iter().sum()
    }
}
