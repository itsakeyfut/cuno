//! Turning settings into compiler arguments. See `docs/en/specs/build.md`,
//! "Settings and flags".

mod archive;
mod clang_tools;
mod cmake;
mod compile;
mod link;
mod settings;

pub use archive::{
    SharedLibraryFiles, archive_args, archiver, shared_library_files, static_library_file,
};
pub(crate) use clang_tools::include_dirs;
pub use clang_tools::{ToolCommand, ToolContext, for_clang_tools};
pub use cmake::{CMakeCompiler, CMakeSanitizers, cmake_compiler, cmake_sanitizers};
pub use compile::{
    CompileInput, LibraryKind, Mode, Pch, asan_runtime_dir, check_standard, color_args,
    compile_args, compile_flags, coverage_flags, dependency_args, editor_only_flags,
    header_language, pch_args, sanitize_flag, unsupported_sanitizer,
};
pub use link::{LinkInput, Linked, library_files, library_name, link_args};

pub use settings::{
    BuildSettings, Lang, OptLevel, ProfileSettings, Runtime, Sanitizers, Standard, Subsystem,
    Warnings,
};
