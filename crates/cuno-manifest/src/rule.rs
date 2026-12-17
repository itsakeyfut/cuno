//! A custom rule, `[[build.rule]]`, with the placeholders in its command and
//! outputs read once (`docs/en/specs/build.md`, "Custom rules").

use crate::{Glob, Location};

/// A placeholder a rule's command or outputs may hold, replaced for each
/// input when the rule runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placeholder {
    /// `{in}`: the input's path.
    In,
    /// `{stem}`: the input's file name without its last extension.
    Stem,
    /// `{dir}`: the input's directory, from the project root.
    Dir,
    /// `{out}`: the path of the rule's one output; the manifest refuses it
    /// in a rule with several, where it would name only the first.
    Out,
    /// `{gendir}`: the rule's generated-files directory.
    GenDir,
    /// `{depfile}`: the dependency file cuno reads after the command.
    DepFile,
}

impl Placeholder {
    /// Every placeholder, in the order the spec lists them.
    pub const ALL: [Placeholder; 6] = [
        Placeholder::In,
        Placeholder::Stem,
        Placeholder::Dir,
        Placeholder::Out,
        Placeholder::GenDir,
        Placeholder::DepFile,
    ];

    /// The name written between the braces.
    pub fn name(self) -> &'static str {
        match self {
            Placeholder::In => "in",
            Placeholder::Stem => "stem",
            Placeholder::Dir => "dir",
            Placeholder::Out => "out",
            Placeholder::GenDir => "gendir",
            Placeholder::DepFile => "depfile",
        }
    }

    /// Whether an output's path may contain it. Only placeholders decided
    /// by the input alone are allowed, since the other placeholders refer
    /// to the output itself.
    pub fn in_outputs(self) -> bool {
        match self {
            Placeholder::Stem | Placeholder::Dir => true,
            Placeholder::In | Placeholder::Out | Placeholder::GenDir | Placeholder::DepFile => {
                false
            }
        }
    }
}

/// A piece of a [`Template`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    /// Text as it is, `{{` and `}}` already read as `{` and `}`.
    Text(String),
    /// A placeholder.
    Placeholder(Placeholder),
}

/// An argument of a rule's command, or one of its outputs, as written and
/// as read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template {
    /// The text written in `Cuno.toml`.
    pub written: String,
    /// The text read into pieces.
    pub pieces: Vec<Piece>,
}

impl Template {
    /// Parses `written`, or returns why it cannot be parsed: a `{` with no
    /// `}`, a `}` with no `{`, or a name that is not a placeholder.
    pub fn parse(written: &str) -> Result<Template, String> {
        let mut pieces = Vec::new();
        let mut text = String::new();
        let mut chars = written.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '{' if chars.peek() == Some(&'{') => {
                    chars.next();
                    text.push('{');
                }
                '}' if chars.peek() == Some(&'}') => {
                    chars.next();
                    text.push('}');
                }
                '{' => {
                    let mut name = String::new();
                    loop {
                        match chars.next() {
                            Some('}') => break,
                            Some(c) => name.push(c),
                            None => {
                                return Err(
                                    "it has a `{` with no `}`; write `{{` for a `{` itself"
                                        .to_owned(),
                                );
                            }
                        }
                    }
                    let Some(placeholder) = Placeholder::ALL.into_iter().find(|p| p.name() == name)
                    else {
                        let known: Vec<String> = Placeholder::ALL
                            .iter()
                            .map(|p| format!("`{{{}}}`", p.name()))
                            .collect();
                        return Err(format!(
                            "`{{{name}}}` is not a placeholder; they are {}",
                            known.join(", ")
                        ));
                    };
                    if !text.is_empty() {
                        pieces.push(Piece::Text(std::mem::take(&mut text)));
                    }
                    pieces.push(Piece::Placeholder(placeholder));
                }
                '}' => {
                    return Err("it has a `}` with no `{`; write `}}` for a `}` itself".to_owned());
                }
                c => text.push(c),
            }
        }
        if !text.is_empty() {
            pieces.push(Piece::Text(text));
        }
        Ok(Template {
            written: written.to_owned(),
            pieces,
        })
    }

    /// The placeholders it holds, each as often as written.
    pub fn placeholders(&self) -> impl Iterator<Item = Placeholder> + '_ {
        self.pieces.iter().filter_map(|piece| match piece {
            Piece::Placeholder(p) => Some(*p),
            Piece::Text(_) => None,
        })
    }

    /// The text with each placeholder replaced by what `value` returns for
    /// it.
    pub fn expand(&self, value: impl Fn(Placeholder) -> String) -> String {
        let mut out = String::new();
        for piece in &self.pieces {
            match piece {
                Piece::Text(text) => out.push_str(text),
                Piece::Placeholder(p) => out.push_str(&value(*p)),
            }
        }
        out
    }
}

