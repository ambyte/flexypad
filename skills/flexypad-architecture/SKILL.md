---
name: flexypad-architecture
description: Architecture of the FlexyPad text editor built on gpui-kit - modules, state ownership, documents and tabs, actions, events, async work. Use before changing code structure, adding a feature, or touching the Document, FlexyPad view, session or settings code.
---

# FlexyPad architecture

Read `gpui-kit` skill (Coding Guides: "Architecture at a glance", "State ownership",
"Rules for coding agents") first. This file maps those rules to FlexyPad.

## Bootstrap (`main.rs`)

Before creating the application, acquire the single-instance receiver, load `Settings`, and apply
the interface language. The bootstrap uses `AppAssets`, which combines the standard icons, extra
toolbar icons, and the embedded application icon. The central window-creation sequence is:

```rust
gpui_kit::application()
    .with_assets(AppAssets)
    .run(move |cx| {
        gpui_kit::init(cx); // before creating component-backed views
        cx.set_http_client(std::sync::Arc::new(http::UreqClient::new()));
        actions::bind_keys(cx);
        themes::watch(settings.color_theme.clone(), cx);
        let opening = gpui_kit::open_window(
            WindowOptions { ..TitleBar::window_options() },
            cx,
            move |window, cx| cx.new(|cx| FlexyPad::new(settings, paths, window, cx)),
        );
        cx.spawn(async move |cx| {
            let (_handle, _view) = opening.await.expect("failed to open window");
            cx.update(|cx| cx.activate(true));
        }).detach();
    });
```

This excerpt omits the last-window-closed hook and the loop receiving paths from subsequent launches.
`instance.rs` uses local IPC only: a user/session-scoped named pipe on Windows and a Unix socket in
a private directory guarded by an OS file lock on Unix. The versioned protocol validates a whole
request before enqueueing it and acknowledges it only after enqueueing. CLI paths are resolved in
the launching process (`--` ends options), and only validated requests reach the existing window.
The production loop runs in the same foreground task after the window opens. Headless fixtures
that use `open_window` finish it with `finish_opening_test_window` outside `cx.update`.
`FlexyPad::new` applies the
saved theme before creating editors, restores the session, and starts external-file/update checks.

`open_window` mounts `Root`; dialogs, notifications and menus render above the view automatically.
Never construct `Root` manually.

## State ownership

| State | Owner | Notes |
| --- | --- | --- |
| Open documents, command-focused index, UI toggles | `FlexyPad` (root view) | `Vec<Document>` is a registry; `active: usize` is the command target, not the only visible document |
| Pane tree, tab order and selection per pane | `Entity<DockArea>` | one `DocumentPanel` per `DocumentId`; moves retain the original editor |
| Text, undo history, selection, search | `Entity<EditorState>` inside each regular `Document` | comparison tabs currently have an unused empty editor |
| Path, encoding/BOM, EOL, language, dirty/clean state, option undo/redo | `Document` | BOM is represented by `TextEncoding`, not a separate field |
| Comparison contents and display state | `Entity<DiffState>` in `Document.diff` | snapshot-based; never saved or session-restored |
| Colored groups and pins | `FlexyPad.groups` and `Document.group` / `pinned` | metadata is persisted; Dock owns pane-local tab order |
| Markdown preview text and mode | `Document.preview_text` / `preview` | a retained text copy for preview, not another editor |
| Theme mode, wrap, whitespace, font size | `Settings` (plain struct in `FlexyPad`) | persisted to `settings.json` |
| Hot-exit snapshot | `session.rs` functions, called by `FlexyPad` | files in the config dir |
| AI settings (providers, models, MCP) | `Entity<AiStore>` on `FlexyPad` (feature `ai`) | `ai.json` for providers/models; `mcp.json` (`mcpServers`) for MCP; provider secrets in the OS store |
| Chat history, mode, review diff | `Entity<AgentChat>` in `Document.agent` | dies with the tab; not in the session |
| Agent split sizes | `Entity<ResizableState>` in `Document.agent` | created on first open, retained while hidden; dies with the tab |

Rules:

