// Compile-verified copy of the CONTRACT.md example.
fn main() {
    use ternary_flux::{FluxGraph, FluxNode, Ternary};
    let mut g = FluxGraph::new();
    g.add_node(FluxNode::new("in")); g.add_node(FluxNode::inverter("inv"));
    g.connect("in", "inv", Ternary::Positive).unwrap();
    g.add_input("in").unwrap(); g.add_output("inv").unwrap();
    assert_eq!(g.evaluate(&[("in".into(), Ternary::Positive)]).unwrap(), vec![Ternary::Negative]);
}