/// One `[[build.rule]]`, read and checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    /// `inputs`.
    pub inputs: Vec<Glob>,
    /// `command`, or each of `commands` in the order they run: the
    /// program, then its arguments (`docs/en/specs/build.md`, "Custom
    /// rules", "Several commands"). Never empty, and no command in it is
    /// empty.
    pub commands: Vec<Vec<Template>>,
    /// `outputs`, paths from the rule's output directory.
    pub outputs: Vec<Template>,
    /// `allow-empty`: its inputs may match no file, and then it runs
    /// nothing (`docs/en/specs/build.md`, "Custom rules").
    pub allow_empty: bool,
    /// `beside-executables`: its outputs are copied beside the executables
    /// the build makes (`docs/en/specs/build.md`, "Custom rules").
    pub beside_executables: bool,
    /// Where it is written, for an error found when the build is planned.
    pub location: Location,
}

impl Rule {
    /// Whether one of its commands asks for a dependency file, which cuno
    /// then reads after they run.
    pub fn uses_depfile(&self) -> bool {
        (self.commands.iter().flatten())
            .any(|arg| arg.placeholders().any(|p| p == Placeholder::DepFile))
    }
}

/// Why `output`, one of a rule's outputs, is not valid, or `None` when it
/// is. Only placeholders the input gives are allowed, and the path must
/// stay in the output directory, written with `/`.
pub fn output_error(output: &Template) -> Option<String> {
    if let Some(p) = output.placeholders().find(|p| !p.in_outputs()) {
        return Some(format!(
            "`{{{}}}` cannot be used in an output; an output may use `{{stem}}` and `{{dir}}`",
            p.name()
        ));
    }
    let written = &output.written;
    if written.contains('\\') {
        return Some("it has a `\\`; separate directories with `/`".to_owned());
    }
    let bytes = written.as_bytes();
    if written.starts_with('/') || (bytes.len() > 1 && bytes[1] == b':') {
        return Some("it is absolute; write it from the rule's output directory".to_owned());
    }
    if written.split('/').any(|part| part == "..") {
        return Some("it has `..`; an output stays in the rule's output directory".to_owned());
    }
    if output.pieces.is_empty() {
        return Some("it is empty".to_owned());
    }
    None
}

