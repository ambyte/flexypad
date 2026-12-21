# AGENTS.md — FlexyPad

FlexyPad is a fast desktop text-file editor inspired by Notepad++ (without plugins),
written in Rust on top of [`gpui-kit`](https://github.com/longbridge/gpui-kit) (GPUI + gpui-component).
Goals: tabbed files, syntax highlighting, character encodings and line endings,
**low memory usage**, recovery of unsaved documents between launches, convenient controls
(keyboard shortcuts and menus), and light/dark themes.

## Required reading before working

Skills live in `skills/`. Read the relevant `SKILL.md` in full; do not answer from memory.

| Skill | When to read |
| --- | --- |
| `flexypad-architecture` | Any change to code structure, state, modules, or events |
| `flexypad-text-files` | Opening/saving, encodings, EOL, BOM, backups, or large files |
| `flexypad-ui-ux` | Menus, tabs, status bar, keyboard shortcuts, themes, or UI text |
| `flexypad-build-verify` | Building, memory checks, and the task-completion checklist |
| `gpui-kit` | Any gpui-kit code: components, `Entity`, actions, async, or focus; includes Coding Guides |
| `gpui-kit-design-guides` | Any visible UI change: layout, spacing, states, or overlays |

The official `gpui-kit` and `gpui-kit-design-guides` skills are vendored copies from
`longbridge/gpui-kit/skills`. The vendored snapshot is from v0.11.0; check the v1.0.0 source for
API differences. Do not edit the copies; refresh them from upstream. Component pages needed by FlexyPad live in
`skills/gpui-kit/references/components/` (copies of `https://gpui-kit.com/component/<name>.md`).

## Stack and versions

- Rust edition 2024; use stable `rustc` >= 1.100.1 for GPUI Kit 1.0 builds, with or without AI.
  The only direct UI-framework dependency is **`gpui-kit = "~1.0.0"`**
  (GPUI is available through `use gpui_kit::*;`, components through `gpui_kit::component`).
  Keep the framework's default features enabled to retain Linux X11 support.
- Highlighting: the **`syntect`** feature (about 200 languages, a few MB). **Do not enable**
  `tree-sitter` or `tree-sitter-languages`: they add tens of MB to the binary and RAM usage.
  If both backends are enabled, tree-sitter wins, so do not add transitive dependencies that enable it.
  `two-face` is a direct dependency only for the language list and must use `syntect-fancy`,
  matching gpui-kit: `syntect-onig` would switch the whole app to Oniguruma (a C library).
- Encodings: `encoding_rs` + `chardetng`. Settings/session serialization: `serde` + `serde_json`.
- Single-instance IPC: `interprocess` with platform-specific user identification and access controls;
  this works independently of the `ai` feature and must not expose a TCP listening port.
- File comparison: `similar` 2 for line-based patches, displayed with gpui-kit's diff components.
- Self-updates: `velopack` 1.2.161, paired with the same `vpk` CLI in release CI. Stable GitHub
  release feeds use separate OS/architecture channels. Windows Setup/Portable, macOS PKG/ZIP and
  Linux AppImage update in place; DEB/RPM and standalone binaries use the browser fallback.
  Initialize Velopack before single-instance IPC to handle installer hooks; disable startup auto-apply.
  Install only after a checked session flush and ordinary GPUI quit. No Inno Setup migration.
  Windows install/update/uninstall hooks manage their own localized Explorer context-menu entry;
  the portable package does not register it.
  Linux/macOS cache packages per user and architecture rather than Velopack's shared Linux /var/tmp path.
- AI agent (the **`ai`** feature, enabled by default): `rig` 0.47 with `default-features = false`
  (no CLI launcher), `rmcp` 3.15.0, `process-wrap` 11.1.0 for stdio, and a dedicated Tokio runtime.
  Keep the direct `process-wrap` dependency aligned with `rmcp`'s stdio transport so both use
  the same `CommandWrap` type. Check `cargo tree -i tree-sitter`
  after dependency changes; the expected result is that no matching package exists.
- Target platforms: Windows 10/11, macOS, and Linux (x86_64); keep the code cross-platform.

## Project structure

```text
Cargo.toml
build.rs         embeds the executable icon (embed-resource, ICON resource ID 1, used by GPUI)
assets/
  flexypad.svg   icon source; build_icon.py generates .ico and .png (command in its docstring)
.github/workflows/release.yml  builds stable version tags and publishes after every package succeeds
packaging/        Velopack Windows installer/portable ZIP, macOS PKG/ZIP, Linux AppImage + DEB/RPM
locales/         twelve flat JSON UI-translation catalogs, embedded at compile time
src/
  main.rs        bootstrap: application(), initialization, key bindings, window
  actions.rs     actions! definitions and key bindings
  app/           FlexyPad root view; one module per capability (each extends impl FlexyPad)
    mod.rs         FlexyPad state, documents, focus, caret, window layout, and on_action handlers
    opening.rs     opening, reloading with an encoding, external file changes
    saving.rs      Save / Save As / Save All and save encoding
    tabs.rs        switching, moving, pinning, and closing tabs
    tab_bar.rs     single-/multi-row tab rendering, drag-and-drop, context menu
    tab_bar/panes.rs pane-local tab-strip snapshots using measured pane width
    dock.rs        DockArea document panels, focused command context, pane actions
    dock/          pane ordering, styled Dock renderers, layout recovery, headless workflows
    region.rs      Region<S>: cached tab/sidebar views rendered only from snapshot S
    tab_groups.rs  creating, joining/leaving, collapsing groups; name/color dialog
    hot_exit.rs    session scheduling, backup collection, startup recovery
    editing.rs     go to line, formatting, comments, EOL, language, select all occurrences
    pickers.rs     searchable Command palettes for status-bar language and encoding choices
    search.rs      custom Unicode find/replace panel, background scans and undoable replacement
    view_options.rs theme, zoom, wrapping, line numbers, whitespace, sidebar
    decorations.rs scroll-bar marks, selection-match and matching-bracket highlighting
    line_changes.rs debounced saved-file diff and line-number gutter markers
    content.rs     editor/context menu and Markdown preview/link navigation
    compare.rs     comparison workflows and tabs, diff mode, context, change navigation
    menus.rs       window title bar with menus
    help.rs        Help menu: website, shortcuts, About, update notifications
    tools.rs       Tools menu: file commands, undoable transformations, hash/properties dialogs
    tools/tests.rs isolated headless tests of production Tools workflows
    toolbar.rs, sidebar.rs, status_bar.rs  toolbar, sidebar, status bar
    agent_panel.rs (ai) per-tab right-hand agent panel; diff review, Apply/Discard (no file save)
    agent_chat.rs  (ai) Entity<AgentChat>: conversation, Ask/Agent modes, streaming
    agent_chat/tests.rs (ai) headless chat scrolling and literal/selectable user-message tests
    agent_settings.rs / agent_mcp_settings.rs (ai) provider/model and MCP settings sheets
    agent_sign_in.rs (ai) child module of agent_settings: cancellable ChatGPT sign-in prompts
  ai/            (ai) UI-independent agent: providers, tools, MCP, secrets, working copy
    mod.rs         AI module declarations
    runtime.rs     lazy Tokio runtime; AbortOnDrop cancels a task
    secrets.rs     Credential Manager / Keychain / Secret Service; fallback secrets.json
    config.rs      AiSettings in ai.json (no secrets); stable MCP configuration API
    config/mcp_json.rs parsing, migration, persistence of mcp.json (mcpServers format), tests
    providers.rs   vendor -> DynModel; list_models / verify
    chatgpt.rs     Rig ChatGPT/Codex OAuth, chunked credentials, per-request token refresh
    working_copy.rs pure file-copy editing logic and unit tests
    tools.rs       Rig tools over WorkingCopy: read/search/replace/insert/delete/write
    mcp.rs         application-wide MCP server hub (stdio/HTTP)
    agent.rs       one run: MultiTurnStreamItem -> RunEvent; scripted agent-loop tests
    prompt.rs      Ask/Agent preambles and file context
  brackets.rs    byte-based matching of ()[]{} near the caret (pure decoration logic)
  comment.rs     language-specific commenting/uncommenting
  compare.rs     bounded unified line patches and live gutter diff ranges, tests
  document.rs    Document: path, encoding, EOL, dirty state, Entity<EditorState>, optional DiffTab
  encoding.rs    text detection, decoding, and encoding
  files.rs       config_dir(), write_atomic(), write_in_place(), load_file()/save_file(), other I/O
  format.rs      supports() and pretty_print(); one module per format under format/
    json.rs      JSON: reindent without changing key order, numbers, or escapes
    markup.rs    XML/HTML: tag tokenizer, void elements, verbatim script/style/pre
    caddyfile.rs  caddy fmt-style Caddyfile formatting (tabs, heredocs)
    yaml.rs      line-based YAML reindentation; preserves comments and |/> blocks
  http.rs        ureq-backed GPUI HTTP client for remote Markdown-preview images
  i18n.rs        UiLanguage, tr(), t!, embedded locales/*.json, live language switching
  indent.rs      Shift+Tab removes even a partial indent (the editor handles full indent stops)
  instance.rs    single instance: private local IPC; validated activation/file requests
  instance/      Windows named pipe, Unix socket and lock, versioned launch protocol
  language.rs    two-face language list (shared with gpui-kit); file name -> highlighting language
  links.rs       link/path under cursor and URL resolution relative to the document (pure logic)
  markdown.rs    preview image sources: data:, http(s), document-relative paths
  marks.rs       selection highlighting and Select All Occurrences matching (pure logic)
  search.rs      pure Unicode literal/regex search, whole-word boundaries and replacements
  session.rs     hot exit: session and unsaved-document backups
  session/dock.rs defensive optional Dock-layout validation and document-ID filtering
  settings.rs    JSON settings (theme, wrapping, font, etc.)
  tab_groups.rs  TabGroup, GroupColor theme roles, grouped-tab ordering (pure logic)
  themes.rs      loading and applying gpui-kit theme collections
  text_tools.rs  pure line/case/naming transformations (heck); Unicode and tab-stop tests
  hashes.rs      pure streaming MD5/SHA-1/SHA-256/CRC32, 64 KiB buffer, raw file bytes
  system_tools.rs background-only OS commands and mapped-drive to UNC conversion
  updates.rs     background Velopack download, fallback stable GitHub release check
```

## Non-negotiable rules

1. **Do not invent APIs.** Get signatures from gpui-kit source/docs (`skills/gpui-kit`).
   When unsure, use `semble search` against a repository clone or read
   `https://gpui-kit.com/component/<name>.md`.
2. **State belongs in `Entity`; `render` only builds elements.** Never create an `Entity` in `render`.
3. **Use stable `ElementId` values** derived from domain data (`DocumentId`), never tab indices.
4. **Do not block the UI thread with I/O.** Run reads, writes, and backups through
   `cx.background_spawn` / `cx.spawn` with blocking I/O on the background executor.
   Startup session recovery reads files synchronously. The app-quit hook returns a background task
   that flushes pending backups and the session before shutdown.
5. **Use theme colors only** (`cx.theme()`), never hard-coded colors that break light/dark switching.
6. **Never lose user data.** Save documents **in place** (`files::write_in_place`): overwrite an
   existing file rather than recreating it, preserving its attributes, ACLs, creation time, hard links,
   and symbolic links. Write internal files (session, settings, backups) atomically
   (`write_atomic`: temporary file + rename). Back up unsaved documents when closing the window
   and restore them at startup.
7. **Memory matters.** One `EditorState` per document; closing a tab releases its `Entity`.
   Do not retain extra text copies outside the editor except save/backup snapshots, comparison
   snapshots while their diff tab is open, and the AI working copy during a run/review.
   Comparison tabs use `DiffState` and currently have an unused empty editor, not a second text editor.
   See `flexypad-text-files` for details.
8. Follow gpui-kit style: do not abbreviate `Context` to `ctx`, do not use the `Kind` suffix,
   and use builder chains (see the `gpui-kit` Coding Guides). The rule against public fields applies
   at library boundaries; simple data structs inside this binary crate may have public fields
   (`Settings`, `SessionEntry`, `Document`).
9. UI text belongs **only** in `locales/*.json` (flat `key -> text` maps): English, Russian, Italian,
   French, German, Brazilian Portuguese, Ukrainian, Polish, Japanese, Simplified Chinese, Korean,
   and Spanish. In code, use `tr("menus.save")` for static strings and
   `t!("opening.could_not_open", name = name, reason = reason)` for text with placeholders.
   Every new string requires a key in every locale. Tests in `i18n.rs` check matching keys/placeholders
   and that all keys used in code exist. No UI string literals in `.rs` files.
   Identifiers, code comments, and commit messages must be in English.
10. Reject binary files instead of opening them as text and breaking the editor. BOM detection
    precedes the NUL-byte sniff, so BOM-marked UTF-16 remains valid text.

## Known pitfalls

- **PowerShell 5.1 can corrupt UTF-8.** `Get-Content`/`Set-Content`/`Add-Content` without an explicit
  UTF-8 encoding can use the system ANSI code page (for example cp1251), corrupting non-ASCII text.
  Use editor patch/write tools, not PowerShell pipelines. In scripts, read with
  `[System.IO.File]::ReadAllText(path, [System.Text.Encoding]::UTF8)`.
- **`use gpui_kit::*` imports the `test` macro.** Plain `#[test]` in those modules can fail with
  `recursion limit reached`; use `#[core::prelude::v1::test]` (or `#[gpui_kit::test]` for UI tests).
- **`Dialog::footer` takes an element**, not a closure: `DialogFooter::new().child(Button..)`. Examples
  using `.footer(|_, _, _, _| vec![..])` in the gpui-kit documentation are outdated.
- **`Tab::id(..)` returns `Stateful<Tab>`**, which does not fit `TabBar::children`; `TabBar` assigns
  tab indices itself.
- **`KeyBinding::new` requires `&'static str`.** Build shortcuts with the `primary!` macro
  (`ctrl-`/`cmd-`), not `format!`.
- **Dialogs render outside `FlexyPad`.** Actions dispatched from a dialog (for example through
  `CommandItem::action`) do not reach the root view's `on_action`. Apply palette choices in
  `Command::on_confirm` through `WeakEntity<FlexyPad>`; set `action_context(focus)` in menus.
- **`when` is not available on `StatusBar`/`Tab`**, but is available on `div()`
  (requires `use gpui_kit::prelude::FluentBuilder as _`).
- An initial gpui-kit build on Windows can take 8–10 minutes; `cargo check` and `cargo build`
  maintain separate compilation artifacts.

## Commands

```powershell
cargo check                    # type-check
cargo run                      # debug run
cargo run --release            # assess real performance and memory usage
cargo clippy -- --deny warnings
cargo fmt --check
cargo test                     # pure logic, headless UI, and scripted agent tests
cargo build --release          # final Windows binary: target\release\FlexyPad.exe
cargo build --release --no-default-features # build without the AI agent
cargo tree -i tree-sitter       # expected: no matching package; tree-sitter must remain absent
```

The task-completion checklist is in `flexypad-build-verify`.

## Known limitations (intentional)

- Document panes use gpui-kit's real DockArea. Move a tab to a new pane right/below with
  Ctrl+Alt+Right / Ctrl+Alt+Down (Command replaces Control on macOS); these commands are
  disabled when the source pane has one tab. Ctrl+Alt+M moves to the next existing pane;
  F6 / Shift+F6 focuses the next/previous pane; Ctrl+Alt+Shift+M merges all panes.
  View and tab context menus expose the same operations. No document is duplicated.
  Dock owns pane-local order and selected tabs; the root's active document is the command target.
  Tab navigation, close others/left/right and comparison with the left tab are pane-local.
  Save All remains global. Individual cross-pane moves leave a colored tab group; dragging
  a group header transfers the group together. Pinned ordering is local to each pane.
  A single find/replace session follows its owning document and closes when command focus changes.
  Optional versioned layout metadata and focused DocumentId accompany the ordinary hot-exit session;
  missing, broken or incompatible layouts cannot prevent document/backup recovery. Diff tabs and chats
  are still not restored. Each recovered document creates exactly one editor before layout is linked.

- Tools text commands affect the selection, or the whole document without one. Every change is
  undoable and never saves. Spaces-to-tabs converts leading indentation only; naming styles are
  per line. Selection hashes use UTF-8/LF without BOM, saved-file hashes use raw disk bytes.
  File hashes, properties and launches run in the background. Run requires confirmation, uses the
  saved file and installed interpreter, and never bypasses PowerShell execution policy. File tools
  are disabled for untitled/diff tabs; properties still work for untitled text. Windows UNC copy
  resolves mapped drives with WNetGetUniversalNameW; local paths remain local absolute paths.
- No plugins; `gpui-shell` (JavaScript extensions) is not included.
- Search/replace uses the custom Ctrl+F / Ctrl+H panel in the current document: Unicode case
  matching, whole words, regular expressions and capture substitutions. Scans run in background,
  results are capped at 100,000, and Replace all is disabled above the cap (never partial).
  Replacements are undoable and never save. Switching tabs closes the panel and releases its
  decorations/workers. There is no multi-file or folder-wide search/replace.
- `syntect` highlighting does not build a syntax tree: folding is bracket-based, with no
  context-aware smart edits.
- Comparisons use snapshots of the active document and the nearest regular tab to its left, or of
  a modified saved document and its file on disk. They open a separate read-only diff tab with
  split/unified modes, context expansion, and change navigation. Comparing the same pair again
  refreshes its comparison tab; changes are not synchronized live. Comparison tabs are not restored
  with the session and cannot be saved as documents or host an agent panel.
- The AI agent belongs to one document tab: chat history is not persisted and disappears when the
  tab closes. Ask gets built-in read/search tools; Agent also gets working-copy editing tools.
  MCP tools can act outside that file (users explicitly enable their servers), so Ask mode is not a
  sandbox for external tools. Build without the agent using `--no-default-features`.
- Drag the agent-panel divider to resize it; each tab retains its size until closed. Mode and model
  controls sit below the message input. Sent user messages are literal, selectable text, not rendered
  Markdown. Applying a reviewed change is undoable and does not save the file.
- MCP is configured only through JSON: `<config>/mcp.json`, with an `mcpServers` object. Saving
  replaces the full configuration and writes atomically in the background; legacy servers from
  `ai.json` migrate without deleting the old data. JSON `env` and `headers` values remain plaintext
  in `mcp.json`; provider API keys still use the credential store. Clearing the editor restores the
  `{"mcpServers": {}}` template without example servers. Server rows above the JSON show connection
  status, with connection errors in tooltips.
- Agent settings are divided into sections: add provider, added providers, the selected provider's
  catalog, chat models, mode, and MCP. The catalog follows the provider list and uses a virtualized,
  scrollable list without a model-count cap. UI tests use gpui-kit's `test-support` dev-dependency
  feature; scripted agent-loop tests use Rig's `test-utils` dev-dependency feature.
- ChatGPT (Codex) uses Rig OAuth, separate from the OpenAI API and Codex CLI. Browser/device-code
  sign-in is canceled when the form closes; once sign-in succeeds, credential persistence and
  provider registration finish together even if the sheet closes. OAuth is not stored in `ai.json`:
  `KeySource::OAuth` references chunked records in the credential store (file fallback only with
  consent). Chunking handles the Windows Credential Manager limit; a new manifest is committed
  only after all chunks are written. Signed requests are restricted to HTTPS Codex endpoints on
  chatgpt.com, without redirects or custom base URLs; tokens are refreshed before each request.
  The subscription catalog uses `models/slug`, not the OpenAI API's `data/id`. Its `client_version`
  is the pinned Codex compatibility version in `ai/chatgpt.rs`, not FlexyPad's package version;
  sending FlexyPad's 0.1.0 version can return HTTP 200 with an empty catalog.
