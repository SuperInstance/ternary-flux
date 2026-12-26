#![forbid(unsafe_code)]

//! Flux/state-flow engine for tracking ternary value propagation.
//!
//! Provides `FluxGraph` (directed graph of value flow), `FluxNode` (transforms
//! inputs to outputs), `FluxEdge` (weighted ternary connection), `FluxObserver`
//! (monitors flow rates and detects anomalies), `FluxBalancer` (redistributes
//! flow for conservation), and `FluxCompiler` (compiles flux graphs to
//! efficient runtime execution plans).

use std::collections::{BTreeMap, HashMap};

/// Most outputs [`FluxBalancer::balance_outputs`] will produce.
pub const MAX_OUTPUTS: usize = 1 << 24;

/// Why a graph could not be built or run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FluxError {
    /// An edge, input, output or value names a node that does not exist.
    UnknownNode(String),
    /// The graph has a cycle.
    Cycle,
    /// Two values were given for the same node.
    DuplicateInput(String),
    /// More than [`MAX_OUTPUTS`] outputs were asked for.
    TooManyOutputs(usize),
    /// The anomaly threshold is not a finite number.
    InvalidThreshold,
}

impl std::fmt::Display for FluxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownNode(id) => write!(f, "unknown node {id:?}"),
            Self::Cycle => write!(f, "the graph has a cycle"),
            Self::DuplicateInput(id) => write!(f, "two input values for node {id:?}"),
            Self::TooManyOutputs(n) => write!(f, "{n} outputs is too many"),
            Self::InvalidThreshold => write!(f, "anomaly threshold is not finite"),
        }
    }
}

impl std::error::Error for FluxError {}

/// The sign of the sum, counted wide enough that it cannot overflow.
fn total(values: impl IntoIterator<Item = Ternary>) -> i64 {
    values.into_iter().map(|t| i64::from(t.to_i8())).sum()
}

fn sign(sum: i64) -> Ternary {
    Ternary::from_i8(sum.signum() as i8)
}

// ── Ternary Value ──────────────────────────────────────────────────────────

/// A balanced ternary digit: Negative (-1), Zero (0), or Positive (+1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ternary {
    Negative,
    Zero,
    Positive,
}

impl Ternary {
    pub fn to_i8(self) -> i8 {
        match self {
            Ternary::Negative => -1,
            Ternary::Zero => 0,
            Ternary::Positive => 1,
        }
    }

    pub fn from_i8(v: i8) -> Self {
        match v {
            ..=-1 => Ternary::Negative,
            0 => Ternary::Zero,
            1.. => Ternary::Positive,
        }
    }
}

// ── Flux Node ──────────────────────────────────────────────────────────────

/// A node in the flux graph that transforms inputs to outputs.
///
/// Each node has a transform function (represented as a lookup table) that
/// maps an input ternary value to an output ternary value.
#[derive(Debug, Clone)]
pub struct FluxNode {
    pub id: String,
    /// Transform table: input → output.
    pub transform: [Ternary; 3],
    /// Current output value after evaluation.
    pub output: Option<Ternary>,
}

impl FluxNode {
    /// Create a node with an identity transform (output = input).
    pub fn new(id: &str) -> Self {
        Self {
            id: id.to_string(),
            transform: [Ternary::Negative, Ternary::Zero, Ternary::Positive],
            output: None,
        }
    }

    /// Create a node with a custom transform.
    /// index 0 = Negative input, 1 = Zero input, 2 = Positive input.
    pub fn with_transform(id: &str, neg_out: Ternary, zero_out: Ternary, pos_out: Ternary) -> Self {
        Self {
            id: id.to_string(),
            transform: [neg_out, zero_out, pos_out],
            output: None,
        }
    }

    /// Create an inverter node: negates the input.
    pub fn inverter(id: &str) -> Self {
        Self::with_transform(id, Ternary::Positive, Ternary::Zero, Ternary::Negative)
    }

    /// Create a constant node: always outputs the same value regardless of input.
    pub fn constant(id: &str, value: Ternary) -> Self {
        Self::with_transform(id, value, value, value)
    }

    /// Evaluate this node given an input value.
    pub fn evaluate(&mut self, input: Ternary) -> Ternary {
        let output = match input {
            Ternary::Negative => self.transform[0],
            Ternary::Zero => self.transform[1],
            Ternary::Positive => self.transform[2],
        };
        self.output = Some(output);
        output
    }
}