/// `path` without the empty directory names that an empty `{dir}` leaves
/// (`{dir}/a.spv` for an input in the project root becomes `a.spv`).
pub fn joined(path: &str) -> String {
    path.split('/')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(written: &str) -> Vec<Piece> {
        Template::parse(written).unwrap().pieces
    }

    /// Placeholders are read wherever they are in an argument, braces
    /// doubled are braces themselves, and text around them stays.
    ///
    /// Mutation: read `{{` as the start of a placeholder, or drop the text
    /// after the last placeholder; this test fails.
    #[test]
    fn a_template_reads_placeholders_and_doubled_braces() {
        assert_eq!(
            parsed("--out={gendir}/{stem}.h"),
            [
                Piece::Text("--out=".to_owned()),
                Piece::Placeholder(Placeholder::GenDir),
                Piece::Text("/".to_owned()),
                Piece::Placeholder(Placeholder::Stem),
                Piece::Text(".h".to_owned()),
            ]
        );
        assert_eq!(parsed("{{x}}"), [Piece::Text("{x}".to_owned())]);
        assert_eq!(parsed("{in}"), [Piece::Placeholder(Placeholder::In)]);
        for p in Placeholder::ALL {
            assert_eq!(
                parsed(&format!("{{{}}}", p.name())),
                [Piece::Placeholder(p)]
            );
        }
    }

    /// A name that is not a placeholder is rejected with the reason.
    ///
    /// Mutation: keep an unknown name as text, or accept a lone brace;
    /// this test fails.
    #[test]
    fn a_template_refuses_what_is_no_placeholder() {
        let why = |written: &str| Template::parse(written).unwrap_err();
        assert!(
            why("{name}").contains("`{name}` is not a placeholder"),
            "{}",
            why("{name}")
        );
        assert!(why("a{in").contains("with no `}`"));
        assert!(why("a}b").contains("with no `{`"));
    }

    /// Expanding puts each placeholder's value in its place.
    #[test]
    fn a_template_expands_each_placeholder() {
        let t = Template::parse("{in}->{out}").unwrap();
        let expanded = t.expand(|p| match p {
            Placeholder::In => "a.glsl".to_owned(),
            Placeholder::Out => "a.spv".to_owned(),
            _ => String::new(),
        });
        assert_eq!(expanded, "a.glsl->a.spv");
    }

    /// An output may name only what the input gives, and stays in the
    /// output directory.
    ///
    /// Mutations:
    /// - accept `{in}` in an output
    /// - accept a path with `..`
    /// - accept a path with a `\`
    /// - accept a path with a drive
    /// - accept a path with a leading `/`
    ///
    /// Each makes this test fail.
    #[test]
    fn an_output_stays_in_the_output_directory() {
        let error = |written: &str| output_error(&Template::parse(written).unwrap());
        assert_eq!(error("shaders/{dir}/{stem}.spv"), None);
        for (written, why) in [
            ("{in}.spv", "cannot be used in an output"),
            ("{out}", "cannot be used in an output"),
            ("{gendir}/x", "cannot be used in an output"),
            ("{depfile}", "cannot be used in an output"),
            ("", "is empty"),
            ("../x", "has `..`"),
            ("a/../x", "has `..`"),
            ("a\\x", "has a `\\`"),
            ("/x", "is absolute"),
            ("C:/x", "is absolute"),
        ] {
            let got = error(written).unwrap_or_default();
            assert!(got.contains(why), "{written}: {got}");
        }
    }

    /// An empty `{dir}` leaves no empty directory name behind.
    #[test]
    fn an_empty_dir_disappears_from_a_path() {
        assert_eq!(joined("/a.spv"), "a.spv");
        assert_eq!(joined("shaders//a.spv"), "shaders/a.spv");
        assert_eq!(joined("shaders/ui/a.spv"), "shaders/ui/a.spv");
    }

    /// A rule asks for a dependency file only when its command names one.
    #[test]
    fn a_rule_uses_a_depfile_only_when_its_command_names_one() {
        let rule = |args: &[&str]| Rule {
            inputs: vec![Glob::parse("*.x").unwrap()],
            commands: vec![args.iter().map(|a| Template::parse(a).unwrap()).collect()],
            outputs: vec![Template::parse("{stem}.y").unwrap()],
            allow_empty: false,
            beside_executables: false,
            location: Location {
                file: "Cuno.toml".into(),
                line: 1,
                column: 1,
            },
        };
        assert!(rule(&["t", "-MF", "{depfile}"]).uses_depfile());
        assert!(!rule(&["t", "{in}"]).uses_depfile());
    }
}
