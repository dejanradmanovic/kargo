use kargo_resolver::graph::{DepEdge, DependencyGraph, ResolvedNode};

fn make_node(group: &str, artifact: &str, version: &str) -> ResolvedNode {
    ResolvedNode {
        group: group.to_string(),
        artifact: artifact.to_string(),
        version: version.to_string(),
        scope: "compile".to_string(),
    }
}

#[test]
fn add_and_find() {
    let mut g = DependencyGraph::new();
    let node = make_node("org.example", "lib", "1.0");
    let idx = g.add_node(node.clone());
    assert_eq!(g.find("org.example:lib"), Some(idx));
    assert_eq!(g.node(idx).version, "1.0");
}

#[test]
fn duplicate_add_returns_same_index() {
    let mut g = DependencyGraph::new();
    let idx1 = g.add_node(make_node("org.example", "lib", "1.0"));
    let idx2 = g.add_node(make_node("org.example", "lib", "1.0"));
    assert_eq!(idx1, idx2);
}

#[test]
fn tree_printing() {
    let mut g = DependencyGraph::new();
    let root = g.add_node(make_node("com.example", "app", "1.0"));
    g.set_root(root);

    let a = g.add_node(make_node("org.a", "a", "1.0"));
    let b = g.add_node(make_node("org.b", "b", "2.0"));
    let c = g.add_node(make_node("org.c", "c", "3.0"));

    g.add_edge(
        root,
        a,
        DepEdge {
            scope: "compile".into(),
            optional: false,
        },
    );
    g.add_edge(
        root,
        b,
        DepEdge {
            scope: "compile".into(),
            optional: false,
        },
    );
    g.add_edge(
        a,
        c,
        DepEdge {
            scope: "compile".into(),
            optional: false,
        },
    );

    let tree = g.print_tree(None);
    assert!(tree.contains("com.example:app:1.0"));
    assert!(tree.contains("org.a:a:1.0"));
    assert!(tree.contains("org.b:b:2.0"));
    assert!(tree.contains("org.c:c:3.0"));
}

#[test]
fn tree_groups_by_scope() {
    let mut g = DependencyGraph::new();
    let root = g.add_node(make_node("com.example", "app", "1.0"));
    g.set_root(root);

    let a = g.add_node(make_node("org.a", "lib", "1.0"));
    let b = g.add_node(ResolvedNode {
        group: "org.b".into(),
        artifact: "test-lib".into(),
        version: "2.0".into(),
        scope: "test".into(),
    });

    g.add_edge(
        root,
        a,
        DepEdge {
            scope: "compile".into(),
            optional: false,
        },
    );
    g.add_edge(
        root,
        b,
        DepEdge {
            scope: "test".into(),
            optional: false,
        },
    );

    let tree = g.print_tree(None);
    assert!(tree.contains("[dependencies]"));
    assert!(tree.contains("[dev-dependencies]"));
    let dep_pos = tree.find("[dependencies]").unwrap();
    let dev_pos = tree.find("[dev-dependencies]").unwrap();
    assert!(dep_pos < dev_pos);
}

#[test]
fn find_path_exists() {
    let mut g = DependencyGraph::new();
    let root = g.add_node(make_node("com.example", "app", "1.0"));
    g.set_root(root);

    let a = g.add_node(make_node("org.a", "a", "1.0"));
    let b = g.add_node(make_node("org.b", "b", "1.0"));
    g.add_edge(
        root,
        a,
        DepEdge {
            scope: "compile".into(),
            optional: false,
        },
    );
    g.add_edge(
        a,
        b,
        DepEdge {
            scope: "compile".into(),
            optional: false,
        },
    );

    let path = g.find_path("org.b:b").unwrap();
    assert_eq!(path.len(), 3);
    assert_eq!(path[0].artifact, "app");
    assert_eq!(path[1].artifact, "a");
    assert_eq!(path[2].artifact, "b");
}

#[test]
fn find_path_not_found() {
    let mut g = DependencyGraph::new();
    let root = g.add_node(make_node("com.example", "app", "1.0"));
    g.set_root(root);
    assert!(g.find_path("org.missing:lib").is_none());
}

#[test]
fn inverted_tree() {
    let mut g = DependencyGraph::new();
    let root = g.add_node(make_node("com.example", "app", "1.0"));
    g.set_root(root);
    let a = g.add_node(make_node("org.a", "a", "1.0"));
    let b = g.add_node(make_node("org.b", "b", "1.0"));
    g.add_edge(
        root,
        a,
        DepEdge {
            scope: "compile".into(),
            optional: false,
        },
    );
    g.add_edge(
        a,
        b,
        DepEdge {
            scope: "compile".into(),
            optional: false,
        },
    );

    // Inverted tree for b should show a, then root
    let inv = g.print_inverted_tree("org.b:b");
    assert!(inv.contains("org.b:b:1.0"));
    assert!(inv.contains("org.a:a:1.0"));
    assert!(inv.contains("com.example:app:1.0"));
}

#[test]
fn inverted_tree_partial_key() {
    let mut g = DependencyGraph::new();
    let root = g.add_node(make_node("com.example", "app", "1.0"));
    g.set_root(root);
    let a = g.add_node(make_node("org.a", "a", "1.0"));
    g.add_edge(
        root,
        a,
        DepEdge {
            scope: "compile".into(),
            optional: false,
        },
    );

    // Should resolve by artifact name alone
    let inv = g.print_inverted_tree("a");
    assert!(inv.contains("org.a:a:1.0"));
    assert!(inv.contains("com.example:app:1.0"));
}

#[test]
fn find_path_partial_key() {
    let mut g = DependencyGraph::new();
    let root = g.add_node(make_node("com.example", "app", "1.0"));
    g.set_root(root);
    let a = g.add_node(make_node("org.a", "my-lib", "1.0"));
    g.add_edge(
        root,
        a,
        DepEdge {
            scope: "compile".into(),
            optional: false,
        },
    );

    // Should find path using just artifact name
    let path = g.find_path("my-lib").unwrap();
    assert_eq!(path.len(), 2);
    assert_eq!(path[1].artifact, "my-lib");
}
