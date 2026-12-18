//! The build engine: the build graph's types and their execution. A graph
//! arrives with every step's command line, inputs and outputs as values;
//! this crate runs the steps in parallel, records what decides whether a
//! step is up to date, and reads the headers a compiler reports. It knows
//! neither `Cuno.toml` nor the kinds of compiler: it depends on `cuno-core`
//! alone, so it cannot (`docs/en/specs/architecture.md`, "Dependencies
//! between crates").

pub mod deps;
pub mod exec;
pub mod graph;
pub mod state;
