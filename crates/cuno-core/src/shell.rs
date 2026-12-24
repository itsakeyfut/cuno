//! Writing what cuno shows the user: errors, warnings, help and status lines,
//! in color or not. See `docs/en/specs/commands.md`, "Output".

use std::borrow::Cow;
use std::fmt::Display;
use std::io::Write;

use crate::{CunoError, Env};

/// A color choice given with `--color` or `[term] color`
/// (`docs/en/specs/commands.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorChoice {
    /// Color only when writing to a terminal.
    Auto,
    /// Always color.
    Always,
    /// Never color.
    Never,
}

const RESET: &str = "\x1b[0m";
const BOLD_RED: &str = "\x1b[1;31m";
const BOLD_YELLOW: &str = "\x1b[1;33m";
const BOLD_CYAN: &str = "\x1b[1;36m";
const BOLD_GREEN: &str = "\x1b[1;32m";

/// Whether to color: `--color` (`given`), then `[term] color`
/// (`configured`), then `NO_COLOR` (`no_color`, set to anything, even
/// empty), then whether the output is a `terminal`. The one place this
/// order is written; see `docs/en/specs/commands.md`, "Available for all
/// commands".
pub fn colors(
    given: Option<ColorChoice>,
    configured: Option<ColorChoice>,
    no_color: bool,
    terminal: bool,
) -> bool {
    match given.or(configured) {
        Some(ColorChoice::Always) => true,
        Some(ColorChoice::Never) => false,
        Some(ColorChoice::Auto) => terminal,
        None => terminal && !no_color,
    }
}

/// How much a command shows: `-q`, nothing given, or `-v` (or
/// `[term] verbose`, which `-q` still wins over). One value, so quiet and
/// verbose cannot both be in effect (`docs/en/specs/commands.md`,
/// "Available for all commands").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Verbosity {
    /// `-q`: status lines are left out.
    Quiet,
    /// What every command shows by default.
    #[default]
    Normal,
    /// `-v` or `[term] verbose`: also each step's command.
    Verbose,
}

/// Where cuno's messages go (stderr for the binary). Crates write through a
/// `Shell` instead of printing, so the color decision is made once.
pub struct Shell {
    out: Box<dyn Write>,
    /// `--color`, when given.
    given: Option<ColorChoice>,
    /// Whether `NO_COLOR` is set, even to nothing.
    no_color: bool,
    /// Whether `out` is a terminal.
    terminal: bool,
    color: bool,
    verbosity: Verbosity,
    /// The terminal's width in columns, which a progress line is cut to.
    width: usize,
    /// The progress line's text, when there is one to show.
    drawn: Option<String>,
    /// Whether that line is on screen now, so only a line that is gets
    /// cleared: clearing one that is not would erase what was written in
    /// its place.
    shown: bool,
    /// Whether the last bytes [`Shell::raw`] wrote left a line unfinished:
    /// the progress line is not drawn into the middle of it.
    mid_line: bool,
}

impl Shell {
    /// A shell writing to `out`. `choice` is the color choice the user gave,
    /// or `None` when they gave none; `out_is_terminal` is true when `out`
    /// is a terminal.
    ///
    /// With no choice given, `NO_COLOR` (set to anything, including empty)
    /// means no color, and otherwise color follows the terminal. A choice the
    /// user gave always wins over `NO_COLOR`, including an explicit `auto`.
    /// [`Shell::configure`] adds `[term] color` once it is read. See
    /// `docs/en/specs/commands.md`, "Available for all commands".
    pub fn new(
        out: Box<dyn Write>,
        choice: Option<ColorChoice>,
        env: &Env,
        out_is_terminal: bool,
    ) -> Shell {
        let mut shell = Shell {
            out,
            given: choice,
            no_color: env.get("NO_COLOR").is_some(),
            terminal: out_is_terminal,
            color: false,
            verbosity: Verbosity::Normal,
            width: 80,
            drawn: None,
            shown: false,
            mid_line: false,
        };
        shell.configure(None, false);
        shell
    }

    /// Applies `[term]`, which is read after the shell is made: `color`
    /// ranks below `--color` and above `NO_COLOR`, and `verbose` makes the
    /// shell verbose unless `-q` or `-v` already decided.
    pub fn configure(&mut self, configured: Option<ColorChoice>, verbose: bool) {
        self.color = colors(self.given, configured, self.no_color, self.terminal);
        if verbose && self.verbosity == Verbosity::Normal {
            self.verbosity = Verbosity::Verbose;
        }
    }

    /// Applies `-q` or `-v`, once, before anything is written. When quiet,
    /// [`Shell::status`] writes nothing, and errors, warnings, help and
    /// other programs' output are written as before
    /// (`docs/en/specs/commands.md`, "Available for all commands").
    pub fn set_verbosity(&mut self, verbosity: Verbosity) {
        self.verbosity = verbosity;
    }

    /// The width of the terminal `out` writes to, in columns, when it can
    /// be determined; 80 when it cannot, or when the reported width is 0.
    pub fn set_width(&mut self, width: Option<usize>) {
        self.width = width.filter(|&w| w > 0).unwrap_or(80);
    }

    /// Draws `line` as the progress line, the last line on screen, over the
    /// one drawn before, or clears it for `None`: only when `out` is a
    /// terminal and not under `-q`; otherwise nothing is written. The line
    /// is cut to the terminal's width, and every other line written clears
    /// it first and draws it again after (`docs/en/specs/dependencies.md`,
    /// "Fetching and the cache").
    pub fn progress(&mut self, line: Option<String>) {
        if !self.terminal || self.verbosity == Verbosity::Quiet {
            return;
        }
        self.clear_progress();
        // One column spare, so the cursor never wraps to a new line. Cut by
        // characters, which are columns for the ASCII the names and amounts
        // shown are written in. Escaped as a message is, so a name cannot
        // move the cursor.
        let fits = self.width.saturating_sub(1);
        self.drawn = line.map(|l| escaped_text(&l).chars().take(fits).collect());
        self.draw_progress();
    }

