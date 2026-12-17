//! Finding an installed system library (`system = true`): where it is, as
//! its recipe's `[system]` says, and its version
//! (`docs/en/specs/dependencies.md`, "System libraries (Vulkan SDK, etc.)").

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cuno_core::Env;

use crate::recipe;

/// Where `name` is installed, as `system` says to find it with `env` on
/// `host`, and its version, read as `system` says; or the error and its
/// help (`dependencies.md`, "System libraries (Vulkan SDK, etc.)"). On
/// Linux an unset variable means `/usr`, where a distribution's packages
/// install.
pub(crate) fn installed(
    name: &str,
    system: &recipe::System,
    env: &Env,
    cwd: &Path,
    host: cuno_core::HostOs,
) -> Result<Installed, (String, String)> {
    installed_in(name, system, env, cwd, host, Path::new("/usr"))
}

/// An installation found for `system = true`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Installed {
    /// Where it is.
    pub(crate) root: PathBuf,
    /// Its version.
    pub(crate) version: semver::Version,
    /// The header directory its dependents compile with: none for a
    /// distribution's `include`, which the compiler searches already and
    /// where `-isystem` would put the C library's headers before the C++
    /// library's own, breaking its `#include_next` (`dependencies.md`,
    /// "System libraries (Vulkan SDK, etc.)").
    pub(crate) headers: Option<PathBuf>,
    /// Where its libraries are looked for: the recipe's `lib`, and under a
    /// distribution's root also the directories distributions put them
    /// in, those that exist, so that the build record compares the
    /// library wherever it is (`dependencies.md`, "System libraries
    /// (Vulkan SDK, etc.)").
    pub(crate) lib_dirs: Vec<PathBuf>,
    /// Where its libraries are loaded from at run time: the recipe's `lib`
    /// when a variable named the root; none under a distribution's root,
    /// which the system searches already (`dependencies.md`, "System
    /// libraries (Vulkan SDK, etc.)").
    pub(crate) run_dirs: Vec<PathBuf>,
}

/// The library directories a distribution uses beside `lib`: Debian's and
/// Ubuntu's, then Fedora's and others'.
const DISTRIBUTION_LIB_DIRS: [&str; 2] = ["lib/x86_64-linux-gnu", "lib64"];

