//! The e-graph representation that extractors work on.
//!
//! The gym reads e-graphs in `egraph-serialize`'s format (imported as `SerializedEGraph`), which
//! refers to e-classes and e-nodes by string ids. Looking up an id hashes the string, which is
//! slow, and it is not how e-graph libraries like egg work: there, ids are integers. So before an
//! extractor runs, and outside of its timing, the gym converts each `SerializedEGraph` to an
//! [`EGraph`], in which e-classes and e-nodes are referred to by dense `u32` indices.
//!
//! An [`EGraph`] only contains what an e-graph library maintains anyway: the e-nodes of each
//! e-class, the e-class, children, cost and operator of each e-node, and the parent e-nodes of each
//! e-class. Anything else an extractor needs, it has to compute itself, so that this work counts
//! towards its time.

use std::ops::Range;

use super::*;

/// The index of an e-class: its position in `SerializedEGraph::classes()`.
pub type ClassIdx = u32;

/// The index of an e-node: its position in `SerializedEGraph::nodes`.
pub type NodeIdx = u32;

pub struct EGraph {
    egraph: SerializedEGraph,
    // The e-nodes of e-class `c` are `class_nodes[class_offsets[c]..class_offsets[c + 1]]`, in the
    // order of `Class::nodes`.
    class_offsets: Vec<usize>,
    class_nodes: Vec<NodeIdx>,
    node_class: Vec<ClassIdx>,
    // The child e-classes of e-node `n` are `children[child_offsets[n]..child_offsets[n + 1]]`, in
    // the order of `Node::children`.
    child_offsets: Vec<usize>,
    children: Vec<ClassIdx>,
    // The parent e-nodes of e-class `c` are `parents[parent_offsets[c]..parent_offsets[c + 1]]`.
    parent_offsets: Vec<usize>,
    parents: Vec<NodeIdx>,
    costs: Vec<Cost>,
    roots: Vec<ClassIdx>,
}

impl EGraph {
    pub fn new(egraph: SerializedEGraph) -> Self {
        let classes = egraph.classes();
        let num_classes = classes.len();
        let num_nodes = egraph.nodes.len();
        assert!(
            num_nodes <= u32::MAX as usize,
            "E-graph has too many e-nodes for `u32` indices."
        );

        let mut class_offsets = Vec::with_capacity(num_classes + 1);
        let mut class_nodes = Vec::with_capacity(num_nodes);
        let mut node_class = vec![0; num_nodes];
        for (class_idx, class) in classes.values().enumerate() {
            class_offsets.push(class_nodes.len());
            for node_id in &class.nodes {
                let node_idx = egraph.nodes.get_index_of(node_id).unwrap();
                class_nodes.push(node_idx as NodeIdx);
                node_class[node_idx] = class_idx as ClassIdx;
            }
        }
        class_offsets.push(class_nodes.len());

        let mut child_offsets = Vec::with_capacity(num_nodes + 1);
        let mut children = Vec::new();
        let mut costs = Vec::with_capacity(num_nodes);
        for node in egraph.nodes.values() {
            child_offsets.push(children.len());
            for child in &node.children {
                let child_idx = egraph
                    .nodes
                    .get_index_of(child)
                    .unwrap_or_else(|| panic!("Child e-node `{child}` does not exist."));
                children.push(node_class[child_idx]);
            }
            costs.push(node.cost);
        }
        child_offsets.push(children.len());

        // An e-class has one parent entry per child occurrence, like in egg. They are ordered by the
        // parent's e-class, then by the parent's position in its e-class.
        let mut parent_offsets = vec![0; num_classes + 1];
        for &child in &children {
            parent_offsets[child as usize + 1] += 1;
        }
        for i in 1..parent_offsets.len() {
            parent_offsets[i] += parent_offsets[i - 1];
        }
        let mut parents = vec![0; children.len()];
        let mut next_parent = parent_offsets.clone();
        for &node in &class_nodes {
            let node = node as usize;
            for &child in &children[child_offsets[node]..child_offsets[node + 1]] {
                parents[next_parent[child as usize]] = node as NodeIdx;
                next_parent[child as usize] += 1;
            }
        }

        let roots = egraph
            .root_eclasses
            .iter()
            .map(|root| {
                classes
                    .get_index_of(root)
                    .unwrap_or_else(|| panic!("Root e-class `{root}` does not exist."))
                    as ClassIdx
            })
            .collect();

        EGraph {
            egraph,
            class_offsets,
            class_nodes,
            node_class,
            child_offsets,
            children,
            parent_offsets,
            parents,
            costs,
            roots,
        }
    }

    /// The e-graph in its original, serialized form.
    pub fn serialized(&self) -> &SerializedEGraph {
        &self.egraph
    }

    #[inline]
    pub fn num_classes(&self) -> usize {
        self.class_offsets.len() - 1
    }

    #[inline]
    pub fn num_nodes(&self) -> usize {
        self.costs.len()
    }

    /// All e-classes, in the order of `SerializedEGraph::classes()`.
    #[inline]
    pub fn classes(&self) -> Range<ClassIdx> {
        0..self.num_classes() as ClassIdx
    }

    /// The root e-classes given in the input file.
    #[inline]
    pub fn roots(&self) -> &[ClassIdx] {
        &self.roots
    }

    /// The e-nodes of e-class `class`.
    #[inline]
    pub fn nodes(&self, class: ClassIdx) -> &[NodeIdx] {
        let class = class as usize;
        &self.class_nodes[self.class_offsets[class]..self.class_offsets[class + 1]]
    }

    /// The e-class of e-node `node`.
    #[inline]
    pub fn class_of(&self, node: NodeIdx) -> ClassIdx {
        self.node_class[node as usize]
    }

    /// The child e-classes of e-node `node`, in order (a child e-class can occur several times).
    #[inline]
    pub fn children(&self, node: NodeIdx) -> &[ClassIdx] {
        let node = node as usize;
        &self.children[self.child_offsets[node]..self.child_offsets[node + 1]]
    }

    #[inline]
    pub fn is_leaf(&self, node: NodeIdx) -> bool {
        self.children(node).is_empty()
    }

    /// The cost of e-node `node` itself, without its children.
    #[inline]
    pub fn cost(&self, node: NodeIdx) -> Cost {
        self.costs[node as usize]
    }

    #[inline]
    pub fn op(&self, node: NodeIdx) -> &str {
        &self.egraph.nodes[node as usize].op
    }

    /// The e-nodes which have e-class `class` as a child, once per occurrence of `class` among
    /// their children.
    #[inline]
    pub fn parents(&self, class: ClassIdx) -> &[NodeIdx] {
        let class = class as usize;
        &self.parents[self.parent_offsets[class]..self.parent_offsets[class + 1]]
    }

    /// The string id of e-class `class`.
    pub fn class_id(&self, class: ClassIdx) -> &ClassId {
        self.egraph.classes().get_index(class as usize).unwrap().0
    }

    /// The string id of e-node `node`.
    pub fn node_id(&self, node: NodeIdx) -> &NodeId {
        self.egraph.nodes.get_index(node as usize).unwrap().0
    }

    /// The index of the e-class with string id `id`. This hashes the string.
    pub fn class_idx(&self, id: &ClassId) -> Option<ClassIdx> {
        self.egraph
            .classes()
            .get_index_of(id)
            .map(|idx| idx as ClassIdx)
    }

    /// The index of the e-node with string id `id`. This hashes the string.
    pub fn node_idx(&self, id: &NodeId) -> Option<NodeIdx> {
        self.egraph.nodes.get_index_of(id).map(|idx| idx as NodeIdx)
    }
}