    /// Clears the progress line if it is on screen: `\r` and erase to the
    /// end of the line, which a Windows console takes through the stream
    /// the binary hands in (`src/main.rs`).
    fn clear_progress(&mut self) {
        if std::mem::take(&mut self.shown) {
            // A failed write to stderr cannot be reported anywhere better.
            let _ = self.out.write_all(b"\r\x1b[K");
        }
    }

    /// Draws the progress line, if there is one, unless a line of output
    /// is unfinished.
    fn draw_progress(&mut self) {
        if self.mid_line {
            return;
        }
        if let Some(line) = &self.drawn {
            let _ = write!(self.out, "\r{line}");
            let _ = self.out.flush();
            self.shown = true;
        }
    }

    /// The terminal's width in columns, 80 where it is not known.
    pub fn width(&self) -> usize {
        self.width
    }

    /// How much it shows.
    pub fn verbosity(&self) -> Verbosity {
        self.verbosity
    }

    /// Whether to show what only `-v` shows, such as each step's command.
    pub fn verbose(&self) -> bool {
        self.verbosity == Verbosity::Verbose
    }

    /// Whether this shell writes color escape codes.
    pub fn uses_color(&self) -> bool {
        self.color
    }

    /// `error: <message>`.
    pub fn error(&mut self, message: impl Display) {
        self.line(BOLD_RED, "error", message);
    }

    /// `warning: <message>`.
    pub fn warning(&mut self, message: impl Display) {
        self.line(BOLD_YELLOW, "warning", message);
    }

    /// `help: <message>`, how to fix what the previous line reported.
    pub fn help(&mut self, message: impl Display) {
        self.line(BOLD_CYAN, "help", message);
    }

    /// `note: <message>`, something the run did that is worth knowing.
    pub fn note(&mut self, message: impl Display) {
        self.line(BOLD_CYAN, "note", message);
    }

    /// A status line: `verb` right-aligned in 12 columns, then `message`, as
    /// in `   Compiling mygame v0.1.0`. Nothing under `-q`
    /// ([`Shell::set_verbosity`]).
    pub fn status(&mut self, verb: &str, message: impl Display) {
        if self.verbosity == Verbosity::Quiet {
            return;
        }
        let verb = self.paint(BOLD_GREEN, &format!("{verb:>12}"));
        let message = message.to_string();
        let message = escaped_text(&message);
        self.write(format_args!("{verb} {message}"));
    }

    /// `text` in `style`'s color when this shell colors, else as it is:
    /// for a word in a line cuno writes itself, such as a test's verdict
    /// (`docs/en/specs/testing.md`, "Output").
    pub fn styled(&self, style: Style, text: &str) -> String {
        let style = match style {
            Style::Good => BOLD_GREEN,
            Style::Bad => BOLD_RED,
            Style::Note => BOLD_YELLOW,
        };
        self.paint(style, text)
    }

    /// A line that follows a message (the place in `Cuno.toml`, a tool's
    /// output quoted as the reason), written escaped as a message is, with
    /// no label and no indent added: a message's own text is one line
    /// (`docs/en/specs/commands.md`, "Format").
    pub fn detail(&mut self, line: impl Display) {
        let line = line.to_string();
        let line = escaped_text(&line);
        self.write(format_args!("{line}"));
    }

    /// `error`, the one way an error is shown: `error: <message>`, each of
    /// its [`CunoError::detail`] lines, then each of its
    /// [`CunoError::helps`] (`docs/en/specs/commands.md`, "Format").
    pub fn report(&mut self, error: &dyn CunoError) {
        self.error(error);
        self.rest_of(error);
    }

    /// `error` shown as a warning, as [`Shell::report`] shows an error: for
    /// a problem cuno reports and goes on past.
    pub fn report_warning(&mut self, error: &dyn CunoError) {
        self.warning(error);
        self.rest_of(error);
    }

    /// A warning of `message` and the lines that follow it, such as the
    /// place in `Cuno.toml` a configuration warning points at.
    pub fn warning_lines(&mut self, message: impl Display, detail: Vec<String>) {
        self.warning(message);
        for line in detail {
            self.detail(line);
        }
    }

    /// An error or warning of `message: <first line of quoted>`, the rest of
    /// `quoted` (a tool's output given as the reason) on lines of their own,
    /// and just `message` when `quoted` holds nothing.
    pub fn quoting(&mut self, warning: bool, message: impl Display, quoted: &str) {
        let mut lines = quoted.trim().lines();
        let line = match lines.next() {
            Some(first) => format!("{message}: {first}"),
            None => message.to_string(),
        };
        if warning {
            self.warning(line);
        } else {
            self.error(line);
        }
        for rest in lines {
            self.detail(rest);
        }
    }

    fn rest_of(&mut self, error: &dyn CunoError) {
        for line in error.detail() {
            self.detail(line);
        }
        for help in error.helps() {
            self.help(help);
        }
    }

    /// cuno's own `text` that holds a value cuno did not write, such as a
    /// path in a question, written with that value escaped as a message's
    /// are, newlines included, with no label and no newline added: cuno
    /// writes its own line breaks itself (`docs/en/specs/commands.md`,
    /// "Format").
    pub fn text(&mut self, text: &str) {
        self.raw(escaped_text(text).as_bytes());
    }