// ── Flux Edge ──────────────────────────────────────────────────────────────

/// A weighted ternary connection between two nodes.
///
/// The weight modulates the flow: it multiplies (ternary-multiply) the value
/// passing through. Weight Zero blocks flow entirely.
#[derive(Debug, Clone)]
pub struct FluxEdge {
    pub from: String,
    pub to: String,
    pub weight: Ternary,
}

impl FluxEdge {
    pub fn new(from: &str, to: &str, weight: Ternary) -> Self {
        Self {
            from: from.to_string(),
            to: to.to_string(),
            weight,
        }
    }

    /// Apply the weight to a value: ternary multiplication.
    pub fn apply_weight(&self, value: Ternary) -> Ternary {
        ternary_multiply(value, self.weight)
    }
}

/// Ternary multiplication: standard sign rules.
fn ternary_multiply(a: Ternary, b: Ternary) -> Ternary {
    match (a, b) {
        (Ternary::Zero, _) | (_, Ternary::Zero) => Ternary::Zero,
        (Ternary::Positive, b) => b,
        (a, Ternary::Positive) => a,
        (Ternary::Negative, Ternary::Negative) => Ternary::Positive,
    }
}

// ── Flux Graph ─────────────────────────────────────────────────────────────

/// A directed graph of value flow.
///
/// Nodes transform values; edges carry values with weights. The graph can
/// be evaluated to propagate values from inputs to outputs.
#[derive(Debug, Clone)]
pub struct FluxGraph {
    pub nodes: HashMap<String, FluxNode>,
    pub edges: Vec<FluxEdge>,
    /// Input node IDs.
    pub inputs: Vec<String>,
    /// Output node IDs.
    pub outputs: Vec<String>,
}

impl Default for FluxGraph {
    fn default() -> Self {
        Self::new()
    }
}

impl FluxGraph {
    pub fn new() -> Self {
        Self {
            nodes: HashMap::new(),
            edges: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
        }
    }

    /// Add a node to the graph.
    pub fn add_node(&mut self, node: FluxNode) {
        self.nodes.insert(node.id.clone(), node);
    }

    pub fn connect(&mut self, from: &str, to: &str, weight: Ternary) -> Result<(), FluxError> {
        self.known(from)?;
        self.known(to)?;
        self.edges.push(FluxEdge::new(from, to, weight));
        Ok(())
    }

    /// Mark a node as an external input.
    pub fn add_input(&mut self, node_id: &str) -> Result<(), FluxError> {
        self.known(node_id)?;
        if !self.inputs.iter().any(|i| i == node_id) {
            self.inputs.push(node_id.to_string());
        }
        Ok(())
    }

    /// Mark a node as an output.
    pub fn add_output(&mut self, node_id: &str) -> Result<(), FluxError> {
        self.known(node_id)?;
        if !self.outputs.iter().any(|i| i == node_id) {
            self.outputs.push(node_id.to_string());
        }
        Ok(())
    }

    fn known(&self, id: &str) -> Result<(), FluxError> {
        if self.nodes.contains_key(id) {
            Ok(())
        } else {
            Err(FluxError::UnknownNode(id.to_string()))
        }
    }

    /// The fields are public, so check every reference again before running.
    fn check(&self) -> Result<(), FluxError> {
        for edge in &self.edges {
            self.known(&edge.from)?;
            self.known(&edge.to)?;
        }
        for id in self.inputs.iter().chain(&self.outputs) {
            self.known(id)?;
        }
        Ok(())
    }

    /// Get incoming edges for a node.
    pub fn incoming_edges(&self, node_id: &str) -> Vec<&FluxEdge> {
        self.edges.iter().filter(|e| e.to == node_id).collect()
    }

    /// Get outgoing edges for a node.
    pub fn outgoing_edges(&self, node_id: &str) -> Vec<&FluxEdge> {
        self.edges.iter().filter(|e| e.from == node_id).collect()
    }

