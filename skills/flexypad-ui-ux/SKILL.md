---
name: flexypad-ui-ux
description: UI and UX specification for FlexyPad - window layout, title bar with menus, tabs, status bar, keyboard shortcuts, light and dark themes, dialogs, and localized interface copy. Use before any visible change; pairs with the gpui-kit-design-guides skill.
---

# FlexyPad UI/UX

## Interface localization

- View > Interface language switches immediately and persists the choice. Keep language names in
  their own language so users can recover from an unfamiliar selection.
- Supported locales: `en`, `ru`, `it`, `fr`, `de`, `pt-BR`, `uk`, `pl`, `ja`, `zh-CN`, `ko`, `es`.
  System default resolves the primary language; Portuguese uses Brazil and Chinese uses Simplified.
  Unsupported system languages fall back to English.
- Every new UI key must be translated in every `locales/*.json`, preserving all placeholders.
  `src/i18n.rs` tests enforce parity. Tables are parsed lazily on first use to limit startup memory.
- English labels below describe the interface; do not copy them into Rust string literals. Use the
  existing translation keys, or add a key in all twelve catalogs for new copy.
- gpui-component 0.10 ships component translations for `en`, `ru`, `it`, `pt-BR`, `ja`, `zh-CN`
  among the supported app locales. Its controls fall back to English for `fr`, `de`, `uk`, `pl`, `ko`, `es`;
  application translations remain in the selected language. Do not modify vendored framework skills.

Read `gpui-kit-design-guides` first; it governs spacing, hierarchy, states and copy. Component pages:
`skills/gpui-kit/references/components/{tabs,menu,status-bar,title-bar,theme,editor}.md`.

## Window layout (top to bottom)

```text
+-----------------------------------------------------------------------+
| TitleBar: File | Edit | View | Encoding | Language | Tools | Help      |
+-----------------------------------------------------------------------+
| Sidebar | Toolbar                                                     |
|         | Tab bar (single scrollable row or multiple rows)         +  |
| Open    +-------------------------------------------------------------+
| files   | Editor / Markdown preview / comparison / agent review        |
|         |                                      | Optional agent panel |
| Recent  |                                      |                      |
| files   +-------------------------------------------------------------+
|         | Status: Ln, Col | counts | path | encoding | EOL | language |
+-----------------------------------------------------------------------+
```

- Left of everything below the title bar sits a stationary full-height sidebar (240 px, `Settings::show_sidebar`,
  Ctrl+B, View menu, toolbar button, hide button in its header): open files (click = activate, close button,
  dirty dot) and recent files that are not open. The right column is: toolbar -> tab bar -> (editor | agent
  review diff) + optional agent panel (initially 400 px, resizable 300–900 px, feature `ai`) -> status bar.
- Toolbar (ghost small icon buttons with tooltips): sidebar, new, open, save, save all; undo/redo;
  comment, wrap, format, comparison commands, find, and AI agent (Ctrl+I, feature `ai`). Diff controls
  and Markdown view controls appear for the relevant tab. Buttons dispatch the same actions as menus.
