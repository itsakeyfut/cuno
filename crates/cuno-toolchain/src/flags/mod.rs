//! Turning settings into compiler arguments. See `docs/en/specs/build.md`,
//! "Settings and flags".

mod archive;
mod clang_tools;
mod cmake;
mod compile;
mod link;
pub mod response;
mod settings;

pub use archive::{
    SharedLibraryFiles, archive_args, archiver, shared_library_files, static_library_file,
};
pub(crate) use clang_tools::include_dirs;
pub use clang_tools::{ToolCommand, ToolContext, for_clang_tools};
pub use cmake::{CMakeCompiler, CMakeSanitizers, cmake_compiler, cmake_sanitizers};
pub use compile::{
    CompileInput, EditorView, LibraryKind, Mode, Pch, SanitizerRefusal, asan_runtime_dir,
    check_standard, color_args, compile_args, compile_flags, coverage_flags, dependency_args,
    editor_only_flags, editor_view, header_language, pch_args, sanitize_flag,
    sanitizer_dir_for_cmake_link, sanitizer_dir_for_driver_link, sanitizer_refusal,
    shared_sanitizer_runtime, test_unit_per_source, ubsan_cxx_needs_static_runtime,
};
pub use link::{LinkInput, Linked, library_files, library_name, link_args, links_incrementally};

pub use settings::{
    BuildSettings, Lang, Linker, OptLevel, ProfileSettings, Runtime, Sanitizer, Sanitizers,
    Standard, Subsystem, Warnings,
};