    /// Node ids with every source before its targets. `None` if the graph has
    /// a cycle or an edge names a node that does not exist.
    pub fn topological_order(&self) -> Option<Vec<String>> {
        let mut in_degree: BTreeMap<&str, usize> =
            self.nodes.keys().map(|id| (id.as_str(), 0)).collect();
        let mut targets: HashMap<&str, Vec<&str>> = HashMap::new();
        for edge in &self.edges {
            if !in_degree.contains_key(edge.from.as_str()) {
                return None;
            }
            *in_degree.get_mut(edge.to.as_str())? += 1;
            targets.entry(&edge.from).or_default().push(&edge.to);
        }
        let mut queue: Vec<&str> = in_degree
            .iter()
            .filter(|(_, &deg)| deg == 0)
            .map(|(&id, _)| id)
            .collect();
        let mut order = Vec::new();
        while let Some(id) = queue.pop() {
            order.push(id.to_string());
            for &to in targets.get(id).into_iter().flatten() {
                let deg = in_degree.get_mut(to)?;
                *deg -= 1;
                if *deg == 0 {
                    queue.push(to);
                }
            }
        }
        (order.len() == self.nodes.len()).then_some(order)
    }

    /// Run the graph once and return the value of each output, in the order
    /// they were added. Same rules as [`FluxCompiler::execute`].
    ///
    /// A node's input is the sign of the sum of its external value, if one is
    /// given, and its weighted incoming values. With neither, it is zero.
    pub fn evaluate(
        &mut self,
        input_values: &[(String, Ternary)],
    ) -> Result<Vec<Ternary>, FluxError> {
        let compiled = FluxCompiler::compile(self)?;
        FluxCompiler::execute(&compiled, &mut self.nodes, input_values)
    }

    /// Number of nodes.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Number of edges.
    pub fn edge_count(&self) -> usize {
        self.edges.len()
    }
}

// ── Flux Observer ──────────────────────────────────────────────────────────

/// Monitors flow rates and detects anomalies in a flux graph.
///
/// Tracks the values that flow through each edge over multiple evaluations
/// and can detect unusual patterns.
#[derive(Debug, Clone)]
pub struct FluxObserver {
    /// Edge ID ("from->to") → history of values observed.
    flow_history: HashMap<(String, String), Vec<Ternary>>,
    /// Anomaly threshold: if a value differs from the majority more than this fraction.
    pub anomaly_threshold: f64,
}

impl FluxObserver {
    pub fn new(anomaly_threshold: f64) -> Self {
        Self {
            flow_history: HashMap::new(),
            anomaly_threshold,
        }
    }

    /// Record a value seen on the edge from `from` to `to`.
    pub fn observe(&mut self, from: &str, to: &str, value: Ternary) {
        let key = (from.to_string(), to.to_string());
        self.flow_history.entry(key).or_default().push(value);
    }

    /// Everything recorded for one edge.
    pub fn history(&self, from: &str, to: &str) -> &[Ternary] {
        let key = (from.to_string(), to.to_string());
        self.flow_history.get(&key).map_or(&[], Vec::as_slice)
    }

    /// Counts of negative, zero and positive on one edge.
    fn counts(&self, from: &str, to: &str) -> [usize; 3] {
        let mut counts = [0; 3];
        for v in self.history(from, to) {
            counts[(v.to_i8() + 1) as usize] += 1;
        }
        counts
    }

    /// Values whose share of the history is above zero but below the
    /// threshold, in the order negative, zero, positive.
    pub fn detect_anomalies(&self, from: &str, to: &str) -> Result<Vec<Ternary>, FluxError> {
        if !self.anomaly_threshold.is_finite() {
            return Err(FluxError::InvalidThreshold);
        }
        let total = self.history(from, to).len() as f64;
        Ok((-1i8..=1)
            .zip(self.counts(from, to))
            .filter(|&(_, c)| c > 0 && (c as f64 / total) < self.anomaly_threshold)
            .map(|(v, _)| Ternary::from_i8(v))
            .collect())
    }

    /// The most frequent value, or `None` if there is no history or two values
    /// tie for first place.
    pub fn dominant_value(&self, from: &str, to: &str) -> Option<Ternary> {
        let counts = self.counts(from, to);
        let best = *counts.iter().max()?;
        let mut leaders = (-1i8..=1).zip(counts).filter(|&(_, c)| c == best);
        let (value, _) = leaders.next()?;
        (best > 0 && leaders.next().is_none()).then(|| Ternary::from_i8(value))
    }

    /// Total observations across all edges.
    pub fn total_observations(&self) -> usize {
        self.flow_history.values().map(|h| h.len()).sum()
    }
}