- AI agent panel (feature `ai`, Ctrl+I / View / tab context menu / toolbar): right of the active regular tab only
  (not on comparison tabs). Ask has built-in read/search tools; Agent also edits a working copy. Enabled
  MCP tools can act outside that copy in either mode, so Ask is not a sandbox for external tools. After an Agent run,
   the main area shows a diff with Apply (one undo step, mark modified without writing to disk) and Discard;
   the editor is not updated until Apply. Saving is a separate Ctrl+S command. Sent user messages support
   text selection and copying without interpreting markup. Chat history dies with the tab. Opening an unconfigured agent opens the settings sheet
  (providers, keys in the OS credential store, models, MCP). Keys never go into `ai.json`.
  Drag the divider to resize the panel; each tab retains its split while hidden. Mode and model controls
  sit below the message input, alongside Send; no sending-instructions caption. The input has a top inset.
  Agent settings use separate bordered sections: add provider, added providers, the selected provider's
  catalog immediately after that list, chat models, default mode, and MCP. The model catalog is a bounded
  virtualized list with spaced checkbox rows; every model is reachable by wheel without a filter or cap.
  Its vertical scrollbar is always visible when the catalog overflows, in a reserved gutter at the right
  edge (not an auto-hidden overlay). The integration test covers both wheel scrolling and thumb dragging.
  ChatGPT (Codex) offers browser/device-code sign-in instead of API-key/address fields. While signing
  in, show the next step, copy-code/open-page actions and Cancel; disable duplicate submissions and
  provider removal. Closing the sheet cancels pending OAuth. Sign in again recovers expired/revoked
  access; removal deletes local credentials without revoking the OpenAI account session. Prompts and
  errors stay next to provider controls. Tokens use the same credential-store/fallback consent policy.
  MCP configuration is JSON-only: edit the current `mcpServers` object and explicitly save to
  `<config>/mcp.json`. Saving replaces the server set, validates before writing, and reports errors without
  clearing the editor or overwriting the last valid configuration. An unconfigured install shows the empty
  `{"mcpServers": {}}` template; clearing the editor restores that structure and saving it removes servers.
  The sole JSON hint refers to Cursor and VS Code. Above the editor, server rows show connecting, connected,
  failed or disabled indicators. Hovering a failed indicator shows the connection error. Checks reuse real
  shared connections and refresh every 15 seconds while settings are open. JSON `env`/`headers` values remain
  plaintext; provider keys remain in the credential store.
- Tab bar is medium size, with single-row scrolling or multi-row wrapping controlled by View > Multi-row
  tabs. The new-file `+` button is a suffix outside the single-row scroll area; multi-row rendering keeps
  one new-file button on the last row.
- Format (Ctrl+Alt+L, Edit menu, toolbar) pretty-prints JSON/XML/HTML/Caddyfile/YAML via `format.rs`;
  undoable. Toggle comment (Ctrl+/) uses language-specific rules from `comment.rs`.
- Markdown tabs offer Source / Split / Preview through View and the toolbar; Ctrl+Shift+V cycles them.
  Preview images support data URLs, HTTP(S), and document-relative paths. Preview rendering is debounced.
- Comparison (Edit menu, toolbar) opens a diff tab right after the active one: Compare with left tab
  (Ctrl+Alt+D, the nearest regular tab to the left) or Compare with saved (Ctrl+Shift+D, the file on disk read in the encoding of the last
  save on the left, the editor text on the right). Repeating a comparison refreshes its tab. The toolbar
  button for the latter appears only while the active tab is a file with unsaved changes. A comparison
  tab is read-only, snapshot-based, never saved/restored, and has split/unified, context expansion,
  and next/previous-change controls. Split mode wraps long lines; unified mode follows word wrap.
- Scroll-bar marks (overview ruler, `marks.rs`): search matches in the center lane (theme `warning`), repeats
  of the selected text in the right lane (theme `primary`) plus a faint fill in the text.
  A one- or two-character selection and each of its matches must be standalone (no adjacent letters,
  digits, or underscores); longer selections also match within words. At least 2 hits, files up to
  4 MiB, debounced 150 ms.
- Saved-file line markers use a narrow gutter strip in the style of Notepad++ Change History.
  A single theme `warning` color marks all unsaved changes: vertical bars for added or edited
  rows and a short boundary stroke at the deletion offset. The strip stays the same width
  during edits and after saving; there are no change icons. Existing bars track edits while
  the background comparison is pending. An insertion on a deletion boundary moves the stroke
  with the surviving row. Single structural edits get an immediate provisional
  mark; the exact comparison replaces those marks when typing pauses.
  Rows are logical buffer lines; no pointer actions or new focus stops are added.
- The editor takes all remaining space (`flex_1`, `min_h_0`); no border (`.bordered(false)`).
- Tab bar uses the default `Tab` variant (square tabs, no folder curves) and sits directly above the editor.
  The active tab has a full-width `primary` stripe along its bottom edge, hung off the dirty dot box
  (`Tab::child` lands in a clipped title box, so it cannot span the tab).
