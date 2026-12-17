//! Building and executing the build graph, change detection, and
//! `compile_commands.json`.
//!
//! See `docs/en/specs/build.md`.

mod ascii;
mod beside;
pub mod bundled;
mod compdb;
mod deps;
mod error;
pub mod exec;
mod graph;
mod input;
pub mod layout;
pub mod pipeline;
mod recipe;
mod rules;
pub mod sources;
mod state;
pub mod toolchain;

pub use error::BuildError;
/// The settings an editor's view of a package is compiled with, which
/// `cuno ide vs` gives IntelliSense as `compile_commands.json` gives
/// clangd (`docs/en/specs/commands.md`, "`cuno ide vs`").
pub use input::{CompileSettings, editor_settings};