/// [`installed`], with `distribution` the root of a distribution's
/// packages: `/usr`, except in tests.
fn installed_in(
    name: &str,
    system: &recipe::System,
    env: &Env,
    cwd: &Path,
    host: cuno_core::HostOs,
    distribution: &Path,
) -> Result<Installed, (String, String)> {
    let variable = &system.env;
    let help = || format!("install {name}, or set {variable} to where it is");
    let named = env.get(variable).filter(|v| !v.is_empty());
    let root = match named {
        Some(root) => {
            // A relative path is taken from where cuno was run, since the
            // compiles do not run there. One that depends on the current drive
            // is refused, as every other such path is (`dependencies.md`,
            // "System libraries (Vulkan SDK, etc.)").
            let value = Path::new(root);
            let joined = cuno_manifest::resolve_path(value, cwd).map_err(|_| {
                (
                    format!(
                        "{variable} is `{}`, which depends on the current drive",
                        value.display()
                    ),
                    format!(
                        "set {variable} to an absolute path, or a path relative to the current directory"
                    ),
                )
            })?;
            let root = cuno_core::paths::lexical(&joined);
            if !root.is_dir() {
                return Err((
                    format!(
                        "`{name}` is to be the installed one, but {variable} names {}, which does not exist",
                        root.display()
                    ),
                    help(),
                ));
            }
            root
        }
        None => match host {
            cuno_core::HostOs::Linux => distribution.to_path_buf(),
            // macOS has no system location for them, and Homebrew's is not
            // treated as one (`dependencies.md`, "System libraries
            // (Vulkan SDK, etc.)").
            cuno_core::HostOs::Windows | cuno_core::HostOs::Macos | cuno_core::HostOs::Other(_) => {
                return Err((
                    format!("`{name}` is to be the installed one, but {variable} is not set"),
                    help(),
                ));
            }
        },
    };
    // Checked before the version, which is read from a header in the
    // header directory.
    for dir in [&system.include, &system.lib] {
        if !root.join(dir).is_dir() {
            return Err((
                format!("the installed `{name}` at {} has no {dir}", root.display()),
                format!("set {variable} to where {name} is installed"),
            ));
        }
    }
    let (read, from) = match &system.version {
        recipe::VersionFrom::Directory => (
            cuno_core::paths::lexical(&root)
                .file_name()
                .and_then(|n| version_in(&n.to_string_lossy())),
            root.clone(),
        ),
        recipe::VersionFrom::Header {
            header,
            name: macro_name,
        } => {
            let file = root.join(&system.include).join(header);
            match std::fs::read(&file) {
                Ok(text) => (
                    header_version(&String::from_utf8_lossy(&text), macro_name),
                    file,
                ),
                // Not installed, or not where the variable says.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    return Err((
                        format!(
                            "cannot read the version of the installed `{name}` from {}",
                            file.display()
                        ),
                        help(),
                    ));
                }
                Err(_) => (None, file),
            }
        }
    };
    let version = read.ok_or_else(|| {
        (
            format!(
                "cannot read the version of the installed `{name}` from {}",
                from.display()
            ),
            String::new(),
        )
    })?;
    let headers = root.join(&system.include);
    let headers =
        (cuno_core::paths::lexical(&headers) != distribution.join("include")).then_some(headers);
    let mut lib_dirs = vec![root.join(&system.lib)];
    let run_dirs = if named.is_some() {
        lib_dirs.clone()
    } else {
        Vec::new()
    };
    if named.is_none() {
        for dir in DISTRIBUTION_LIB_DIRS.map(|dir| root.join(dir)) {
            // A recipe's `lib` may already be one of them.
            if dir.is_dir() && !lib_dirs.contains(&dir) {
                lib_dirs.push(dir);
            }
        }
    }
    Ok(Installed {
        root,
        version,
        headers,
        lib_dirs,
        run_dirs,
    })
}

/// The version `text` gives: its first three parts, of three or more
/// separated by `.`, each digits alone, with no sign or letter.
fn version_in(text: &str) -> Option<semver::Version> {
    let parts: Vec<&str> = text.split('.').collect();
    let digits = |p: &&str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    if parts.len() < 3 || !parts.iter().all(digits) {
        return None;
    }
    let number = |p: &str| p.parse::<u64>().ok();
    Some(semver::Version::new(
        number(parts[0])?,
        number(parts[1])?,
        number(parts[2])?,
    ))
}

/// The version the macro `name` defines in the header `text`: a string
/// like `"1.4.341"`, or a call like `VK_MAKE_API_VERSION(0, 1, 4, X)`
/// whose last three arguments are the version, where an argument that is
/// a macro stands for the number that header defines it as
/// (`dependencies.md`, "System libraries (Vulkan SDK, etc.)"). A
/// `#define` in a comment is not read. A macro defined more than once
/// (under `#if` and `#else`, or again after `#undef`) has no single
/// value, so none of its definitions is used.
fn header_version(text: &str, name: &str) -> Option<semver::Version> {
    let text = without_comments(text);
    // Each object-like `#define`, its value; `None` for a name defined
    // more than once.
    let mut defines: BTreeMap<&str, Option<&str>> = BTreeMap::new();
    for line in text.lines() {
        let Some(rest) = line.trim_start().strip_prefix('#') else {
            continue;
        };
        let Some(rest) = rest.trim_start().strip_prefix("define") else {
            continue;
        };
        if !rest.starts_with([' ', '\t']) {
            continue;
        }
        let rest = rest.trim_start();
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        let (macro_name, value) = rest.split_at(end);
        // A function-like macro is not a value.
        if macro_name.is_empty() || value.starts_with('(') {
            continue;
        }
        defines
            .entry(macro_name)
            .and_modify(|v| *v = None)
            .or_insert(Some(value.trim()));
    }
    let defined = |name: &str| defines.get(name).copied().flatten();
    let value = defined(name)?;
    if let Some(quoted) = value.strip_prefix('"') {
        return version_in(quoted.strip_suffix('"')?);
    }
    // NAME(variant, major, minor, patch).
    let open = value.find('(')?;
    if !recipe::is_identifier(value[..open].trim_end()) {
        return None;
    }
    let arguments = value[open + 1..].strip_suffix(')')?;
    let numbers: Vec<u64> = arguments
        .split(',')
        .map(|a| {
            let a = a.trim();
            number(if recipe::is_identifier(a) {
                defined(a)?
            } else {
                a
            })
        })
        .collect::<Option<_>>()?;
    let [_, major, minor, patch] = numbers[..] else {
        return None;
    };
    Some(semver::Version::new(major, minor, patch))
}