- Tab groups (`tab_groups.rs`): the tab context menu offers Create tab group (dialog with a name
  field and color swatches; empty name = Group N), Add to group when other groups exist, and
  Remove from group for a grouped tab. A group shows a header tab (color dot, name, chevron) in front of its
  tabs; the header and all its tabs carry a bottom stripe in the group color (4 px on the active tab).
  Clicking the header hides/shows the group's tabs (the active tab moves out of a hidden group; activating a
  hidden document from the sidebar or by opening it shows the group again; Ctrl+Tab skips hidden tabs).
  Header context menu: Edit group, Ungroup, Close group (pinned tabs are not closed:
  they leave the group and join the pinned tabs at the start of the bar). Dropping a tab on a group
  tab or the header joins the group, dropping a grouped tab outside leaves it. Dragging the header collapses
  the group first and moves the whole group like a tab; dropped on a tab of another group, it goes before
  (dragged left) or after (dragged right) that whole group, so groups never split. A group's tabs always form one
  run; pinned grouped tabs lead their group, pinned ungrouped tabs lead the bar. Group colors are theme
  roles (`blue`, `cyan`, `green`, `yellow`, `red`, `magenta`, `muted_foreground`), never raw colors.
  Groups (with their hidden state) are saved in the session. The sidebar lists all files regardless of groups.
- Empty state (no documents cannot happen: closing the last tab creates a new untitled one).
- Window caption: `<name>[*] — FlexyPad`; the `*` marks unsaved changes. Set it with
  `window.set_window_title`.
- Tab label: file name; dirty tabs show a filled dot in `Tab::prefix`. The suffix has a close button;
  a pinned tab shows a clickable pin instead (click = unpin). Explicit close of a pinned tab asks first;
  bulk close skips pinned tabs. The title overlay supplies the full-path tooltip. Untitled tabs use
  localized Untitled 1, Untitled 2, and so on.
- Tabs are built with `Tab::new().label(..).prefix(dot).suffix(close_button)`; do not call `.id(..)` on `Tab`
  (it returns `Stateful<Tab>`, which `TabBar::children` rejects).
- Dialog buttons use `Dialog::footer(DialogFooter::new().child(..))`; order: cancel, secondary, primary.

## Menus (title bar buttons with `DropdownMenu`)

Shortcuts below use Windows/Linux notation. Primary application bindings use Command on macOS via
`primary!`; Ctrl+Tab/PageUp/PageDown and Alt+Z remain explicitly bound as written. The Help shortcut
dialog resolves the actual platform/layout bindings rather than relying on this summary.

| Menu | Items (shortcut) |
| --- | --- |
| File | New (Ctrl+N), Open (Ctrl+O), Recent files, Save (Ctrl+S), Save as (Ctrl+Shift+S), Save all (Ctrl+Alt+S), Close tab (Ctrl+W), Close other tabs, Exit (Alt+F4 is the Windows window-close shortcut, not an app key binding) |
| Edit | Undo, Redo, Cut, Copy, Paste, Select all, Select all occurrences (Ctrl+Shift+L), Find (Ctrl+F), Go to line (Ctrl+G), Compare with left tab (Ctrl+Alt+D), Compare with saved (Ctrl+Shift+D), Toggle comment (Ctrl+/), Format (Ctrl+Alt+L) |
| View | Sidebar (Ctrl+B), AI agent (Ctrl+I) and Agent settings (`ai`), Multi-row tabs, Markdown Source/Split/Preview when applicable, Word wrap (Alt+Z), Line numbers, Show whitespace, Zoom in (Ctrl+=), Zoom out (Ctrl+-), Reset zoom (Ctrl+0), Theme (System default / Light / Dark and downloaded schemes), Interface language. Ctrl+Alt+T toggles light/dark |
| Encoding | Reopen as, Save as (encoding list from `flexypad-text-files`) |
| Language | Highlighting languages, with the current choice checked |
| Tools | File and system >, Line operations >, Case and naming >, Hashes > |
| Help | Program website, Keyboard shortcuts, Check for updates, About |

Help uses the project repository as the website. The shortcut dialog resolves current bindings
against the editor focus path, so platform and keyboard-layout choices match the real commands.
About is compact: centered embedded application icon, product name, package version and short
description, then Sergey Gulyaev and an Apache License 2.0 link separated by a themed hairline.
Its footer has the program website link and Close. Do not show the library list in this dialog.
Links use Base Link for pointer/keyboard activation and focus. Both dialogs use the framework's scrollable body.
Update checks use the latest stable GitHub release tagged `vX.Y.Z`, once at startup and on demand.
A Velopack-managed build downloads the update in the background and shows a persistent Restart and
update notification when ready. Installation requires confirmation and a successful session flush.
Unmanaged builds show the browser-only Update button. Manual checks report results or errors;
startup network errors and no-update results stay silent.

