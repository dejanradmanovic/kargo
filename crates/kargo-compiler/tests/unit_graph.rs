//! Unit-graph ordering: dependencies before dependents, and what an edge to an unknown unit
//! does.

mod support;

use std::path::PathBuf;

use kargo_compiler::unit_graph::UnitGraph;
use support::unit;

/// The unit names in topological order.
fn order(graph: &UnitGraph) -> Vec<String> {
    graph.topological_order().iter().map(|u| u.name.clone()).collect()
}

fn graph_of(names: &[&str]) -> UnitGraph {
    let mut graph = UnitGraph::new();
    for name in names {
        graph.add_unit(unit(name, PathBuf::from("/out").join(name)));
    }
    graph
}

#[test]
fn an_empty_graph_orders_nothing() {
    assert!(UnitGraph::new().topological_order().is_empty());
    assert!(UnitGraph::default().topological_order().is_empty());
}

#[test]
fn a_single_unit_is_its_own_order() {
    let graph = graph_of(&["main"]);

    assert_eq!(order(&graph), vec!["main".to_string()]);
}

#[test]
fn a_dependency_is_ordered_before_its_dependent() {
    let mut graph = graph_of(&["main", "ksp"]);

    graph.add_dependency("ksp", "main");

    assert_eq!(
        order(&graph),
        vec!["ksp".to_string(), "main".to_string()],
        "code generation has to run before the compilation that consumes it"
    );
}

#[test]
fn the_real_build_pipeline_orders_generation_then_main_then_test() {
    let mut graph = graph_of(&["test", "main", "kapt", "ksp"]);

    graph.add_dependency("ksp", "main");
    graph.add_dependency("kapt", "main");
    graph.add_dependency("main", "test");

    let ordered = order(&graph);

    let at = |name: &str| {
        ordered
            .iter()
            .position(|n| n == name)
            .unwrap_or_else(|| panic!("{name} is in the order: {ordered:?}"))
    };
    assert!(at("ksp") < at("main"), "{ordered:?}");
    assert!(at("kapt") < at("main"), "{ordered:?}");
    assert!(
        at("main") < at("test"),
        "tests compile against main's output: {ordered:?}"
    );
}

#[test]
fn independent_units_are_all_ordered() {
    let graph = graph_of(&["jvm", "js", "native"]);

    let mut ordered = order(&graph);
    ordered.sort();

    assert_eq!(
        ordered,
        vec!["js".to_string(), "jvm".to_string(), "native".to_string()],
        "units with no edges between them still all have to be built"
    );
}

#[test]
fn a_dependency_on_an_unknown_unit_is_ignored() {
    let mut graph = graph_of(&["main"]);

    // Declaring an edge to a unit that was never added must not panic or drop
    // the unit that does exist.
    graph.add_dependency("never-added", "main");
    graph.add_dependency("main", "also-never-added");

    assert_eq!(order(&graph), vec!["main".to_string()]);
}

#[test]
fn the_ordered_units_carry_their_own_configuration() {
    let mut graph = UnitGraph::new();
    let mut ksp = unit("ksp", PathBuf::from("/out/ksp"));
    ksp.compiler_args = vec!["-Xallow-no-source-files".into()];
    graph.add_unit(ksp);

    let ordered = graph.topological_order();

    assert_eq!(
        ordered.first().map(|u| u.compiler_args.as_slice()),
        Some(["-Xallow-no-source-files".to_string()].as_slice()),
        "the graph hands back the units themselves, not just their names"
    );
}
