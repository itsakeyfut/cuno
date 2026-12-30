//! Turning settings into compiler arguments. See `docs/en/specs/build.md`,
//! "Settings and flags".

mod archive;
mod clang_tools;
mod cmake;
mod compile;
mod link;
mod matrix;
pub mod response;
mod sanitize;
mod settings;

pub use archive::{
    SharedLibraryFiles, archive_args, archiver, shared_library_files, static_library_file,
};
pub(crate) use clang_tools::include_dirs;
pub use clang_tools::{ToolCommand, ToolContext, for_clang_tools};
pub use cmake::{CMakeCompiler, CMakeSanitizers, cmake_compiler};
pub use compile::{
    CompileInput, EditorView, LibraryKind, Mode, Pch, check_standard, color_args, compile_args,
    compile_flags, coverage_flags, dependency_args, editor_only_flags, editor_view,
    header_language, pch_args, test_unit_per_source,
};
pub use link::{LinkInput, Linked, library_files, library_name, link_args, links_incrementally};
pub(crate) use sanitize::shared_sanitizer_runtime;
pub use sanitize::{SanitizerRefusal, SanitizerSetup, SharedSanitizerRuntime, sanitizer_refusal};

pub use settings::{
    BuildSettings, Hardening, Lang, Linker, OptLevel, ProfileSettings, Runtime, Sanitizer,
    Sanitizers, Standard, Subsystem, Warnings, hardening_refusal,
};