Tools commands use the selection or whole document without one; changes are one undoable edit and
never save. Line sorting offers normal, ignore-case and natural orders in both directions. Naming
styles run per line; spaces-to-tabs touches leading indentation only with the editor's tab stops.
Path-dependent commands and saved-file hashes are disabled for untitled/diff tabs. Properties remain
available for untitled documents and distinguish saved-file size/dates from editor text counts.
Document size automatically uses bytes, KB, MB or GB (1024-based, two decimal places above bytes),
with unit labels localized in every supported language.
Run opens a confirmation naming the saved file and warning that unsaved edits are not included.
Hash submenus explicitly distinguish selection (UTF-8/LF, no BOM) from saved disk bytes; Copy copies
only the digest. Expensive work shows a working notification and disables duplicate submission.
The dialogs use standard Escape dismissal and focus restoration. Headless tools tests isolate the
production view from startup session/network/polling and run with and without the AI feature.

Navigation between tabs: Ctrl+Tab / Ctrl+Shift+Tab, Ctrl+PageDown / Ctrl+PageUp.
Navigation is within the command-focused pane. F6 / Shift+F6 focuses the next/previous pane.
View and tab context menus offer move to a new pane right/below (Ctrl+Alt+Right / Ctrl+Alt+Down),
move to the next pane (Ctrl+Alt+M), and merge all panes (Ctrl+Alt+Shift+M). Primary modifiers become
Command on macOS. New-pane moves are disabled for a one-tab source; empty source panes collapse.
Dock owns resizing and document drag/drop. Dragging a colored group header transfers the group;
moving an individual tab across panes leaves its colored group. Pin ordering and multi-row tabs
are pane-local; row packing uses measured pane width. Global title/menu/toolbar/sidebar/status stay
outside the Dock center and reflect the command-focused document. A visible editor, preview, diff
or agent panel updates that command context when entered, without recreating its editor.
The tab context menu already supports pin/unpin, groups, close this/others/all/left/right, reload,
reveal in folder, and copy full path (plus the agent toggle with `ai`). Path tooltips are implemented.
Not implemented: Alt+1..9 direct jump, middle-click / Ctrl+click closing, reopen closed tab, and
multi-file/folder-wide search.
Edit-menu items dispatch the editor's own actions to the focused editor. Search/Replace actions
instead open the custom document panel (`app/search.rs`): Ctrl+F finds, Ctrl+H reveals replacement,
Enter/Shift+Enter navigate, Escape closes and restores editor focus. Three labeled Lucide toggles
control Unicode case matching, whole words and regular expressions; replacement supports capture
substitutions only in regex mode. The panel shows counts/errors, wraps its option row, caps results
at 100,000, and disables Replace all above the cap. Replacements are one undoable edit and never save.
Menu labels match the shortcut table in `actions.rs`; keep the two in sync.

## Status bar

Left: Ln N, Col M (click = go to line), character/line counts for the whole text (rope metrics,
O(log N), refreshed with the caret), selection length when non-empty.
Center (fills the free space, left-aligned): full path of the active document (tab title for an untitled
one); when it does not fit, its beginning is cut off with `…` (`text_ellipsis_start`).
Right (clickable ghost xsmall buttons, separated by `Separator::vertical()`): encoding, line ending,
language. Line ending opens a dropdown menu; encoding and language open a searchable palette (`pickers.rs`:
`Command` in a dialog without a close button, matches highlighted, current item checked, Enter applies,
Esc clears the query, then closes). Use short non-wrapping labels. Secondary information is muted by the
status bar itself; do not add colors.

Comparison tabs instead show the number of added and removed lines; they do not expose regular
document encoding/EOL/language controls.

## Editor context menu and links

- Editor right-click menu: Cut, Copy, Paste | Select all, Select all occurrences
  (Ctrl+Shift+L, also in Edit: a cursor on every whole-word occurrence of the selection or the word at the
  caret, via `marks.rs`; files over 4 MiB refused with a notification) | Open file or link.
