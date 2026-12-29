//! Planning the build graph from the settings, the sources and the
//! toolchain, and `compile_commands.json`. Running the graph and deciding
//! what is up to date belong to `cuno-engine`.
//!
//! See `docs/en/specs/build.md`.

mod ascii;
mod beside;
pub mod bundled;
pub mod checked;
mod compdb;
mod error;
mod graph;
mod input;
pub mod layout;
pub mod metadata;
pub mod pipeline;
mod preflight;
mod progress;
mod recipe;
mod rules;
pub mod sources;
pub mod toolchain;

// The engine's modules under this crate's paths: `crate::state` and
// `crate::deps` read as before in the planner, and `cuno_build::exec` keeps
// the spawner cuno-cli passes to a build. They are `cuno-engine`'s, not this
// crate's.
pub use cuno_engine::exec;
use cuno_engine::{deps, state};

pub use error::BuildError;
/// The settings an editor's view of a package is compiled with, which
/// `cuno ide vs` gives IntelliSense as `compile_commands.json` gives
/// clangd (`docs/en/specs/commands.md`, "`cuno ide vs`").
pub use input::{CompileSettings, editor_settings};
