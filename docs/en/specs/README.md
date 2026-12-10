# cuno Specification

This set of documents describes the decided specifications of cuno. Design and implementation follow the contents of this directory. Each document is written to be readable on its own, and also records the rationale behind its decisions.

## Language and source of truth

- **The source of truth is the Japanese version (`docs/ja/specs/`).** The implementation follows it.
- This English version (`docs/en/specs/`) is a translation for public readers. If the two disagree, the Japanese version prevails.
- Whenever the Japanese version is changed, **the English version is updated in the same commit**.

## Contents

- [Overview](overview.md)
- [Commands](commands.md)
- [Project layout](project-layout.md)
- [Configuration files](manifest.md)
- [Toolchain](toolchain.md)
- [Build](build.md)
- [Dependencies](dependencies.md)
- [Testing](testing.md)
- [Development tools](dev-tools.md)
- [Distribution](distribution.md)
- [Internal structure](architecture.md)

Not a spec: for people coming from other tools (CMake, Visual Studio, clang-format and so on), the [migration guide](../guides/migration.md) maps what they did there to cuno.

## Conventions

### Open questions

Items in the "Open questions" section of each document do not have a decided specification yet. They are handled as follows.

- Items related to the MVP: decided during the design phase of implementation, and the decision is written back into the relevant document in this directory.
- Items related to stages after the MVP: decided before implementation of that stage begins, and written back in the same way.
- Content marked as an "initial proposal" (such as the mapping between settings and compiler flags) is verified and finalized during implementation, then written back.

### Timeline labels

| Label | Meaning |
|---|---|
| MVP | Included in the first version (scope in [overview.md](overview.md)) |
| Right after MVP | Top priority after the MVP (GCC support, `cuno init`, `cuno toolchain list` / `default`, `cuno self update`) |
| Dependency management stages 1–3 | Stages of dependency management ([dependencies.md](dependencies.md)). Stage 1 is started next, after the "Right after MVP" items |
| Later | After "Right after MVP". The order is decided when work begins |
| Future | No plans to start at present. Considered when the need arises |

## Writing style

Every document in `docs/ja/` follows the style below. The aim is that what has been decided, and why, can be read at a glance.

1. **Opening**: before its first heading, a page says in one or two sentences what it decides (what it covers). Pages that are only a table of contents, and the home page (`index.md`), are exempt.
2. **Paragraphs**: one topic per paragraph, three sentences at most as a guide. Paragraphs are separated by a blank line.
3. **No line breaks inside a paragraph**: a paragraph is written on one line. A line break in the middle of a Japanese sentence inserts a stray space when rendered.
4. **Lists**: one item states one thing, in one or two sentences. Anything that needs more becomes a paragraph, a table or sub-items.
5. **The rule, then the reason**: the rule comes first. The reason follows it, alone, as a sub-item starting with `Reason:` (or as an item when the rule is a paragraph, and as a paragraph when the rule ends in a list).
6. **Tables**: when three or more things are compared on the same aspect (values, defaults, per-compiler flags and so on), use a table. The possible values of a setting go in a `| Value | Meaning |` table. A table cell may carry a short reason (a cell cannot hold sub-items).
7. **Examples right after the rule**: a TOML example, a command line or literal output (an error message and its `help:` line) goes in a code block right after the sentence that explains it. Do not embed it in a long sentence.
8. **Callouts**: use `> [!NOTE]` for what is easy to miss, and `> [!WARNING]` for what silently gives a different result when missed. Use them sparingly. `> [!TIP]`, which gives advice on usage, is used in the guides, not in the specs (the specs state rules, not advice).
9. **Link instead of repeating**: what another document decides is linked, not rewritten.
10. **Open questions last**: an "Open questions" section, if any, is the last section of the page.
11. **Headings**: short noun phrases. A heading that code cites may be changed only together with every citation of it (`cargo test --test spec_citations` catches a missed one).
12. **Additions follow the existing form**: when adding a rule, add it in the form the section already uses (a value table, a `Reason:` item, a code block of output). Do not invent a new form.