// ── Flux Balancer ──────────────────────────────────────────────────────────

/// Redistributes flow to maintain conservation across the graph.
///
/// Ensures that the sum of outputs equals the sum of inputs (in ternary
/// arithmetic) for each node.
#[derive(Debug, Clone)]
pub struct FluxBalancer;

impl Default for FluxBalancer {
    fn default() -> Self {
        Self::new()
    }
}

impl FluxBalancer {
    pub fn new() -> Self {
        Self
    }

    /// Give every output the sign of the sum of the inputs. This keeps the
    /// sign, not the sum.
    pub fn balance_outputs(
        inputs: &[Ternary],
        output_count: usize,
    ) -> Result<Vec<Ternary>, FluxError> {
        if output_count > MAX_OUTPUTS {
            return Err(FluxError::TooManyOutputs(output_count));
        }
        Ok(vec![sign(total(inputs.iter().copied())); output_count])
    }

    /// The sign of (sum of inputs − sum of outputs).
    pub fn conservation_error(inputs: &[Ternary], outputs: &[Ternary]) -> i8 {
        (total(inputs.iter().copied()) - total(outputs.iter().copied())).signum() as i8
    }

    /// True if the values sum to zero.
    pub fn is_balanced(values: &[Ternary]) -> bool {
        total(values.iter().copied()) == 0
    }
}

// ── Flux Compiler ──────────────────────────────────────────────────────────

/// Compiles a flux graph to an efficient runtime execution plan.
///
/// Produces a flat list of (node_id, input_source_edges) in topological order
/// that can be executed sequentially without graph traversal.
#[derive(Debug, Clone)]
pub struct ExecutionStep {
    pub node_id: String,
    /// (source_node_id, weight) for each input.
    pub inputs: Vec<(String, Ternary)>,
}

#[derive(Debug, Clone)]
pub struct CompiledFlux {
    pub steps: Vec<ExecutionStep>,
    pub input_ids: Vec<String>,
    pub output_ids: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct FluxCompiler;

impl Default for FluxCompiler {
    fn default() -> Self {
        Self::new()
    }
}

impl FluxCompiler {
    pub fn new() -> Self {
        Self
    }
    /// Compile a graph into an execution plan.
    pub fn compile(graph: &FluxGraph) -> Result<CompiledFlux, FluxError> {
        graph.check()?;
        let order = graph.topological_order().ok_or(FluxError::Cycle)?;
        let mut incoming: HashMap<&str, Vec<(String, Ternary)>> = HashMap::new();
        for edge in &graph.edges {
            let list = incoming.entry(&edge.to).or_default();
            list.push((edge.from.clone(), edge.weight));
        }
        let steps = order
            .into_iter()
            .map(|node_id| {
                let inputs = incoming.remove(node_id.as_str()).unwrap_or_default();
                ExecutionStep { node_id, inputs }
            })
            .collect();
        Ok(CompiledFlux {
            steps,
            input_ids: graph.inputs.clone(),
            output_ids: graph.outputs.clone(),
        })
    }