/// The decimal number `text` writes, as C does: digits, with a `U`, `L`,
/// `UL` or `ULL` suffix in either case, in at most one pair of
/// parentheses.
fn number(text: &str) -> Option<u64> {
    let text = text.trim();
    let text = match text.strip_prefix('(') {
        Some(inner) => inner.strip_suffix(')')?.trim(),
        None => text,
    };
    let upper = text.to_ascii_uppercase();
    let suffix = ["ULL", "UL", "U", "L"]
        .into_iter()
        .find(|s| upper.ends_with(s))
        .map_or(0, str::len);
    let digits = &text[..text.len() - suffix];
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| digits.parse().ok())
        .flatten()
}

/// `text` with its continued lines joined and its comments gone, each
/// replaced by one space as the preprocessor does, so that a `#define` in
/// a comment is not read and one split over lines is; a `//` or `/*` in
/// a string or a character is kept.
fn without_comments(text: &str) -> String {
    let joined = text.replace("\\\r\n", "").replace("\\\n", "");
    let mut out = String::with_capacity(joined.len());
    let mut chars = joined.chars().peekable();
    // The quote of the string or character being read.
    let mut quoted: Option<char> = None;
    while let Some(c) = chars.next() {
        if let Some(quote) = quoted {
            out.push(c);
            if c == '\\' {
                out.extend(chars.next());
            } else if c == quote || c == '\n' {
                quoted = None;
            }
            continue;
        }
        match (c, chars.peek()) {
            ('/', Some('*')) => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
                out.push(' ');
            }
            ('/', Some('/')) => while chars.next_if(|&c| c != '\n').is_some() {},
            ('"' | '\'', _) => {
                quoted = Some(c);
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An installed library's version is the first three parts of its
    /// directory's name, each digits alone; a relative variable is read
    /// from where cuno runs; the installation needs its header and library
    /// directories (`dependencies.md`, "System libraries (Vulkan SDK,
    /// etc.)").
    ///
    /// Mutations:
    /// - take fewer than three parts
    /// - accept a sign or a letter
    /// - read a relative variable as it is
    /// - skip the directories' check
    /// - join a drive-relative variable to the current directory
    ///
    /// Each makes this test fail.
    #[test]
    fn an_installation_s_version_is_its_directory_s_name() {
        let dir = tempfile::tempdir().unwrap();
        let system = recipe::System {
            env: "SDK".to_owned(),
            include: "Include".to_owned(),
            lib: "Lib".to_owned(),
            version: recipe::VersionFrom::Directory,
            links: vec!["sdk".to_owned()],
        };
        let install = |name: &str| {
            let root = dir.path().join(name);
            std::fs::create_dir_all(root.join("Include")).unwrap();
            std::fs::create_dir_all(root.join("Lib")).unwrap();
            root
        };
        let at = |value: &str, cwd: &Path| {
            let env = Env::from_pairs(
                [(
                    std::ffi::OsString::from("SDK"),
                    std::ffi::OsString::from(value),
                )],
                cuno_core::NameCase::Insensitive,
            );
            installed("sdk", &system, &env, cwd, cuno_core::HostOs::Windows)
        };
        for (name, version) in [
            ("1.4.341.1", "1.4.341"),
            ("1.2.3", "1.2.3"),
            ("01.2.3", "1.2.3"),
        ] {
            let root = install(name);
            let Installed {
                root: found,
                version: read,
                ..
            } = at(&root.display().to_string(), dir.path()).unwrap();
            assert_eq!(
                (found, read.to_string()),
                (root, version.to_owned()),
                "{name}"
            );
        }
        for name in [
            "1.4",
            "v1.4.341",
            "1.2.3-rc1",
            "+1.+2.+3",
            "1..2.3",
            "latest",
        ] {
            let root = install(name);
            let (message, _) = at(&root.display().to_string(), dir.path()).unwrap_err();
            assert!(
                message.starts_with("cannot read the version"),
                "{name}: {message}"
            );
        }
        // Relative, from where cuno runs.
        install("2.0.0");
        let found = at("2.0.0", dir.path()).unwrap().root;
        assert_eq!(found, dir.path().join("2.0.0"));
        // Depending on the current drive: refused, not read from it.
        if cfg!(windows) {
            for value in ["C:1.4.300", r"\VulkanSDK", "/VulkanSDK", "C:"] {
                assert_eq!(
                    at(value, dir.path()).unwrap_err(),
                    (
                        format!("SDK is `{value}`, which depends on the current drive"),
                        "set SDK to an absolute path, or a path relative to the current directory"
                            .to_owned()
                    ),
                    "{value}"
                );
            }
        }
        // Without its library directory.
        let bare = dir.path().join("3.0.0");
        std::fs::create_dir_all(bare.join("Include")).unwrap();
        let (message, help) = at(&bare.display().to_string(), dir.path()).unwrap_err();
        assert_eq!(
            (message, help),
            (
                format!("the installed `sdk` at {} has no Lib", bare.display()),
                "set SDK to where sdk is installed".to_owned()
            )
        );
    }

    /// A recipe's [`recipe::System`] reading its version from `v/v.h`'s
    /// `V_VERSION`, with variable `SDK`.
    fn header_system() -> recipe::System {
        recipe::System {
            env: "SDK".to_owned(),
            include: "include".to_owned(),
            lib: "lib".to_owned(),
            version: recipe::VersionFrom::Header {
                header: "v/v.h".to_owned(),
                name: "V_VERSION".to_owned(),
            },
            links: vec!["v".to_owned()],
        }
    }

    /// `SDK` set to `root`.
    fn sdk_at(root: &Path) -> Env {
        Env::from_pairs(
            [(std::ffi::OsString::from("SDK"), root.as_os_str().to_owned())],
            cuno_core::NameCase::Insensitive,
        )
    }

    /// An installation at `root` whose `include/v/v.h` holds `header`.
    fn install_header(root: &Path, header: &str) {
        std::fs::create_dir_all(root.join("include/v")).unwrap();
        std::fs::create_dir_all(root.join("lib")).unwrap();
        std::fs::write(root.join("include/v/v.h"), header).unwrap();
    }

    /// `version = "header"` reads the macro's string, or the last three
    /// arguments of a `VK_MAKE_API_VERSION`-like call; an argument that is
    /// a macro is read from the header's own `#define`, as Vulkan's
    /// `vulkan_core.h` writes them (`dependencies.md`, "System libraries
    /// (Vulkan SDK, etc.)").
    ///
    /// Mutations:
    /// - read the wrong arguments (the first three)
    /// - skip the macro lookup (take the name as it is)
    /// - take a commented-out or function-like define
    /// - keep a trailing `//` comment
    /// - read a `/*` in a string as a comment
    /// - refuse a `U`/`L`/`UL`/`ULL` suffix or the parentheses
    /// - leave a continued line unjoined
    ///
    /// Each makes this test fail.
    #[test]
    fn a_header_version_is_the_macro_s_value() {
        let dir = tempfile::tempdir().unwrap();
        // The lines of vulkan_core.h (Vulkan-Headers, main), the version
        // made distinct in each part.
        let vulkan = "\
#define VK_MAKE_API_VERSION(variant, major, minor, patch) \\\n    ((((uint32_t)(variant)) << 29U) | ((uint32_t)(patch)))\n\
\n\
//#define V_VERSION VK_MAKE_API_VERSION(0, 9, 9, 9) // Patch version should always be set to 0\n\
// Version of this file\n\
#define VK_HEADER_VERSION 370\n\
// Complete version of this file\n\
#define V_VERSION VK_MAKE_API_VERSION(0, 1, 4, VK_HEADER_VERSION)\n";
        for (header, version) in [
            (vulkan, "1.4.370"),
            ("#define V_VERSION \"1.4.341\"\n", "1.4.341"),
            ("  #  define V_VERSION \"2.0.1.7\" /* full */\n", "2.0.1"),
            ("#define V_VERSION V_MAKE(5, 6, 7, 8)\n", "6.7.8"),
            // A trailing `//` comment.
            ("#define V_VERSION \"1.2.3\" // the release\n", "1.2.3"),
            // A define in a comment over lines is not a second definition.
            (
                "/*\n#define V_VERSION \"9.9.9\"\n*/\n#define V_VERSION \"1.2.4\"\n",
                "1.2.4",
            ),
            // A comment opener inside a string does not start a comment.
            (
                "#define V_GLOB \"x/*.h\"\n#define V_VERSION \"1.2.5\"\n",
                "1.2.5",
            ),
            // Suffixes, and one pair of parentheses.
            (
                "#define V_PATCH (370ULL)\n#define V_VERSION V_MAKE(0U, 1L, 4UL, V_PATCH)\n",
                "1.4.370",
            ),
            ("#define V_VERSION V_MAKE(0, (2), 3u, 4ul)\n", "2.3.4"),
            // A definition continued on the next line.
            ("#define V_VERSION \\\n    V_MAKE(0, 1, 5, 6)\n", "1.5.6"),
            ("#define V_VERSION \\\r\n    \"1.5.7\"\r\n", "1.5.7"),
        ] {
            let root = dir.path().join(version);
            install_header(&root, header);
            let Installed {
                root: found,
                version: read,
                ..
            } = installed(
                "v",
                &header_system(),
                &sdk_at(&root),
                dir.path(),
                cuno_core::HostOs::Linux,
            )
            .unwrap();
            assert_eq!((found, read.to_string()), (root, version.to_owned()));
        }
    }

    /// A header that is missing, lacks the macro, gives a value that is
    /// not a version, or defines the macro (or a macro it reads) more than
    /// once, is an error that names the header. For a missing header, the
    /// help says to install the library or set its variable
    /// (`dependencies.md`, "System libraries (Vulkan SDK, etc.)").
    ///
    /// Mutations:
    /// - read a version from any of them
    /// - take the first (or the last) of two definitions
    /// - read a `#define` in a comment over lines
    /// - accept two pairs of parentheses
    /// - name the installation rather than the header
    /// - give a missing header an empty help
    ///
    /// Each makes this test fail.
    #[test]
    fn an_unreadable_header_is_the_version_error() {
        let dir = tempfile::tempdir().unwrap();
        for (i, header) in [
            None,
            Some("#define OTHER \"1.2.3\"\n"),
            Some("#define V_VERSION 370\n"),
            Some("#define V_VERSION \"1.2\"\n"),
            Some("#define V_VERSION V_MAKE(0, 1, 4)\n"),
            Some("#define V_VERSION V_MAKE(0, 1, 4, UNDEFINED)\n"),
            Some("#define V_VERSION V_MAKE(0, 1, 4, -2)\n"),
            Some("#define V_VERSION(x) \"1.2.3\"\n"),
            Some("#if V_NEW\n#define V_VERSION \"1.2.3\"\n#else\n#define V_VERSION \"1.2.4\"\n#endif\n"),
            Some("#define V_VERSION \"1.2.3\"\n#undef V_VERSION\n#define V_VERSION \"1.2.4\"\n"),
            Some("#define P 1\n#define P 2\n#define V_VERSION V_MAKE(0, 1, 4, P)\n"),
            Some("/*\n#define V_VERSION \"1.2.3\"\n*/\n"),
            Some("#define V_VERSION V_MAKE(0, 1, 4, ((5)))\n"),
            Some("#define V_VERSION V_MAKE(0, 1, 4, 5UU)\n"),
        ]
        .into_iter()
        .enumerate()
        {
            let root = dir.path().join(i.to_string());
            install_header(&root, header.unwrap_or_default());
            if header.is_none() {
                std::fs::remove_file(root.join("include/v/v.h")).unwrap();
            }
            let help = if header.is_none() {
                "install v, or set SDK to where it is"
            } else {
                ""
            };
            let (message, help_given) = installed(
                "v",
                &header_system(),
                &sdk_at(&root),
                dir.path(),
                cuno_core::HostOs::Linux,
            )
            .unwrap_err();
            assert_eq!(
                (message, help_given),
                (
                    format!(
                        "cannot read the version of the installed `v` from {}",
                        root.join("include").join("v/v.h").display()
                    ),
                    help.to_owned()
                ),
                "{header:?}"
            );
        }
    }

    /// Under a distribution's root (the variable unset, on Linux) the
    /// libraries are looked for in `lib` and in those of the distributions'
    /// directories that exist. A `libv.so` in `lib/x86_64-linux-gnu` is
    /// therefore in the package's `lib-dirs`, where the build record's
    /// `libraries()` finds and compares it (guarded in cuno-build by
    /// `a_link_reads_the_libraries_found_in_lib_dirs`). For an installation
    /// the variable names, only `lib` is searched, and the library is loaded
    /// from it at run time; under a distribution's root, loading is left to
    /// the system's own search (`dependencies.md`, "System libraries (Vulkan
    /// SDK, etc.)").
    ///
    /// Mutations:
    /// - search only `lib` under the distribution's root
    /// - leave out `lib64`
    /// - add a directory that does not exist
    /// - list a recipe's `lib` twice when it is one of them
    /// - add the distributions' directories for a named installation
    /// - give the distribution's root run directories
    /// - give the named installation no run directories
    ///
    /// Each makes this test fail.
    #[test]
    fn a_distribution_s_library_directories_are_searched() {
        let dir = tempfile::tempdir().unwrap();
        let usr = dir.path().join("usr");
        install_header(&usr, "#define V_VERSION \"1.4.341\"\n");
        let multiarch = usr.join("lib/x86_64-linux-gnu");
        std::fs::create_dir_all(&multiarch).unwrap();
        std::fs::write(multiarch.join("libv.so"), "").unwrap();
        let empty = Env::from_pairs([], cuno_core::NameCase::Sensitive);
        let found = installed_in(
            "v",
            &header_system(),
            &empty,
            dir.path(),
            cuno_core::HostOs::Linux,
            &usr,
        )
        .unwrap();
        assert_eq!(
            (found.root.as_path(), found.version.to_string()),
            (usr.as_path(), "1.4.341".to_owned())
        );
        assert_eq!(found.lib_dirs, [usr.join("lib"), multiarch.clone()]);
        assert_eq!(found.run_dirs, Vec::<PathBuf>::new());
        assert!(
            found.lib_dirs.iter().any(|d| d.join("libv.so").is_file()),
            "{:?}",
            found.lib_dirs
        );
        // Named by the variable: its `lib` alone.
        let named = installed_in(
            "v",
            &header_system(),
            &sdk_at(&usr),
            dir.path(),
            cuno_core::HostOs::Linux,
            Path::new("/nowhere"),
        )
        .unwrap();
        assert_eq!(named.lib_dirs, [usr.join("lib")]);
        assert_eq!(named.run_dirs, [usr.join("lib")]);
        // Fedora's `lib64`, after Debian's; and a recipe whose `lib` is one
        // of them has it once.
        let lib64 = usr.join("lib64");
        std::fs::create_dir_all(&lib64).unwrap();
        let on = |lib: &str| {
            let system = recipe::System {
                lib: lib.to_owned(),
                ..header_system()
            };
            let found = installed_in(
                "v",
                &system,
                &empty,
                dir.path(),
                cuno_core::HostOs::Linux,
                &usr,
            );
            found.unwrap().lib_dirs
        };
        assert_eq!(
            on("lib"),
            [usr.join("lib"), multiarch.clone(), lib64.clone()]
        );
        assert_eq!(on("lib64"), [lib64.clone(), multiarch.clone()]);
        assert_eq!(on("lib/x86_64-linux-gnu"), [multiarch, lib64]);
    }

    /// A distribution's `include` (`/usr/include`, the variable unset or
    /// naming it) is not used as a header directory of the package: the
    /// compiler searches it already, and `-isystem /usr/include` breaks the
    /// C++ library's `#include_next <stdlib.h>`. A directory under it, or
    /// another installation's `include`, is used (`dependencies.md`, "System
    /// libraries (Vulkan SDK, etc.)"). The build of a C++ program against the real
    /// `/usr` is guarded by `tests/recipes.rs`'
    /// `a_library_under_usr_leaves_the_cxx_headers_working`.
    ///
    /// Mutation: give the package `<distribution>/include` as its headers;
    /// this test fails.
    #[test]
    fn the_distribution_s_include_is_not_a_header_directory() {
        let dir = tempfile::tempdir().unwrap();
        let usr = dir.path().join("usr");
        install_header(&usr, "#define V_VERSION \"1.4.341\"\n");
        let empty = Env::from_pairs([], cuno_core::NameCase::Sensitive);
        let headers = |system: &recipe::System, env: &Env| {
            installed_in("v", system, env, dir.path(), cuno_core::HostOs::Linux, &usr)
                .unwrap()
                .headers
        };
        assert_eq!(headers(&header_system(), &empty), None);
        assert_eq!(headers(&header_system(), &sdk_at(&usr)), None);
        let below = recipe::System {
            include: "include/v".to_owned(),
            version: recipe::VersionFrom::Header {
                header: "v.h".to_owned(),
                name: "V_VERSION".to_owned(),
            },
            ..header_system()
        };
        assert_eq!(headers(&below, &empty), Some(usr.join("include/v")));
        let other = dir.path().join("sdk");
        install_header(&other, "#define V_VERSION \"1.4.341\"\n");
        assert_eq!(
            headers(&header_system(), &sdk_at(&other)),
            Some(other.join("include"))
        );
    }

    /// With the variable unset, Linux looks in `/usr`, where a
    /// distribution's packages install; on Windows and macOS the error says
    /// it is not set (`dependencies.md`, "System libraries (Vulkan SDK,
    /// etc.)"). The header directory is one no system has, so that the Linux
    /// case fails and names `/usr` whichever host runs the test.
    ///
    /// Mutation: report the variable as not set on Linux too, or look in `/usr`
    /// on Windows or macOS; this test fails.
    #[test]
    fn linux_looks_in_usr_when_the_variable_is_unset() {
        let system = recipe::System {
            include: "cuno-test-absent".to_owned(),
            ..header_system()
        };
        let empty = Env::from_pairs([], cuno_core::NameCase::Sensitive);
        let cwd = tempfile::tempdir().unwrap();
        let on = |host| installed("v", &system, &empty, cwd.path(), host).unwrap_err();
        assert_eq!(
            on(cuno_core::HostOs::Linux),
            (
                "the installed `v` at /usr has no cuno-test-absent".to_owned(),
                "set SDK to where v is installed".to_owned()
            )
        );
        for host in [cuno_core::HostOs::Windows, cuno_core::HostOs::Macos] {
            assert_eq!(
                on(host),
                (
                    "`v` is to be the installed one, but SDK is not set".to_owned(),
                    "install v, or set SDK to where it is".to_owned()
                ),
                "{host:?}"
            );
        }
    }
}
