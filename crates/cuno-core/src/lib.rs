//! What the other cuno crates share: error classification, output, the cuno
//! home, the environment snapshot, a child program's environment, path
//! identity, starting a built program, the host operating system, the
//! scratch directory, holding a file, rewriting one, how a response
//! file is quoted and the priority a child program runs at. Nothing else
//! belongs here without a change to the spec.
//!
//! See `docs/en/specs/architecture.md`, "What goes in `cuno-core`".

pub mod child;
mod env;
mod error;
pub mod held;
mod home;
mod host;
pub mod paths;
pub mod priority;
pub mod program;
pub mod progress;
pub mod quoting;
pub mod rewrite;
pub mod scratch;
mod shell;
pub mod stat;

pub use env::{Env, NameCase};
pub use error::{CunoError, ExitClass, boxed};
pub use home::{HomeError, cuno_home, user_home};
pub use host::HostOs;
pub use shell::{
    ColorChoice, OutsideText, Shell, Style, Verbosity, colors, escaped_message, escaped_text,
    without_color,
};