    /// Run a compiled plan with the given node table and external values.
    pub fn execute(
        compiled: &CompiledFlux,
        nodes: &mut HashMap<String, FluxNode>,
        input_values: &[(String, Ternary)],
    ) -> Result<Vec<Ternary>, FluxError> {
        let mut external: HashMap<&str, Ternary> = HashMap::new();
        for (id, value) in input_values {
            if !nodes.contains_key(id) {
                return Err(FluxError::UnknownNode(id.clone()));
            }
            if external.insert(id, *value).is_some() {
                return Err(FluxError::DuplicateInput(id.clone()));
            }
        }
        let mut values: HashMap<&str, Ternary> = HashMap::new();
        for step in &compiled.steps {
            let mut sum = external
                .get(step.node_id.as_str())
                .map_or(0, |v| i64::from(v.to_i8()));
            for (source, weight) in &step.inputs {
                let value = values
                    .get(source.as_str())
                    .ok_or_else(|| FluxError::UnknownNode(source.clone()))?;
                sum += i64::from(ternary_multiply(*value, *weight).to_i8());
            }
            let node = nodes
                .get_mut(&step.node_id)
                .ok_or_else(|| FluxError::UnknownNode(step.node_id.clone()))?;
            values.insert(&step.node_id, node.evaluate(sign(sum)));
        }
        compiled
            .output_ids
            .iter()
            .map(|id| {
                values
                    .get(id.as_str())
                    .copied()
                    .ok_or_else(|| FluxError::UnknownNode(id.clone()))
            })
            .collect()
    }
}

// ── Tests ──────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_flux_node_identity() {
        let mut node = FluxNode::new("n1");
        assert_eq!(node.evaluate(Ternary::Positive), Ternary::Positive);
        assert_eq!(node.evaluate(Ternary::Negative), Ternary::Negative);
    }

    #[test]
    fn test_flux_node_inverter() {
        let mut node = FluxNode::inverter("inv1");
        assert_eq!(node.evaluate(Ternary::Positive), Ternary::Negative);
        assert_eq!(node.evaluate(Ternary::Negative), Ternary::Positive);
    }

    #[test]
    fn test_flux_node_constant() {
        let mut node = FluxNode::constant("c1", Ternary::Positive);
        assert_eq!(node.evaluate(Ternary::Negative), Ternary::Positive);
    }

    #[test]
    fn test_flux_edge_weight() {
        let edge = FluxEdge::new("a", "b", Ternary::Positive);
        assert_eq!(edge.apply_weight(Ternary::Positive), Ternary::Positive);
    }

    #[test]
    fn test_flux_edge_zero_weight_blocks() {
        let edge = FluxEdge::new("a", "b", Ternary::Zero);
        assert_eq!(edge.apply_weight(Ternary::Positive), Ternary::Zero);
    }

    #[test]
    fn test_ternary_multiply() {
        assert_eq!(
            ternary_multiply(Ternary::Negative, Ternary::Negative),
            Ternary::Positive
        );
        assert_eq!(
            ternary_multiply(Ternary::Positive, Ternary::Zero),
            Ternary::Zero
        );
        assert_eq!(
            ternary_multiply(Ternary::Negative, Ternary::Positive),
            Ternary::Negative
        );
    }

    #[test]
    fn test_flux_graph_build() {
        let mut graph = FluxGraph::new();
        graph.add_node(FluxNode::new("in"));
        graph.add_node(FluxNode::inverter("inv"));
        graph.add_node(FluxNode::new("out"));
        graph.connect("in", "inv", Ternary::Positive).unwrap();
        graph.connect("inv", "out", Ternary::Positive).unwrap();
        graph.add_input("in").unwrap();
        graph.add_output("out").unwrap();
        assert_eq!(graph.node_count(), 3);
        assert_eq!(graph.edge_count(), 2);
    }

    #[test]
    fn test_flux_graph_topological_order() {
        let mut graph = FluxGraph::new();
        graph.add_node(FluxNode::new("a"));
        graph.add_node(FluxNode::new("b"));
        graph.add_node(FluxNode::new("c"));
        graph.connect("a", "b", Ternary::Positive).unwrap();
        graph.connect("b", "c", Ternary::Positive).unwrap();
        let order = graph.topological_order().unwrap();
        let a_pos = order.iter().position(|s| s == "a").unwrap();
        let b_pos = order.iter().position(|s| s == "b").unwrap();
        let c_pos = order.iter().position(|s| s == "c").unwrap();
        assert!(a_pos < b_pos);
        assert!(b_pos < c_pos);
    }

    #[test]
    fn test_flux_graph_cycle_detection() {
        let mut graph = FluxGraph::new();
        graph.add_node(FluxNode::new("a"));
        graph.add_node(FluxNode::new("b"));
        graph.connect("a", "b", Ternary::Positive).unwrap();
        graph.connect("b", "a", Ternary::Positive).unwrap();
        assert!(graph.topological_order().is_none());
    }

    #[test]
    fn test_flux_graph_evaluate_chain() {
        let mut graph = FluxGraph::new();
        graph.add_node(FluxNode::new("in"));
        graph.add_node(FluxNode::inverter("inv"));
        graph.add_node(FluxNode::new("out"));
        graph.connect("in", "inv", Ternary::Positive).unwrap();
        graph.connect("inv", "out", Ternary::Positive).unwrap();
        graph.add_input("in").unwrap();
        graph.add_output("out").unwrap();
        let result = graph.evaluate(&[("in".to_string(), Ternary::Positive)]);
        assert_eq!(result, Ok(vec![Ternary::Negative]));
    }

    #[test]
    fn test_flux_observer_observe_and_history() {
        let mut observer = FluxObserver::new(0.3);
        observer.observe("a", "b", Ternary::Positive);
        observer.observe("a", "b", Ternary::Positive);
        observer.observe("a", "b", Ternary::Negative);
        assert_eq!(observer.history("a", "b").len(), 3);
    }

    #[test]
    fn test_flux_observer_dominant() {
        let mut observer = FluxObserver::new(0.3);
        observer.observe("a", "b", Ternary::Positive);
        observer.observe("a", "b", Ternary::Positive);
        observer.observe("a", "b", Ternary::Negative);
        assert_eq!(observer.dominant_value("a", "b"), Some(Ternary::Positive));
    }

    #[test]
    fn test_flux_observer_anomalies() {
        let mut observer = FluxObserver::new(0.4);
        observer.observe("a", "b", Ternary::Positive);
        observer.observe("a", "b", Ternary::Positive);
        observer.observe("a", "b", Ternary::Positive);
        observer.observe("a", "b", Ternary::Negative);
        let anomalies = observer.detect_anomalies("a", "b").unwrap();
        assert!(anomalies.contains(&Ternary::Negative));
    }

    #[test]
    fn test_flux_balancer_balance_outputs() {
        let outputs = FluxBalancer::balance_outputs(&[Ternary::Positive], 3).unwrap();
        assert_eq!(
            outputs,
            vec![Ternary::Positive, Ternary::Positive, Ternary::Positive]
        );
    }

    #[test]
    fn test_flux_balancer_conservation_error() {
        let inputs = vec![Ternary::Positive, Ternary::Negative];
        let outputs = vec![Ternary::Zero];
        let error = FluxBalancer::conservation_error(&inputs, &outputs);
        assert_eq!(error, 0); // (+1 + -1) - 0 = 0
    }

    #[test]
    fn test_flux_balancer_is_balanced() {
        assert!(FluxBalancer::is_balanced(&[
            Ternary::Positive,
            Ternary::Negative
        ]));
        assert!(FluxBalancer::is_balanced(&[Ternary::Zero, Ternary::Zero]));
        assert!(!FluxBalancer::is_balanced(&[Ternary::Positive]));
    }

    #[test]
    fn test_flux_compiler_compile() {
        let mut graph = FluxGraph::new();
        graph.add_node(FluxNode::new("in"));
        graph.add_node(FluxNode::inverter("inv"));
        graph.connect("in", "inv", Ternary::Positive).unwrap();
        graph.add_input("in").unwrap();
        graph.add_output("inv").unwrap();
        let compiled = FluxCompiler::compile(&graph);
        assert!(compiled.is_ok());
        assert_eq!(compiled.unwrap().steps.len(), 2);
    }

    #[test]
    fn test_flux_compiler_execute() {
        let mut graph = FluxGraph::new();
        graph.add_node(FluxNode::new("in"));
        graph.add_node(FluxNode::inverter("inv"));
        graph.connect("in", "inv", Ternary::Positive).unwrap();
        graph.add_input("in").unwrap();
        graph.add_output("inv").unwrap();
        let compiled = FluxCompiler::compile(&graph).unwrap();
        let mut nodes = graph.nodes.clone();
        let result = FluxCompiler::execute(
            &compiled,
            &mut nodes,
            &[("in".to_string(), Ternary::Positive)],
        );
        assert_eq!(result, Ok(vec![Ternary::Negative]));
    }

    #[test]
    fn test_flux_observer_total_observations() {
        let mut observer = FluxObserver::new(0.3);
        observer.observe("a", "b", Ternary::Positive);
        observer.observe("c", "d", Ternary::Negative);
        assert_eq!(observer.total_observations(), 2);
    }

    #[test]
    fn test_flux_graph_evaluate_with_zero_weight() {
        let mut graph = FluxGraph::new();
        graph.add_node(FluxNode::new("in"));
        graph.add_node(FluxNode::new("out"));
        graph.connect("in", "out", Ternary::Zero).unwrap(); // blocked
        graph.add_input("in").unwrap();
        graph.add_output("out").unwrap();
        let result = graph.evaluate(&[("in".to_string(), Ternary::Positive)]);
        assert_eq!(result, Ok(vec![Ternary::Zero]));
    }
}

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