- `Document` has a stable `DocumentId(u64)`; it is the source of every `ElementId` for tabs/close buttons.
- Tabs reference documents by index only inside one render pass. Anything that outlives a frame
  (async tasks, subscriptions) captures `DocumentId` and looks the index up again - tabs can be
  reordered or closed while a task runs.
- `FlexyPad` creates the editor with `cx.new(|cx| EditorState::new(window, cx)...)` once per document
  and retains its subscriptions in `Document._subscriptions: Vec<Subscription>` so they die with it.
- Only each pane's selected tab is rendered. Its editor can be replaced by a comparison, agent review,
  or Markdown-only preview. Other tabs retain their original editors without content layout.
- `app/dock.rs` bridges document panels and command focus; `dock/ordering.rs` applies pane-local
  ordering/group transfers, `dock/skin.rs` composes the existing tab chrome over Dock behavior, and
  `dock/persistence.rs` links sanitized layout IDs to recovered panels. Built-in Dock close is disabled:
  every destructive close must use `request_close` and remove a panel only after confirmation/save.
- `TabStrip::for_pane` lives in `tab_bar/panes.rs`. Row packing uses the pane's measured width, not
  window width. Dock's `DragPanel`/`AnyDrag` payloads own the document/group drop path.

## Module responsibilities

- `files.rs` - `config_dir()`, `write_atomic()` (internal files), `write_in_place()` (documents), and the blocking document I/O: `load_file` / `save_file` /
  `read_as` (run on background threads, unit-tested against the real file system), the `LoadOutcome` /
  `SaveOutcome` enums the UI reacts to, `file_name`, `documents_dir`, `reveal_path`.
- `document.rs` - `Document` (plain data built by `FlexyPad::add_document`), `DocumentId`, `PreviewMode`,
  `title()`, `snapshot()` (length + hash of the text, for the clean state), `effective_preview()`. No I/O.
- `encoding.rs` - text conversion with no file I/O: `detect_and_decode(Vec<u8>) -> Result<Decoded, DecodeError>`,
  `decode_with(Vec<u8>, TextEncoding) -> Decoded`, `encode(&str, TextEncoding) -> Result<Vec<u8>, EncodeError>`,
  `apply_line_ending`. Line endings are detected and normalized to `\n` inside decoding.
- `language.rs` - `detect(path) -> Language`, plus `Language::all()` for the language menu,
  built from the `two-face` syntax collection that gpui-kit highlights with.
  Use `id()` for application dispatch, `label()` for display, and `highlighter()` for
  `EditorState::language(..)` / `set_highlighter(..)`; some application IDs map to different syntax tokens.
- `links.rs` - pure: `link_at(line, column) -> Option<&str>` finds a URL or path in text;
  `resolve(url, base) -> Option<LinkTarget>` resolves `Web` / `File` targets. The base is an optional
  document folder; `local_path` is shared with `markdown.rs`.
- `session.rs` - `SessionSnapshot` (serde), `load()`, `save()`, `write_backup(id, text)`,
  `remove_backup(id)`. Always writes atomically.