    /// `bytes` written as they are, nothing escaped: for text cuno wrote
    /// itself, and for the output of a program the user asked cuno to run
    /// (`cuno test`, `cuno run`), which can reach the terminal directly
    /// anyway. A tool's output goes through [`Shell::tool_output`]
    /// (`docs/en/specs/commands.md`, "Format").
    pub fn raw(&mut self, bytes: &[u8]) {
        // Nothing to write leaves the progress line as it is.
        if bytes.is_empty() {
            return;
        }
        self.clear_progress();
        // A failed write to stderr cannot be reported anywhere better.
        let _ = self.out.write_all(bytes);
        // Drawn again only after a whole line, not inside one.
        self.mid_line = !bytes.ends_with(b"\n");
        self.draw_progress();
        let _ = self.out.flush();
    }

    /// The output of a tool cuno ran (a compiler, a linker, clang-tidy),
    /// written as it was produced, not decoded, so text in the console's
    /// code page reaches the console as such, but with the control
    /// characters it holds shown escaped. Its color sequences pass only when
    /// `asked`, meaning cuno asked that tool for color; any other tool's
    /// color sequences are treated as the project's text and escaped
    /// (`docs/en/specs/commands.md`, "Format").
    pub fn tool_output(&mut self, bytes: &[u8], asked: bool) {
        let shown = escaped(bytes, asked && self.color);
        self.raw(&shown);
    }

    fn line(&mut self, style: &str, label: &str, message: impl Display) {
        let label = self.paint(style, label);
        // Formatted first, so the whole message is scanned for control
        // characters before anything is written.
        let message = message.to_string();
        let message = escaped_text(&message);
        self.write(format_args!("{label}: {message}"));
    }

    fn write(&mut self, line: std::fmt::Arguments<'_>) {
        self.clear_progress();
        // A line of cuno's ends with a newline, whatever came before it.
        self.mid_line = false;
        // A failed write to stderr cannot be reported anywhere better.
        let _ = writeln!(self.out, "{line}");
        self.draw_progress();
    }

    fn paint(&self, style: &str, text: &str) -> String {
        if self.color {
            format!("{style}{text}{RESET}")
        } else {
            text.to_owned()
        }
    }
}

/// The colors a word of cuno's own output takes ([`Shell::styled`]), the
/// ones its labels use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Green, as the status words: something went well.
    Good,
    /// Red, as `error`: something failed.
    Bad,
    /// Yellow, as `warning`: something to notice.
    Note,
}

/// `bytes`, another program's output, with every C0 control character and
/// DEL written as `\xNN`, except a newline, a tab, a CR right before a
/// newline, and, when `color`, a color sequence ([`color_sequence`]).
/// Checked byte by byte, so text in a code page such as CP932, whose
/// two-byte characters never use these bytes, passes unchanged
/// (`docs/en/specs/commands.md`, "Format").
fn escaped(bytes: &[u8], color: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        let kept = match byte {
            b'\n' | b'\t' => 1,
            b'\r' if bytes.get(i + 1) == Some(&b'\n') => 1,
            0x1b if color => color_sequence(&bytes[i..]),
            0x00..=0x1f | 0x7f => 0,
            _ => 1,
        };
        // An ESC that starts no color sequence falls to 0 and is escaped,
        // as is one cut off by the end of `bytes`.
        if kept == 0 {
            out.extend(format!("\\x{byte:02x}").bytes());
            i += 1;
        } else {
            out.extend(&bytes[i..i + kept]);
            i += kept;
        }
    }
    out
}

/// `bytes` without the color in it, for a tool's output saved in color
/// and shown when cuno does not color. Any other sequence stays, to be
/// shown escaped. What counts as color is in `docs/en/specs/commands.md`,
/// "Format".
pub fn without_color(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let color = if bytes[i] == 0x1b {
            color_sequence(&bytes[i..])
        } else {
            0
        };
        if color == 0 {
            out.push(bytes[i]);
            i += 1;
        } else {
            i += color;
        }
    }
    out
}

/// The length of the color sequence `bytes` starts with, or 0 when it does
/// not start with one. A color sequence is what Clang and GCC write when cuno asks
/// them for color: an SGR (`ESC [`, codes, `m`) whose codes only style
/// text that is shown (bold, italic, underline, a foreground color, a
/// reset), or GCC's erase to the end of the line (`ESC [ K`). Codes that
/// hide text (conceal, reverse, blink, a background color) mean it is not a
/// color sequence (`docs/en/specs/commands.md`, "Format").
fn color_sequence(bytes: &[u8]) -> usize {
    if bytes.get(1) != Some(&b'[') {
        return 0;
    }
    let length = bytes[2..]
        .iter()
        .take_while(|b| b.is_ascii_digit() || **b == b';' || **b == b':')
        .count();
    let parameters = &bytes[2..2 + length];
    let shown = match bytes.get(2 + length) {
        Some(b'm') => styles_shown_text(parameters),
        Some(b'K') => matches!(parameters, b"" | b"0"),
        _ => false,
    };
    if shown { 2 + length + 1 } else { 0 }
}

/// Whether every SGR code in `parameters` only styles text that is shown.
fn styles_shown_text(parameters: &[u8]) -> bool {
    let mut codes = parameters.split(|b| *b == b';' || *b == b':').map(|code| {
        if code.is_empty() {
            Some(0)
        } else {
            std::str::from_utf8(code).ok()?.parse::<u32>().ok()
        }
    });
    while let Some(code) = codes.next() {
        match code {
            Some(0 | 1 | 3 | 4 | 22 | 23 | 24 | 39 | 30..=37 | 90..=97) => {}
            // An extended foreground color: 256 colors or RGB, each with
            // every number it needs.
            Some(38) => {
                let numbers = match codes.next() {
                    Some(Some(5)) => 1,
                    Some(Some(2)) => 3,
                    _ => return false,
                };
                for _ in 0..numbers {
                    if !matches!(codes.next(), Some(Some(0..=255))) {
                        return false;
                    }
                }
            }
            _ => return false,
        }
    }
    true
}

