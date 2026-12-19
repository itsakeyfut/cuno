//! The rules a tool reads a response file with: how a long command line
//! passed in a file is quoted (`docs/en/specs/build.md`, "Response files").
//! `cuno-toolchain` decides which rules each compiler's tools take, and
//! `cuno-engine` writes the file by them
//! (`docs/en/specs/architecture.md`, "What goes in `cuno-core`"). `cuno ide
//! vs` quotes IntelliSense's options by Windows' rules too.

/// The rules a tool reads a response file with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quoting {
    /// Windows' command-line rules: MSVC's tools, clang-cl and `llvm-lib`.
    Windows,
    /// GNU's: GCC, clang (on Windows too) and `ar`.
    Gnu,
}

/// `arg` quoted so that Windows' command-line rules read it back unchanged:
/// as it is when it holds no space, tab or quote, else in quotes, with a
/// quote and the backslashes before it each escaped with a backslash.
pub fn windows_quoted(arg: &[u16], out: &mut Vec<u16>) {
    let [quote, backslash, space, tab] = (*b"\"\\ \t").map(u16::from);
    if !arg.is_empty() && !arg.iter().any(|&c| c == quote || c == space || c == tab) {
        out.extend_from_slice(arg);
        return;
    }
    out.push(quote);
    let mut backslashes = 0;
    for &c in arg {
        if c == backslash {
            backslashes += 1;
            continue;
        }
        // Backslashes are literal unless a quote follows.
        let doubled = if c == quote {
            backslashes * 2 + 1
        } else {
            backslashes
        };
        out.extend(std::iter::repeat_n(backslash, doubled));
        out.push(c);
        backslashes = 0;
    }
    // Trailing backslashes are doubled before the closing quote, so none
    // of them escapes it.
    out.extend(std::iter::repeat_n(backslash, backslashes * 2));
    out.push(quote);
}
