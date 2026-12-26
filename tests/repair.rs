use ternary_flux::*;

const V: [Ternary; 3] = [Ternary::Negative, Ternary::Zero, Ternary::Positive];

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.0 >> 33) % n
    }
    fn trit(&mut self) -> Ternary {
        V[self.below(3) as usize]
    }
}

/// Recursive evaluation straight from the definition.
fn plain(g: &FluxGraph, id: &str, inputs: &[(String, Ternary)]) -> Ternary {
    let mut sum = 0i64;
    for (name, v) in inputs {
        if name == id {
            sum += v.to_i8() as i64;
        }
    }
    for e in g.edges.iter().filter(|e| e.to == id) {
        sum += (plain(g, &e.from, inputs).to_i8() * e.weight.to_i8()) as i64;
    }
    g.nodes[id].transform[(sum.signum() + 1) as usize]
}

#[test]
fn both_evaluators_match_the_definition_on_random_graphs() {
    let mut r = Rng(3);
    for _ in 0..500 {
        let n = 1 + r.below(6);
        let mut g = FluxGraph::new();
        let mut inputs = Vec::new();
        for i in 0..n {
            let id = format!("n{i}");
            g.add_node(FluxNode::with_transform(&id, r.trit(), r.trit(), r.trit()));
            g.add_output(&id).unwrap();
            for j in 0..i {
                if r.below(2) == 0 {
                    g.connect(&format!("n{j}"), &id, r.trit()).unwrap();
                }
            }
            if r.below(2) == 0 {
                inputs.push((id, r.trit()));
            }
        }
        let expect: Vec<Ternary> = g.outputs.iter().map(|o| plain(&g, o, &inputs)).collect();
        let compiled = FluxCompiler::compile(&g).unwrap();
        let mut nodes = g.nodes.clone();
        let run = FluxCompiler::execute(&compiled, &mut nodes, &inputs);
        assert_eq!(run.as_ref(), Ok(&expect));
        assert_eq!(g.evaluate(&inputs), Ok(expect));
    }
}

#[test]
fn bad_graphs_and_inputs_are_errors() {
    let mut g = FluxGraph::new();
    g.add_node(FluxNode::new("a"));
    assert!(g.connect("nope", "a", Ternary::Positive).is_err());
    assert!(g.add_output("nope").is_err());
    let twice = [
        ("a".to_string(), Ternary::Positive),
        ("a".to_string(), Ternary::Zero),
    ];
    assert!(g.evaluate(&twice).is_err());
    assert!(g.evaluate(&[("b".to_string(), Ternary::Zero)]).is_err());
    g.edges.push(FluxEdge::new("a", "gone", Ternary::Zero));
    assert!(g.evaluate(&[]).is_err());
    assert_eq!(g.topological_order(), None);
    g.edges = vec![FluxEdge::new("a", "a", Ternary::Positive)];
    assert_eq!(g.evaluate(&[]), Err(FluxError::Cycle));
}

#[test]
fn large_fan_in_does_not_overflow() {
    let v = vec![Ternary::Positive; 1000];
    assert_eq!(
        FluxBalancer::balance_outputs(&v, 1),
        Ok(vec![Ternary::Positive])
    );
    assert!(!FluxBalancer::is_balanced(&v));
    assert_eq!(FluxBalancer::conservation_error(&v, &[]), 1);
    assert!(FluxBalancer::balance_outputs(&v, usize::MAX).is_err());
}

#[test]
fn observer_keeps_edges_apart_and_reports_ties() {
    let mut o = FluxObserver::new(0.5);
    o.observe("a->b", "c", Ternary::Positive);
    o.observe("a", "b->c", Ternary::Negative);
    assert_eq!(o.history("a->b", "c"), [Ternary::Positive]);
    o.observe("x", "y", Ternary::Positive);
    o.observe("x", "y", Ternary::Negative);
    assert_eq!(o.dominant_value("x", "y"), None);
    o.anomaly_threshold = f64::NAN;
    assert!(o.detect_anomalies("x", "y").is_err());
}