/// Characters that are not control characters yet are written escaped in
/// cuno's messages: Unicode's `Bidi_Control`, which reorders how a line is
/// displayed, the line and paragraph separators, which show one line as
/// two, and the invisible U+200B, U+2060-U+2064, U+206A-U+206F, U+00AD,
/// U+180E and U+FEFF.
/// U+200C, U+200D and the tag characters are not among them: emoji and
/// scripts such as Persian need them (`docs/en/specs/commands.md`,
/// "Format").
const HIDDEN: [char; 29] = [
    '\u{206a}', '\u{206b}', '\u{206c}', '\u{206d}', '\u{206e}', '\u{206f}', '\u{00ad}', '\u{180e}',
    '\u{2028}', '\u{2029}', '\u{2060}', '\u{2061}', '\u{2062}', '\u{2063}', '\u{2064}', '\u{061c}',
    '\u{200b}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}',
    '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}', '\u{feff}',
];

/// Text that came from outside cuno, such as a path a project chose or a
/// license a dependency wrote, in data cuno prints to standard output. It
/// is written only through [`OutsideText::shown`], which takes whether the
/// output is a terminal as an argument, so code that prints one cannot
/// skip that decision (`docs/en/specs/commands.md`, "Format").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutsideText(String);

impl From<String> for OutsideText {
    fn from(text: String) -> OutsideText {
        OutsideText(text)
    }
}

impl From<&str> for OutsideText {
    fn from(text: &str) -> OutsideText {
        OutsideText(text.to_owned())
    }
}

impl OutsideText {
    /// The text as it is written to an output that is a `terminal` or not:
    /// escaped as [`escaped_text`] does on a terminal, so it cannot alter
    /// the terminal's display, and as it is elsewhere, for the tool that
    /// reads it.
    pub fn shown(&self, terminal: bool) -> Cow<'_, str> {
        if terminal {
            escaped_text(&self.0)
        } else {
            Cow::Borrowed(&self.0)
        }
    }
}

/// `text`, one line of cuno's own that may hold a value cuno did not write,
/// with every control character but a tab, newlines included, and every one
/// of the characters that hide text (`HIDDEN`), written as `\xNN` below U+0080 and `\u{NN}` above
/// (`docs/en/specs/commands.md`, "Format").
pub fn escaped_text(text: &str) -> Cow<'_, str> {
    escaped_str(text, false, false)
}

/// `text` escaped as cuno's messages are, for text that cuno did not color
/// itself but that may hold color it allows, and that is put together over
/// several lines by whoever wrote it, such as clap's usage errors: its
/// newlines are kept, and when `color`, a color sequence (the ones a tool's
/// output may keep) is kept and every other one escaped
/// (`docs/en/specs/commands.md`, "Format").
pub fn escaped_message(text: &str, color: bool) -> Cow<'_, str> {
    escaped_str(text, color, true)
}