- Open file or link takes the token under the pointer (`EditorState::context_menu_offset`, so a
  right-click inside a selection still means the clicked spot), see `links::link_at`: web addresses
  (`http(s)`, `ftp`, `mailto`, `www.`), `file://` URLs and path-like text; a `:line[:col]` suffix is dropped.
  Disabled when nothing is under the pointer, or for a relative path in an untitled document.
- Links in the Markdown preview (`TextView::on_link_click`) and in the editor go through
  `FlexyPad::open_link`: web links open in the system, a text file opens in a tab (or focuses its tab), a
  folder or a binary file opens in the system program for it. Relative links resolve against the document
  folder; in an untitled document they show a notification. In-page anchors (`#section`) do nothing.

## Dialogs and notifications

- Unsaved changes on tab close: Save changes? with a warning naming the document.
  Buttons: Save (primary), Don't save, Cancel. Escape cancels. Do not assume a custom footer's primary
  button automatically gets an Enter binding; verify keyboard behavior against the implementation.
- External modification before save: File changed by another program / Overwrite / Cancel.
  Active-file polling also offers reload/keep-current feedback when disk content changes, or
  close/keep feedback if the file disappears.
- Undo on a file whose unsaved changes were restored from a hot-exit backup, once the editor and the option
  stack have nothing left to undo, returns the file to its version on disk without a prompt: the file is
  re-read (encoding detected anew) as an undoable edit, its encoding and EOL go on the option stack.
- Binary or too big file, unrepresentable characters, I/O errors: `window.push_notification` with
  a human sentence and the reason (for example, Could not open a.bin: the file looks binary). Never a raw
  `io::Error` Debug dump.
- Go to line: small dialog with one `Input`, accepts `line` or `line:column`, `Enter` confirms.
- Save feedback is a short notification only when the saved path changes (including an initial save).
  Save All has no separate success toast for existing paths. Plain Ctrl+S clears the marker only if
  no newer text/options differ from the saved snapshot; avoid toast spam.

## Themes

- Modes: System default (default), Light, Dark. Applied with `Theme::change(mode, Some(window), cx)`
  and `Theme::sync_system_appearance(Some(window), cx)`; persist the choice in `settings.json`.
- All colors come from `cx.theme()` (`background`, `foreground`, `border`, `muted`, `muted_foreground`,
  `tab`, `tab_active`, ...). The editor syntax colors come from the theme's highlight theme, which follows the mode.
- Extra color themes (`themes.rs`): at startup, if `<config>/themes` has no `*.json`, the app silently
  downloads every JSON from <https://github.com/longbridge/gpui-kit/tree/main/themes> in the background
  (no menu item; a failed attempt is retried on the next start). `ThemeRegistry::watch_dir` loads that
  folder and hot-reloads it, so the schemes appear in Theme > Light schemes / Dark schemes as the files
  arrive. Choosing one stores its name in
  `Settings::color_theme` (and sets `theme` to its mode); choosing System default / Light / Dark clears it.
- Check every change in both modes. Contrast must be readable in both.

## Typography and density

- Editor font: theme `mono_font_family` (Consolas on Windows) at `mono_font_size`; zoom changes the size in
  steps of 1 px within 8-40 px, stored in settings.
- Chrome uses the default component size (`medium`); status bar and tab close buttons use `xsmall`.
- Cursor: default arrow on buttons (desktop convention of the framework), I-beam inside the editor.

## Behavior details that matter to users

- Opening a file already open just focuses its tab.
- Drag-and-drop files onto the window opens them. A dropped folder is searched recursively (in the
  background) for supported files: a highlighting language or `txt`/`log`/`csv`/..., skipping hidden folders,
  `node_modules`, symbolic links and files over 64 MiB. The Open files from folder dialog shows the count
  and opens them (Open all) in path order, one at a time, at most 200 per drop; nothing found = a notification.
  The newly opened files of each dropped folder (subfolders included) form a tab group named after that
  folder, in a color no group uses yet; files that were already open keep their place.
- The caret and scroll position of each document are kept when switching tabs (each has its own `EditorState`).
- Return action focus to the editor after dialogs/menus/tab switches, or to the root view when a
  comparison or Markdown-only preview is displayed instead of an editor.
- Startup restores the previous session (tabs, unsaved text, active tab). If a CLI path is given it is opened
  in addition and activated.
