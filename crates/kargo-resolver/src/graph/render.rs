//! Rendering a resolved graph as a tree.
//!
//! Three shapes, all text: the dependency tree, one artifact's reverse
//! dependencies, and every node with what depends on it. They sit apart from
//! the graph because none of them is a query -- the graph answers questions,
//! and this draws the answers.

use std::collections::HashSet;

use petgraph::graph::NodeIndex;

use super::{DependencyGraph, ResolvedNode};

impl DependencyGraph {
    /// Print the dependency tree to a string, grouping by scope.
    pub fn print_tree(&self, max_depth: Option<usize>) -> String {
        match self.root {
            Some(root) => Printer::new(self, max_depth).tree(root),
            None => String::new(),
        }
    }

    /// Build an inverted dependency tree (reverse edges) for a single artifact.
    ///
    /// Accepts either `group:artifact` or just `artifact` (partial match).
    pub fn print_inverted_tree(&self, target_key: &str) -> String {
        let mut output = String::new();
        let Some(idx) = self.resolve_key(target_key) else {
            return output;
        };

        let node = &self.graph[idx];
        output.push_str(&format!("{node}\n"));

        let mut visited = HashSet::new();
        visited.insert(idx);

        let dependents = self.dependents_of(idx);
        let count = dependents.len();
        for (i, (dep_idx, _)) in dependents.iter().enumerate() {
            let is_last = i == count - 1;
            self.print_inverted_subtree(&mut output, *dep_idx, "", is_last, &mut visited);
        }

        output
    }

    fn print_inverted_subtree(
        &self,
        output: &mut String,
        idx: NodeIndex,
        prefix: &str,
        is_last: bool,
        visited: &mut HashSet<NodeIndex>,
    ) {
        let connector = if is_last { "└── " } else { "├── " };
        let node = &self.graph[idx];
        output.push_str(&format!("{prefix}{connector}{node}\n"));

        if !visited.insert(idx) {
            return;
        }

        let child_prefix = format!("{prefix}{}", if is_last { "    " } else { "│   " });
        let dependents = self.dependents_of(idx);
        let count = dependents.len();
        for (i, (dep_idx, _)) in dependents.iter().enumerate() {
            let is_last = i == count - 1;
            self.print_inverted_subtree(output, *dep_idx, &child_prefix, is_last, visited);
        }

        visited.remove(&idx);
    }

    /// Print a full inverted tree showing every node and what depends on it.
    pub fn print_full_inverted_tree(&self) -> String {
        let mut output = String::new();
        let root = match self.root {
            Some(r) => r,
            None => return output,
        };

        // Collect all leaf/non-root nodes and show their reverse chains
        let mut nodes: Vec<(NodeIndex, &ResolvedNode)> = self
            .graph
            .node_indices()
            .filter(|&idx| idx != root)
            .map(|idx| (idx, &self.graph[idx]))
            .collect();
        nodes.sort_by_key(|a| a.1.key());

        for (idx, node) in &nodes {
            let dependents = self.dependents_of(*idx);
            if dependents.is_empty() {
                continue;
            }
            output.push_str(&format!("{node}\n"));
            let count = dependents.len();
            for (i, (dep_idx, _)) in dependents.iter().enumerate() {
                let is_last = i == count - 1;
                let connector = if is_last { "└── " } else { "├── " };
                let dep_node = &self.graph[*dep_idx];
                output.push_str(&format!("{connector}{dep_node}\n"));
            }
            output.push('\n');
        }

        output
    }
}

/// One rendering of the tree: what it has written and where it has been.
struct Printer<'a> {
    graph: &'a DependencyGraph,
    output: String,
    /// The nodes on the path from the root, which is what stops a cycle from
    /// rendering forever. A node leaves it again once its subtree is done, so
    /// a diamond still renders under both of its parents.
    path: HashSet<NodeIndex>,
    /// `None` renders every level.
    max_depth: Option<usize>,
}

/// One node's place in the rendering.
struct Branch<'a> {
    idx: NodeIndex,
    prefix: &'a str,
    /// The last child of its parent, which decides both the glyph and whether
    /// the children's prefix continues the vertical line.
    is_last: bool,
    depth: usize,
}

impl<'a> Printer<'a> {
    fn new(graph: &'a DependencyGraph, max_depth: Option<usize>) -> Self {
        Self {
            graph,
            output: String::new(),
            path: HashSet::new(),
            max_depth,
        }
    }

    fn tree(mut self, root: NodeIndex) -> String {
        self.output.push_str(&format!("{}\n", self.graph.graph[root]));
        self.path.insert(root);

        let sections = self.sections(root);
        // A single `[dependencies]` section is what the tree looks like by
        // default, and labelling the only group there is says nothing.
        let labelled = sections.len() > 1 || sections.iter().any(|(label, _)| *label != "[dependencies]");
        let last_section = sections.len();

        for (n, (label, nodes)) in sections.into_iter().enumerate() {
            if labelled {
                self.output.push_str(&format!("{label}\n"));
            }
            let last_node = nodes.len();
            for (i, idx) in nodes.into_iter().enumerate() {
                self.branch(&Branch {
                    idx,
                    prefix: "",
                    is_last: i + 1 == last_node && n + 1 == last_section,
                    depth: 1,
                });
            }
        }

        self.output
    }

    /// The root's direct dependencies, grouped by the scope that declared
    /// them and in the order the manifest sections appear.
    fn sections(&self, root: NodeIndex) -> Vec<(&'static str, Vec<NodeIndex>)> {
        let mut compile = Vec::new();
        let mut test = Vec::new();
        let mut ksp = Vec::new();
        let mut kapt = Vec::new();

        for (idx, edge) in self.graph.dependencies_of(root) {
            match edge.scope.as_str() {
                "test" => test.push(idx),
                "ksp" => ksp.push(idx),
                "kapt" => kapt.push(idx),
                _ => compile.push(idx),
            }
        }

        [
            ("[dependencies]", compile),
            ("[dev-dependencies]", test),
            ("[ksp]", ksp),
            ("[kapt]", kapt),
        ]
        .into_iter()
        .filter(|(_, nodes)| !nodes.is_empty())
        .collect()
    }

    fn branch(&mut self, branch: &Branch<'_>) {
        let connector = if branch.is_last { "└── " } else { "├── " };
        self.output.push_str(&format!(
            "{}{connector}{}\n",
            branch.prefix, self.graph.graph[branch.idx]
        ));

        if self.max_depth.is_some_and(|max| branch.depth >= max) {
            return;
        }
        if !self.path.insert(branch.idx) {
            return;
        }

        let continuation = if branch.is_last { "    " } else { "│   " };
        let prefix = format!("{}{continuation}", branch.prefix);
        let children: Vec<NodeIndex> = self
            .graph
            .dependencies_of(branch.idx)
            .into_iter()
            .map(|(child, _)| child)
            .collect();
        let last = children.len();
        for (i, child) in children.into_iter().enumerate() {
            self.branch(&Branch {
                idx: child,
                prefix: &prefix,
                is_last: i + 1 == last,
                depth: branch.depth + 1,
            });
        }

        self.path.remove(&branch.idx);
    }
}