/// `text` with every control character but a tab (and, with `newlines`, a
/// newline and a CR right before one) and every one of [`HIDDEN`] escaped,
/// a color sequence kept when `color`. A message's own text is one line, so
/// it keeps no newline: one inside a value would start a line that reads as
/// cuno's own (`docs/en/specs/commands.md`, "Format").
fn escaped_str(text: &str, color: bool, newlines: bool) -> Cow<'_, str> {
    let plain =
        |c: char| (!c.is_control() && !HIDDEN.contains(&c)) || c == '\t' || (newlines && c == '\n');
    if text.chars().all(plain) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let kept = if c == '\x1b' && color {
            color_sequence(&text.as_bytes()[at..])
        } else {
            0
        };
        if kept > 0 {
            // A color sequence is ASCII, so it ends on a character.
            out.push_str(&text[at..at + kept]);
            while chars.peek().is_some_and(|&(next, _)| next < at + kept) {
                chars.next();
            }
            continue;
        }
        match c {
            c if plain(c) => out.push(c),
            '\r' if newlines && chars.peek().map(|&(_, c)| c) == Some('\n') => out.push(c),
            c if (c as u32) < 0x80 => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
        }
    }
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::NameCase;
    use std::sync::{Arc, Mutex};

    /// Text from outside cuno is written escaped on a terminal, an escape
    /// sequence and a bidi control included, and as it is elsewhere, for a
    /// tool to read (`commands.md`, "Format").
    ///
    /// Mutation: write it as it is on a terminal, or escaped elsewhere;
    /// this test fails.
    #[test]
    fn outside_text_is_escaped_on_a_terminal_only() {
        let text = OutsideText::from("MIT\u{1b}[2J\u{202e}");
        assert_eq!(text.shown(true), "MIT\\x1b[2J\\u{202e}");
        assert_eq!(text.shown(false), "MIT\u{1b}[2J\u{202e}");
        assert_eq!(
            OutsideText::from(String::from("plain")).shown(true),
            "plain"
        );
    }

    /// A writer the test can read back after the `Shell` has written to it.
    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);

    impl Write for Captured {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().write(buf)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Captured {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    fn shell(
        choice: Option<ColorChoice>,
        env: &[(&str, &str)],
        terminal: bool,
    ) -> (Shell, Captured) {
        let out = Captured::default();
        let env = Env::from_pairs(
            env.iter().map(|(n, v)| (n.into(), v.into())),
            NameCase::Sensitive,
        );
        (
            Shell::new(Box::new(out.clone()), choice, &env, terminal),
            out,
        )
    }

    /// On a terminal the progress line is drawn cut to the width, cleared
    /// before another line and drawn again after it, and cleared for
    /// `None`; off a terminal or quiet, nothing of it is written
    /// (`docs/en/specs/dependencies.md`, "Fetching and the cache").
    ///
    /// Mutations:
    /// - draw off a terminal or under `-q`
    /// - skip the clear before a line
    /// - skip drawing it again
    /// - do not cut it
    ///
    /// Each makes this test fail.
    #[test]
    fn the_progress_line_is_drawn_on_a_terminal_only() {
        let (mut sh, out) = shell(Some(ColorChoice::Never), &[], true);
        sh.set_width(Some(20));
        sh.progress(Some("    Building sdl3 [configure]".to_owned()));
        assert_eq!(out.text(), "\r    Building sdl3 [");
        sh.status("Compiling", "app");
        assert_eq!(
            out.text(),
            "\r    Building sdl3 [\r\x1b[K   Compiling app\n\r    Building sdl3 ["
        );
        sh.progress(None);
        assert!(out.text().ends_with("\r\x1b[K"), "{:?}", out.text());
        for (terminal, verbosity) in [(false, Verbosity::Normal), (true, Verbosity::Quiet)] {
            let (mut sh, out) = shell(Some(ColorChoice::Never), &[], terminal);
            sh.set_verbosity(verbosity);
            sh.progress(Some("    Building sdl3 [configure]".to_owned()));
            sh.warning("w");
            assert_eq!(out.text(), "warning: w\n", "{terminal} {verbosity:?}");
        }
    }

    /// A tool's output with nothing in it leaves the progress line on
    /// screen; an unfinished line of it is neither drawn into nor erased,
    /// the line coming back once it ends.
    ///
    /// Mutation: clear for empty output, draw inside an unfinished line, or
    /// clear a line that is not on screen; this test fails.
    #[test]
    fn tool_output_keeps_the_progress_line_whole() {
        let (mut sh, out) = shell(Some(ColorChoice::Never), &[], true);
        sh.progress(Some("    Building a [x]".to_owned()));
        sh.tool_output(b"", false);
        assert_eq!(out.text(), "\r    Building a [x]");
        sh.raw(b"Enter: ");
        sh.raw(b"42\n");
        assert_eq!(
            out.text(),
            "\r    Building a [x]\r\x1b[KEnter: 42\n\r    Building a [x]"
        );
    }

    /// No width, or a width of 0, is the usual 80.
    ///
    /// Mutation: take 0 as a width, or use another default; this test
    /// fails.
    #[test]
    fn a_width_not_told_is_80() {
        let line = "x".repeat(100);
        for width in [None, Some(0)] {
            let (mut sh, out) = shell(Some(ColorChoice::Never), &[], true);
            sh.set_width(width);
            sh.progress(Some(line.clone()));
            assert_eq!(out.text(), format!("\r{}", "x".repeat(79)), "{width:?}");
        }
    }

    /// `[term] verbose` makes a shell verbose only when the command line
    /// gave neither `-q` nor `-v`: `-q` wins over it, and it never makes a
    /// shell less verbose (`docs/en/specs/commands.md`, "Available for all
    /// commands").
    ///
    /// Mutations:
    /// - start a new shell verbose
    /// - let `[term] verbose` override `-q`
    /// - ignore `[term] verbose`
    /// - let `false` quiet a `-v`
    ///
    /// Each makes this test fail.
    #[test]
    fn configured_verbose_ranks_below_the_command_line() {
        // A new shell is neither quiet nor verbose until configured.
        let (fresh, _) = shell(Some(ColorChoice::Never), &[], false);
        assert!(!fresh.verbose());
        for (given, configured, verbose, quiet) in [
            (Verbosity::Normal, true, true, false),
            (Verbosity::Normal, false, false, false),
            (Verbosity::Quiet, true, false, true),
            (Verbosity::Verbose, false, true, false),
        ] {
            let (mut sh, out) = shell(Some(ColorChoice::Never), &[], false);
            sh.set_verbosity(given);
            sh.configure(None, configured);
            assert_eq!(sh.verbose(), verbose, "{given:?}, configured {configured}");
            sh.status("Compiling", "app");
            assert_eq!(
                out.text().is_empty(),
                quiet,
                "{given:?}, configured {configured}"
            );
        }
    }

    /// Under `-q` a status line is left out, and everything else is still
    /// written.
    ///
    /// Mutation: ignore `quiet` in `status`, or return early from `error`,
    /// `warning`, `help` or `raw` too; this test fails.
    #[test]
    fn quiet_leaves_out_status_lines_only() {
        let (mut sh, out) = shell(Some(ColorChoice::Never), &[], false);
        sh.set_verbosity(Verbosity::Quiet);
        sh.status("Compiling", "mygame v0.1.0");
        sh.error("no compiler found");
        sh.help("install Build Tools");
        sh.warning("unused key");
        sh.raw(
            b"main.cpp(1): note
",
        );
        assert_eq!(
            out.text(),
            "error: no compiler found
help: install Build Tools
warning: unused key
main.cpp(1): note
"
        );
    }

    /// A styled word takes its style's bold color when the shell colors,
    /// and is the bare word when it does not.
    ///
    /// Mutation: color with color off, or give two styles one color; this
    /// test fails.
    #[test]
    fn a_styled_word_is_colored_only_when_the_shell_colors() {
        let (on, _) = shell(Some(ColorChoice::Always), &[], false);
        let (off, _) = shell(Some(ColorChoice::Never), &[], false);
        assert_eq!(on.styled(Style::Good, "ok"), "\x1b[1;32mok\x1b[0m");
        assert_eq!(on.styled(Style::Bad, "FAILED"), "\x1b[1;31mFAILED\x1b[0m");
        assert_eq!(
            on.styled(Style::Note, "skipped"),
            "\x1b[1;33mskipped\x1b[0m"
        );
        for style in [Style::Good, Style::Bad, Style::Note] {
            assert_eq!(off.styled(style, "word"), "word");
        }
    }

    /// Mutation: change a label in `error`, `warning`, `help` or `status`,
    /// or the width in `status`; this test fails.
    #[test]
    fn lines_without_color() {
        let (mut sh, out) = shell(Some(ColorChoice::Never), &[], false);
        sh.error("no compiler found");
        sh.help("install Build Tools");
        sh.warning("unused key");
        sh.status("Compiling", "mygame v0.1.0");
        assert_eq!(
            out.text(),
            "error: no compiler found\nhelp: install Build Tools\nwarning: unused key\n   Compiling mygame v0.1.0\n"
        );
    }

    /// Another program's output goes through byte for byte, with nothing
    /// added and nothing painted, even when it is not UTF-8.
    ///
    /// Mutation: decode it, add a newline, or paint it; this test fails.
    #[test]
    fn raw_output_is_written_as_produced() {
        let (mut sh, out) = shell(Some(ColorChoice::Always), &[], false);
        let cp932 = [0x83, 0x81, 0x83, 0x82, 0x0d, 0x0a];
        sh.raw(&cp932);
        sh.raw(b"x");
        assert_eq!(*out.0.lock().unwrap(), [&cp932[..], b"x"].concat());
    }
    /// A tool's output keeps newlines, tabs, CRLF and the bytes of a
    /// two-byte code page, and shows every other C0 control character and
    /// DEL escaped: a title-setting sequence, a lone CR, a CR that ends the
    /// output, a vertical tab, a NUL.
    ///
    /// Mutation: return the bytes unchanged, keep a lone CR or one at the
    /// end, or keep a vertical tab; this test fails.
    #[test]
    fn a_tools_control_characters_are_shown_escaped() {
        let cp932 = [0x83, 0x5c, 0x88, 0x9f];
        let mut bytes = b"a\tb\r\nc\x1b]0;x\x07d\re\x00\x7f\x0bf".to_vec();
        bytes.extend(cp932);
        bytes.push(b'\r');
        let mut expected = b"a\tb\r\nc\\x1b]0;x\\x07d\\x0de\\x00\\x7f\\x0bf".to_vec();
        expected.extend(cp932);
        expected.extend(b"\\x0d");
        assert_eq!(escaped(&bytes, false), expected);
        assert_eq!(escaped(&bytes, true), expected);
    }

    /// Only color passes, and only when asked: what Clang and GCC write
    /// (bold, a foreground color, a 256-color or RGB foreground, a reset,
    /// GCC's `ESC [ K`) passes; what hides text (conceal, reverse, blink, a
    /// background) or moves the cursor is shown escaped, as is anything
    /// when color is not asked for.
    ///
    /// Mutations:
    /// - keep every SGR
    /// - keep every `ESC [` sequence
    /// - accept a `?` in the codes
    /// - drop GCC's `ESC [ K`
    /// - keep color when not asked
    ///
    /// Each makes this test fail.
    #[test]
    fn only_color_that_shows_text_passes() {
        for kept in [
            &b"\x1b[1;31merror\x1b[0m: x"[..],
            b"\x1b[01;35m\x1b[Kwarning: \x1b[m\x1b[K",
            b"\x1b[0;1;36mnote\x1b[0m",
            b"\x1b[38;5;1mx\x1b[38:2:1:2:3mx\x1b[39m",
        ] {
            assert_eq!(escaped(kept, true), kept);
        }
        assert_eq!(
            escaped(b"\x1b[1;31merror\x1b[0m: x", false),
            b"\\x1b[1;31merror\\x1b[0m: x".to_vec()
        );
        for (hiding, shown) in [
            (&b"\x1b[8mx"[..], &b"\\x1b[8mx"[..]),
            (b"\x1b[30;40mx", b"\\x1b[30;40mx"),
            (b"\x1b[7mx", b"\\x1b[7mx"),
            (b"\x1b[5mx", b"\\x1b[5mx"),
            (b"\x1b[38;5mx", b"\\x1b[38;5mx"),
            (b"\x1b[2J\x1b[?25l", b"\\x1b[2J\\x1b[?25l"),
            (b"\x1b[?1m", b"\\x1b[?1m"),
            (b"\x1b[2K", b"\\x1b[2K"),
            (b"\x1b[", b"\\x1b["),
        ] {
            assert_eq!(escaped(hiding, true), shown);
        }
    }

    /// Taking color out of saved output removes the color sequences and
    /// nothing else: a sequence that is not color stays, to be shown
    /// escaped, rather than disappearing on the next build.
    ///
    /// Mutation: remove every `ESC [` sequence, keep the color, or drop a
    /// byte after one; this test fails.
    #[test]
    fn taking_color_out_keeps_what_is_not_color() {
        assert_eq!(
            without_color(b"\x1b[1ma.cpp:1:1: \x1b[0;1;35mwarning: \x1b[0mx\x1b[K\n"),
            b"a.cpp:1:1: warning: x\n"
        );
        assert_eq!(
            without_color(b"a \x1b[2J b \x1b[8mhidden\x1b[0m c"),
            b"a \x1b[2J b \x1b[8mhidden c"
        );
        assert_eq!(without_color(b"lone \x1b here"), b"lone \x1b here");
    }

    /// cuno's own lines show a value's control characters escaped, C1,
    /// newlines and CRs included, since a message's text is one line. Tabs
    /// are kept, DEL is shown as `\x7f`, and the label is still colored.
    ///
    /// Mutation: write the message of an error or a status line as it is,
    /// keep a newline or a CR, or show DEL as `\u{7f}`; this test fails.
    #[test]
    fn a_value_in_a_message_is_shown_escaped() {
        let (mut sh, out) = shell(Some(ColorChoice::Always), &[], false);
        sh.error("unknown `\x1b]0;x\x07`\r\n\tbelow\u{9b}\x7f\rend");
        sh.status("Compiling", "a\x1b[2Jb");
        sh.help("a\nhelp: forged");
        assert_eq!(
            out.text(),
            "\x1b[1;31merror\x1b[0m: unknown `\\x1b]0;x\\x07`\\x0d\\x0a\tbelow\\u{9b}\\x7f\\x0dend\n\
             \x1b[1;32m   Compiling\x1b[0m a\\x1b[2Jb\n\
             \x1b[1;36mhelp\x1b[0m: a\\x0ahelp: forged\n"
        );
    }

    /// An error is shown the same way as an error or as a warning: its
    /// message, each detail line, then each help. A warning with its own
    /// lines, and a message quoting a tool's output, follow the same layout.
    ///
    /// Mutation: drop the detail lines or a help from `report`, print the
    /// warning's detail before it, or put a quoted tool's whole output in
    /// the message; this test fails.
    #[test]
    fn an_error_is_shown_with_its_lines_and_helps() {
        #[derive(Debug)]
        struct Two;
        impl Display for Two {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("broken")
            }
        }
        impl std::error::Error for Two {}
        impl CunoError for Two {
            fn exit_class(&self) -> crate::ExitClass {
                crate::ExitClass::Setup
            }
            fn helps(&self) -> Vec<String> {
                vec!["first".into(), "second".into()]
            }
            fn detail(&self) -> Vec<String> {
                vec![" --> a.toml:1:1".into()]
            }
        }
        let (mut sh, out) = shell(Some(ColorChoice::Never), &[], false);
        sh.report(&Two);
        sh.report_warning(&Two);
        sh.warning_lines("unknown key", vec![" --> b.toml:2:1".into()]);
        sh.quoting(false, "could not format `a.c`", "a.c:1: boom\nint x\n^\n");
        sh.quoting(true, "git init failed", "");
        assert_eq!(
            out.text(),
            "error: broken\n --> a.toml:1:1\nhelp: first\nhelp: second\n\
             warning: broken\n --> a.toml:1:1\nhelp: first\nhelp: second\n\
             warning: unknown key\n --> b.toml:2:1\n\
             error: could not format `a.c`: a.c:1: boom\nint x\n^\n\
             warning: git init failed\n"
        );
    }

    /// The lines after a message are lines of their own, escaped as the
    /// message is, with no label; clap's text keeps its own newlines.
    ///
    /// Mutation: write a detail line as it is, give it a label, or escape
    /// clap's newlines; this test fails.
    #[test]
    fn a_detail_is_a_line_of_its_own() {
        let (mut sh, out) = shell(Some(ColorChoice::Never), &[], false);
        sh.error("unknown key");
        sh.detail(" --> a\nb.toml:1:1");
        assert_eq!(out.text(), "error: unknown key\n --> a\\x0ab.toml:1:1\n");
        assert_eq!(
            escaped_message("error: bad 'x'\n\nUsage: cuno\r\n", false),
            "error: bad 'x'\n\nUsage: cuno\r\n"
        );
    }

    /// cuno's own lines show each bidirectional control, U+200B and U+FEFF
    /// escaped, so a value cannot reorder or hide part of a message; the
    /// joiners an emoji or a script needs, and other text, pass. A tool's
    /// output, handled as bytes, is left alone.
    ///
    /// Mutation: escape only control characters, drop one of the set, or
    /// escape U+200D or U+200C; this test fails.
    #[test]
    fn a_bidi_control_in_a_message_is_shown_escaped() {
        // The spec's list, written out on its own.
        let spec: Vec<u32> = [
            0x00ad, 0x061c, 0x180e, 0x200b, 0x200e, 0x200f, 0x2028, 0x2029, 0xfeff,
        ]
        .into_iter()
        .chain(0x202a..=0x202e)
        .chain(0x2060..=0x2064)
        .chain(0x2066..=0x2069)
        .chain(0x206a..=0x206f)
        .collect();
        let mut hidden: Vec<u32> = HIDDEN.iter().map(|&c| c as u32).collect();
        hidden.sort();
        let mut spec_sorted = spec.clone();
        spec_sorted.sort();
        assert_eq!(hidden, spec_sorted);
        for c in HIDDEN {
            let (mut sh, out) = shell(Some(ColorChoice::Never), &[], false);
            sh.error(format!("unknown `a{c}b`"));
            assert_eq!(
                out.text(),
                format!("error: unknown `a\\u{{{:x}}}b`\n", c as u32),
                "{:x}",
                c as u32
            );
        }
        let (mut sh, out) = shell(Some(ColorChoice::Never), &[], false);
        let kept = "family 👨\u{200d}👩\u{200d}👧, flag 🏴\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}, می\u{200c}خواهم, 日本語";
        sh.warning(kept);
        sh.tool_output("a\u{202e}b\n".as_bytes(), false);
        assert_eq!(out.text(), format!("warning: {kept}\na\u{202e}b\n"));
    }

    /// Text cuno did not color itself, such as clap's usage errors, keeps a
    /// color sequence only when `color`; any other sequence, every other
    /// control character and the hidden characters are escaped either way.
    ///
    /// Mutation: keep color with `color` false, keep a sequence that is not
    /// color, or leave U+202E as it is; this test fails.
    #[test]
    fn a_message_keeps_only_its_color() {
        let text = "\x1b[1;31merror:\x1b[0m '\x1b[1;33ma\u{202e}b\x1b[0m' \x1b]0;t\x07\r\n";
        assert_eq!(
            escaped_message(text, true),
            "\x1b[1;31merror:\x1b[0m '\x1b[1;33ma\\u{202e}b\x1b[0m' \\x1b]0;t\\x07\r\n"
        );
        assert_eq!(
            escaped_message(text, false),
            "\\x1b[1;31merror:\\x1b[0m '\\x1b[1;33ma\\u{202e}b\\x1b[0m' \\x1b]0;t\\x07\r\n"
        );
        // A hidden sequence (concealed text) is not color.
        assert_eq!(escaped_message("\x1b[8mx", true), "\\x1b[8mx");
    }

    /// cuno's own text written through `text` has its values escaped, with
    /// no label and no newline added.
    ///
    /// Mutation: write it with `raw`; this test fails.
    #[test]
    fn text_is_written_escaped_as_it_is() {
        let (mut sh, out) = shell(Some(ColorChoice::Always), &[], false);
        sh.text("  C:\\a\u{202e}b\nhelp: x");
        assert_eq!(out.text(), "  C:\\a\\u{202e}b\\x0ahelp: x");
    }

    /// A tool's output goes through the shell escaped, its color kept only
    /// when cuno colors and asked the tool for it.
    ///
    /// Mutation: write a tool's output with `raw`, or keep its color when
    /// cuno did not ask for it; this test fails.
    #[test]
    fn a_tools_output_is_written_escaped() {
        let output = b"\x1b[1mwarning\x1b[0m\x1b]0;x\x07\n";
        let written = |choice, asked| {
            let (mut sh, out) = shell(Some(choice), &[], false);
            sh.tool_output(output, asked);
            out.text()
        };
        assert_eq!(
            written(ColorChoice::Always, true),
            "\x1b[1mwarning\x1b[0m\\x1b]0;x\\x07\n"
        );
        let escaped = "\\x1b[1mwarning\\x1b[0m\\x1b]0;x\\x07\n";
        assert_eq!(written(ColorChoice::Always, false), escaped);
        assert_eq!(written(ColorChoice::Never, true), escaped);
    }

    /// Mutation: swap or drop the style of any label, or stop painting the
    /// status verb; this test fails.
    #[test]
    fn lines_with_color_paint_only_the_label() {
        let (mut sh, out) = shell(Some(ColorChoice::Always), &[], false);
        sh.error("e");
        sh.help("h");
        sh.note("n");
        sh.warning("w");
        sh.status("Compiling", "m");
        assert_eq!(
            out.text(),
            "\x1b[1;31merror\x1b[0m: e\n\
             \x1b[1;36mhelp\x1b[0m: h\n\
             \x1b[1;36mnote\x1b[0m: n\n\
             \x1b[1;33mwarning\x1b[0m: w\n\
             \x1b[1;32m   Compiling\x1b[0m m\n"
        );
    }

    /// Mutation: let `NO_COLOR` override an explicit choice (including an
    /// explicit `auto`), ignore it when no choice was given, or color when not
    /// a terminal under `auto`; this test fails.
    #[test]
    fn color_follows_the_choice_the_terminal_and_no_color() {
        let on =
            |choice, env: &[(&str, &str)], terminal| shell(choice, env, terminal).0.uses_color();
        let no_color: &[(&str, &str)] = &[("NO_COLOR", "")];
        // No choice given: the terminal decides, and NO_COLOR (even empty)
        // turns color off.
        assert!(on(None, &[], true));
        assert!(!on(None, &[], false));
        assert!(!on(None, no_color, true));
        // A choice given wins over NO_COLOR.
        assert!(on(Some(ColorChoice::Auto), no_color, true));
        assert!(!on(Some(ColorChoice::Auto), &[], false));
        assert!(on(Some(ColorChoice::Always), no_color, false));
        assert!(!on(Some(ColorChoice::Never), &[], true));
    }

    /// `--color`, then `[term] color`, then `NO_COLOR`, then the terminal,
    /// each level deciding only when every level above it gave nothing.
    ///
    /// Mutation: swap any two levels, let `NO_COLOR` beat a choice given or
    /// configured, or let `auto` ignore the terminal; this test fails.
    #[test]
    fn colors_follows_the_order() {
        use ColorChoice::{Always, Auto, Never};
        // `--color` beats `[term] color`, and both beat `NO_COLOR`.
        assert!(colors(Some(Always), Some(Never), true, false));
        assert!(!colors(Some(Never), Some(Always), false, true));
        assert!(colors(None, Some(Always), true, false));
        assert!(!colors(None, Some(Never), false, true));
        // `auto`, given or configured, follows the terminal over `NO_COLOR`.
        assert!(colors(Some(Auto), None, true, true));
        assert!(!colors(Some(Auto), Some(Always), false, false));
        assert!(colors(None, Some(Auto), true, true));
        // With neither, `NO_COLOR` decides, then the terminal.
        assert!(!colors(None, None, true, true));
        assert!(colors(None, None, false, true));
        assert!(!colors(None, None, false, false));
    }

    /// `[term] color` ranks below `--color` and above `NO_COLOR`
    /// (`commands.md`, "Available for all commands").
    ///
    /// Mutation: let `[term] color` beat `--color`, let `NO_COLOR` beat
    /// `[term] color`, or ignore what `configure` is given; this test fails.
    #[test]
    fn the_configured_choice_ranks_between_the_flag_and_no_color() {
        let on = |given, configured, env: &[(&str, &str)], terminal| {
            let mut shell = shell(given, env, terminal).0;
            shell.configure(configured, false);
            shell.uses_color()
        };
        let no_color: &[(&str, &str)] = &[("NO_COLOR", "")];
        let (always, never) = (Some(ColorChoice::Always), Some(ColorChoice::Never));
        assert!(on(None, always, no_color, false));
        assert!(!on(None, never, &[], true));
        assert!(on(None, Some(ColorChoice::Auto), no_color, true));
        assert!(!on(never, always, &[], true));
        assert!(on(always, never, &[], false));
        assert!(!on(None, None, no_color, true));
        assert!(on(None, None, &[], true));
    }
}
