use indexmap::IndexMap;
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::HashMap;

pub use crate::*;
pub use egraph::*;

pub mod a_star_interleaved;
pub mod a_star_two_phase;
pub mod bottom_up;
pub(crate) mod common;
pub mod egg_worklist;
pub mod egg_worklist_reach;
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

/// The e-node chosen for each e-class, indexed by `ClassIdx`. Extractors only need to choose
/// e-nodes for the e-classes reachable from the roots; the others are left unchosen.
#[derive(Clone)]
pub struct ExtractionResult {
    /// `NO_CHOICE` marks an e-class without a chosen e-node.
    choices: Vec<NodeIdx>,
}

const NO_CHOICE: NodeIdx = NodeIdx::MAX;

#[derive(Clone, Copy)]
enum Status {
    Doing,
    Done,
}

impl ExtractionResult {
    /// An extraction result for `egraph` in which no e-class has a chosen e-node yet.
    pub fn new(egraph: &EGraph) -> Self {
        ExtractionResult {
            choices: vec![NO_CHOICE; egraph.num_classes()],
        }
    }

    /// The e-node chosen for `class`, if any.
    #[inline]
    pub fn get(&self, class: ClassIdx) -> Option<NodeIdx> {
        match self.choices[class as usize] {
            NO_CHOICE => None,
            node => Some(node),
        }
    }

    /// The e-node chosen for `class`; panics if there is none.
    #[inline]
    fn chosen(&self, class: ClassIdx) -> NodeIdx {
        self.get(class)
            .unwrap_or_else(|| panic!("no e-node chosen for e-class {class}"))
    }

    /// All `(class, node)` pairs with a chosen e-node, in order of `ClassIdx`.
    pub fn iter(&self) -> impl Iterator<Item = (ClassIdx, NodeIdx)> + '_ {
        self.choices
            .iter()
            .enumerate()
            .filter(|&(_, &node)| node != NO_CHOICE)
            .map(|(class, &node)| (class as ClassIdx, node))
    }

    pub fn check(&self, egraph: &EGraph, roots: &[ClassIdx]) {
        // should be a root
        assert!(!roots.is_empty());

        // All roots should be selected.
        for root in roots {
            assert!(self.get(*root).is_some());
        }

        // No cycles
        assert!(self.find_cycles(egraph, roots).is_empty());

        // Nodes should match the class they are selected into.
        for (class, node) in self.iter() {
            assert!(egraph.class_of(node) == class);
        }

        // All the nodes the roots depend upon should be selected.
        let mut todo: Vec<ClassIdx> = roots.to_vec();
        let mut visited: FxHashSet<ClassIdx> = Default::default();
        while let Some(class) = todo.pop() {
            if !visited.insert(class) {
                continue;
            }
            todo.extend_from_slice(egraph.children(self.chosen(class)));
        }
    }

    #[inline]
    pub fn choose(&mut self, class: ClassIdx, node: NodeIdx) {
        debug_assert_ne!(node, NO_CHOICE);
        self.choices[class as usize] = node;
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
                for &child in egraph.children(self.chosen(class)) {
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
            let node = self.chosen(class);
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
            let node = self.chosen(class);
            if !visited.insert(class) {
                continue;
            }
            costs.push(egraph.cost(node));
            todo.extend_from_slice(egraph.children(node));
        }
        costs.into_iter().sum()
    }
}