- `settings.rs` - `Settings` (serde, `#[serde(default)]`), `load()`, `save()`.
- `actions.rs` - `actions!(flexypad, [NewFile, OpenFile, Save, SaveAs, ...])` and `bind_keys`.
- `app/` - the `FlexyPad` view, split by capability. `mod.rs` owns the struct, document lifecycle
  (`add_document`, `activate`, `mark_modified`), focus, caret and the root `render` with every `on_action`.
  Each child module adds an `impl FlexyPad` block for one capability, keeping its handlers and the
  render of its region together: `opening`, `saving`, `tabs` + `tab_bar`, `tab_groups`, `hot_exit`,
  `editing`, `view_options`, `decorations`, `content`, `compare`, `menus`, `pickers`, `toolbar`,
  `sidebar`, `status_bar`, `help`, and `tools`. With feature `ai`: `agent_panel`, `agent_chat`,
  `agent_settings`, `agent_mcp_settings`, and settings' child module `agent_sign_in`.
  `app/compare.rs` captures the active text and either the nearest regular tab on its left or its
  saved file, computes a patch in the background through `src/compare.rs` (`similar`, bounded
  computation time), then owns a separate `DiffTab`. Repeating the same pair refreshes the tab;
  changes are not synchronized live. Comparison tabs cannot be saved or host an agent panel.
  `app/tools.rs` owns the Tools menu and its workflows, with one `tools_task` on the root to bound
  concurrent heavy work. Pure transformations live in `text_tools.rs`, streaming checksums in
  `hashes.rs`, and OS adapters/UNC conversion in `system_tools.rs`. Capture document IDs and shared
  rope snapshots, never editor entities, in workers; reject stale text/selection before replacing.
  UNC resolution must supply a real aligned buffer on the first WNetGetUniversalNameW call:
  a null-buffer size probe is not supported by every network provider (Windows error 87).
  The AI loop itself lives in `src/ai/` (no UI): tokio runtime, secrets, providers, tools, MCP.
  `ai/chatgpt.rs` adapts Rig OAuth to the existing secret store. OAuth records are chunked for
  Windows Credential Manager, with a compact manifest committed last. The signed HTTP transport
  resolves/refreshes tokens per request and refuses custom hosts and redirects. Subscription models
  come from the Codex catalog, whose envelope differs from the OpenAI API.
  The catalog's `client_version` is the pinned Codex compatibility version, never FlexyPad's version:
  sending 0.1.0 produces a successful empty catalog. Keep app identity in User-Agent separately.
  Settings' child module `agent_sign_in.rs` owns cancellable prompts; tokens remain in memory until sign-in completes.
  Secret persistence and provider registration then finish even after the sheet closes.
  MCP settings use a JSON-only form. `ai/config.rs` preserves the public configuration API;
  its private `config/mcp_json.rs` module validates, atomically saves and loads `mcp.json`,
  migrating legacy settings without overwriting an existing file. JSON environment/header values are
  kept in that file (not in `ai.json`); provider credentials still use the OS store. Migration and saves
  run in the background. A successful MCP save updates `AiStore` even if the settings sheet was closed.
  MCP connection indicators in the settings reuse the runtime's shared hub (not throwaway probes);
  `McpForm` owns the polling task, which stops when the sheet closes. JSON clearing restores an empty
  `mcpServers` object. The provider model catalog uses `UniformListScrollHandle` and virtualized rows.
  The stdio transport takes the same `process-wrap` `CommandWrap` type that FlexyPad uses to configure
  process-tree cleanup. On Windows, `CreationFlags` from process-wrap 11 takes the raw `u32` flag bits.
  Retained component state for overlays (`go_to_line_input`, the `CommandState` of each picker) is created
  once in `FlexyPad::new` and reused every time the dialog opens.
  Methods called from another module are `pub(super)`; everything else stays private to its module.
  `help.rs` owns Help actions and update feedback. `FlexyPad` retains one `update_task`; concurrent
  manual checks join the startup check and request visible feedback. `updates.rs` has no GPUI state:
  Velopack checks and downloads run on a background executor; unmanaged builds retain the bounded
  GitHub release lookup. Restart and update flushes every dirty backup and the session, checks for
  intervening edits, then uses Velopack's wait-for-exit updater and normal GPUI quit. Session writes
  are chained so an older debounce cannot overwrite the update snapshot. About uses an embedded SVG from `AppAssets` (no filesystem I/O),
  displays package version and author, and links to the Apache-2.0 license and program website.
- `app/region.rs` - the sidebar is a `Region<S>` entity embedded with `.cached(style)`.
  The window redraws on every editor notification (the caret blinks twice a second); a cached region
  reuses its last frame, so idle cost does not grow with the number of tabs. A cached view is not
  measured, so it gets a definite size (`TabStrip::height`, `SIDEBAR_WIDTH`).
  Each region renders only from its snapshot (`SidebarContent` in `sidebar.rs`): after every
  notification of `FlexyPad` it takes a new snapshot and
  re-renders when it differs (`PartialEq`). `Snapshot::render` gets no `FlexyPad`, so to show
  something new, add it to the snapshot. Data from outside `FlexyPad` (another entity, a global)
  also needs a subscription that notifies the region. `Unchanged<T>` marks fields left out of the
  comparison: shared handles and caches only.
  Dock's pane renderers retain their own `TabStrip` snapshots and packed-row caches; pane-local
  scroll handles belong to the root and are released when their pane disappears. The tab strip
  builds metadata for its own pane, not a window-wide copy for every visible pane.
  Keep every file well under 1000 lines; when one grows, split it along a capability, not by role.

