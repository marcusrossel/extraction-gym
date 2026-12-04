//! Support for extractors which work on the `SerializedEGraph`, with string ids, internally. Only
//! the ILP extractors do so: they are kept as they were before the gym switched to indexed
//! e-graphs (see `egraph.rs`), and are wrapped to fit the `Extractor` interface with
//! `extract_serialized`.
#![cfg_attr(not(feature = "ilp-cbc"), allow(dead_code))]

use super::*;

/// An extraction result with string ids, as used by the gym before it switched to indexed
/// e-graphs.
#[derive(Default, Clone)]
pub struct SerializedExtractionResult {
    pub choices: IndexMap<ClassId, NodeId>,
}

#[derive(Clone, Copy)]
enum Status {
    Doing,
    Done,
}

impl SerializedExtractionResult {
    pub fn from_indexed(egraph: &EGraph, result: &ExtractionResult) -> Self {
        SerializedExtractionResult {
            choices: result
                .choices
                .iter()
                .map(|(&class, &node)| {
                    (egraph.class_id(class).clone(), egraph.node_id(node).clone())
                })
                .collect(),
        }
    }

    pub fn to_indexed(&self, egraph: &EGraph) -> ExtractionResult {
        ExtractionResult {
            choices: self
                .choices
                .iter()
                .map(|(class, node)| {
                    (
                        egraph.class_idx(class).unwrap(),
                        egraph.node_idx(node).unwrap(),
                    )
                })
                .collect(),
        }
    }

    pub fn check(&self, egraph: &SerializedEGraph) {
        // should be a root
        assert!(!egraph.root_eclasses.is_empty());

        // All roots should be selected.
        for cid in egraph.root_eclasses.iter() {
            assert!(self.choices.contains_key(cid));
        }

        // No cycles
        assert!(self.find_cycles(egraph, &egraph.root_eclasses).is_empty());

        // Nodes should match the class they are selected into.
        for (cid, nid) in &self.choices {
            let node = &egraph[nid];
            assert!(node.eclass == *cid);
        }

        // All the nodes the roots depend upon should be selected.
        let mut todo: Vec<ClassId> = egraph.root_eclasses.to_vec();
        let mut visited: FxHashSet<ClassId> = Default::default();
        while let Some(cid) = todo.pop() {
            if !visited.insert(cid.clone()) {
                continue;
            }
            assert!(self.choices.contains_key(&cid));

            for child in &egraph[&self.choices[&cid]].children {
                todo.push(egraph.nid_to_cid(child).clone());
            }
        }
    }

    pub fn choose(&mut self, class_id: ClassId, node_id: NodeId) {
        self.choices.insert(class_id, node_id);
    }

    pub fn find_cycles(&self, egraph: &SerializedEGraph, roots: &[ClassId]) -> Vec<ClassId> {
        let mut status = IndexMap::<ClassId, Status>::default();
        let mut cycles = vec![];
        for root in roots {
            self.cycle_dfs(egraph, root, &mut status, &mut cycles)
        }
        cycles
    }

    fn cycle_dfs(
        &self,
        egraph: &SerializedEGraph,
        class_id: &ClassId,
        status: &mut IndexMap<ClassId, Status>,
        cycles: &mut Vec<ClassId>,
    ) {
        match status.get(class_id).cloned() {
            Some(Status::Done) => (),
            Some(Status::Doing) => cycles.push(class_id.clone()),
            None => {
                status.insert(class_id.clone(), Status::Doing);
                let node_id = &self.choices[class_id];
                let node = &egraph[node_id];
                for child in &node.children {
                    let child_cid = egraph.nid_to_cid(child);
                    self.cycle_dfs(egraph, child_cid, status, cycles)
                }
                status.insert(class_id.clone(), Status::Done);
            }
        }
    }

    pub fn dag_cost(&self, egraph: &SerializedEGraph, roots: &[ClassId]) -> Cost {
        let mut costs: IndexMap<ClassId, Cost> = IndexMap::new();
        let mut todo: Vec<ClassId> = roots.to_vec();
        while let Some(cid) = todo.pop() {
            let node_id = &self.choices[&cid];
            let node = &egraph[node_id];
            if costs.insert(cid.clone(), node.cost).is_some() {
                continue;
            }
            for child in &node.children {
                todo.push(egraph.nid_to_cid(child).clone());
            }
        }
        costs.values().sum()
    }
}

/// Runs `extract`, an extraction which works with string ids, as an `Extractor`: the roots are
/// converted to string ids, and the result back to indices. These conversions count towards the
/// extractor's time, but are negligible next to solving an ILP.
pub(crate) fn extract_serialized(
    egraph: &EGraph,
    roots: &[ClassIdx],
    extract: impl FnOnce(&[ClassId]) -> SerializedExtractionResult,
) -> ExtractionResult {
    let roots: Vec<ClassId> = roots
        .iter()
        .map(|&root| egraph.class_id(root).clone())
        .collect();
    extract(&roots).to_indexed(egraph)
}

/// Runs `extractor` from root e-classes given by string ids, and returns its result with string
/// ids. The ILP extractors use this to run `faster-greedy-dag`.
pub(crate) fn run_indexed(
    extractor: &dyn Extractor,
    egraph: &EGraph,
    roots: &[ClassId],
) -> SerializedExtractionResult {
    let roots: Vec<ClassIdx> = roots
        .iter()
        .map(|root| egraph.class_idx(root).unwrap())
        .collect();
    SerializedExtractionResult::from_indexed(egraph, &extractor.extract(egraph, &roots))
}
