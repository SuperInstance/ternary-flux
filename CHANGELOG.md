# Changelog

## 0.2.0

- The interpreter and the compiled plan now share one evaluation rule. Before, a source node was transformed by one and not by the other.
- Every node gets a value; `evaluate` and `execute` return `Result<Vec<Ternary>, FluxError>`.
- `connect`, `add_input`, `add_output` and `compile` report unknown nodes and cycles.
- Large fan-in no longer overflows.
- Observer histories no longer mix for ids containing `->`; a tie has no dominant value.

## 0.1.0

First release.