## Actions and events

- Every user command is a GPUI `Action` defined in `actions.rs`. Menus, buttons and keyboard
  shortcuts all dispatch the same action; the handler is registered once with
  `.on_action(cx.listener(Self::on_save))` on the root element.
- Bind keys with `cx.bind_keys([KeyBinding::new("ctrl-s", Save, None)])`. On macOS use `cmd-`
  (`#[cfg(target_os = "macos")]`), Windows/Linux use `ctrl-`.
- Reuse the editor's actions for undo/redo and clipboard commands. Search/Replace actions route to
  `app/search.rs` because the built-in matcher only ignores ASCII case. The panel uses a weak editor
  handle, owns bounded decorations, debounces background scans, and drops on tab activation/close.
  Pure Unicode matching and replacement live in `src/search.rs`; stale worker results cannot edit text.
  The app deliberately adds classic Windows/Linux clipboard bindings in
  context `Input`, gives the primary clipboard shortcuts menu precedence, and resolves punctuation
  shortcuts to physical keys per keyboard layout. Keep `actions.rs` authoritative; do not add
  conflicting editor-context bindings casually.
- Editor changes arrive as `InputEvent::Change`; recompute dirty state against `CleanState`, mark
  the backup stale, and schedule the session debounce. Returning to the clean text/options clears
  dirty state. `set_value` is silent (does not emit); establish clean/dirty state explicitly after loading.

## Async work

- Reading and writing files: `cx.background_spawn(async move { std::fs::read(&path) })`, then update the
  view on the foreground with `this.update_in(cx, ...)`/`cx.spawn_in(window, ...)`.
- Native dialogs: `cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, .. })`
  and `cx.prompt_for_new_path(&dir, Some("name.txt"))`; both return a receiver that is awaited inside
  `cx.spawn_in(window, async move |this, cx| ...)`.
- Session debounce: keep `session_task: Option<Task<()>>` in `FlexyPad`; replacing it cancels the
  pending timer. Once a write is detached on the background executor, replacing the timer does not
  cancel that write. Capture only the snapshots/IDs needed by workers, not editor entities.
- Never `await` while holding a `&mut` borrow of the view; clone what is needed (`DocumentId`, `PathBuf`, `String`).

## Closing and quitting

- Explicitly closing a pinned tab asks for confirmation first. Closing a dirty tab then uses
  `window.open_dialog` with Save / Don't save / Cancel. Clean unpinned documents close immediately;
  bulk-close commands skip pinned tabs.
- Window close / app quit never prompts: dirty and untitled documents are written to backups, the
  session snapshot is saved, and they are restored on next launch (hot exit). See `flexypad-text-files`.
- `main.rs` quits when the last window closes. `FlexyPad` registers `cx.on_app_quit(...)`, collects
  pending snapshots on the foreground, and returns the background task that writes backups and then
  the session. Do not replace this with blocking UI-thread writes or a detached final flush.
  Startup recovery is the deliberate synchronous document-read exception.

## Testing

- Unit-test pure modules (`encoding`, `language`, `session` serialization) with plain `#[test]`.
- UI behavior uses `#[gpui_kit::test]` per `references/gpui/test.md` of the `gpui-kit` skill
  (needs `gpui-kit` with `test-support` as a dev-dependency feature).
- With `use gpui_kit::*`, qualify pure tests as `#[core::prelude::v1::test]` to avoid the imported
  `test` macro. Production UI interaction tests cover Tools workflows, model-catalog scrolling,
  and chat scrolling/literal selectable messages. Scripted agent-loop tests use Rig's `test-utils`.
- Do not write tests that only assert pixel sizes.
