# Skill maintenance

These skills describe the current FlexyPad implementation, not a feature roadmap. Read
[the project rules](../../AGENTS.md) first, then the relevant skill in full. Keep documentation in
English; UI-label examples describe localized copy and must not become Rust string literals.

## Ownership

| Skills | Maintenance policy |
| --- | --- |
| [Architecture](flexypad-architecture/SKILL.md), [text files](flexypad-text-files/SKILL.md), [UI/UX](flexypad-ui-ux/SKILL.md), [build/verification](flexypad-build-verify/SKILL.md) | Project-owned; update when implementation, dependencies, or rules change. |
| [GPUI Kit](gpui-kit/SKILL.md), [Design Guides](gpui-kit-design-guides/SKILL.md) and their upstream references | Vendored; do not patch independently. Update by copying matching upstream files. |
| [Cached component pages](gpui-kit/references/components/) | Upstream website Markdown; preserve attribution/license notices and refresh from the matching upstream version. |

## Upstream provenance

Audit date: 2026-11-24. The application currently depends on GPUI Kit 0.11; versions and features in
[the application manifest](../../Cargo.toml) and resolved lockfile take precedence over generic setup
examples in vendored documentation.

- Repository: <https://github.com/longbridge/gpui-kit>.
- Verified release: [v0.11.0](https://github.com/longbridge/gpui-kit/tree/v0.11.0), commit
  `e97fe438129c5e4ccab504f2e6fafd9a4e396bba`.
- All 29 files under upstream `skills/gpui-kit` and `skills/gpui-kit-design-guides` match the local
  copies after CRLF/LF normalization. No upstream skill files were missing or locally rewritten.
- The eight cached component pages (Command, DropdownButton, Editor, Menu, StatusBar, Tabs, Theme,
  TitleBar) match the release's `website/component` content apart from generated website front matter,
  appended documentation-license notices, and the resolved 0.11.0 version placeholder in Editor.
- All instructional prose is English. The upstream testing example deliberately includes Chinese
  input/expected values to exercise Unicode editing; preserve that fixture rather than translating it.

The release comparison establishes provenance and version alignment, not a claim that every upstream
example compiles unchanged in FlexyPad. Always verify exact signatures in matching framework source
before introducing a call. Website-root links and links between generated documentation pages in
vendored files refer to upstream routes; they are not necessarily local repository paths.

## Project-specific caveats for upstream examples

Keep these notes outside the vendored directories rather than modifying upstream skills:

- Generic setup examples can show an older dependency version (currently 0.7 in the usage reference).
  Use the application's 0.11 requirement, not that example version.
- The component catalog mentions tree-sitter for Editor, but FlexyPad uses **syntect only**. Never
  enable tree-sitter or tree-sitter-languages as a side effect of following a generic recipe.
- Dialog footers take an element: use the current `DialogFooter` builder, not an older footer closure.
- Calling `Tab::id` produces a stateful wrapper unsuitable for `TabBar::children`. Stable IDs belong
  on the tab's domain-keyed child controls/overlays; keep the plain Tab in the bar's children.
- Dialog action dispatch does not automatically reach the FlexyPad root. Picker confirmation uses
  the root's weak handle; menus need the editor/root action-focus context.
- The public-field restriction applies across library seams. Simple application-owned data structs
  in this binary crate may expose fields, as documented in the project rules.

## Updating and validating

1. Read the current project manifest/lockfile and the implementation/tests of the affected capability.
2. Update project-owned instructions against actual signatures, state ownership, persistence formats,
   shortcuts, and failure behavior. Distinguish requirements from implementation limitations.
3. For vendored updates, choose an upstream release compatible with the application, copy the files
   rather than paraphrasing them, preserve licenses, and record the new revision here. Do not replace
   release-matched references with newer incompatible APIs simply because upstream main has advanced.
4. Check UTF-8, English prose, front matter, fenced blocks, local project links, and the Git diff.
   Scan all skill/reference documents for leftover untranslated instructions, not just skill entry files.
5. Verify documentation-only changes without claiming builds, UI tests, or new memory measurements.
   For runtime/code changes, follow the [build/verification checklist](flexypad-build-verify/SKILL.md).
