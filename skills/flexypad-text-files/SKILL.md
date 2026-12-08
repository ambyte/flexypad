---
name: flexypad-text-files
description: Rules for opening, decoding, editing, encoding and saving text files in FlexyPad - encoding detection, BOM, line endings, binary and large files, in-place document writes, internal-file writes, hot exit backups, and memory budget. Use before touching encoding.rs, session.rs or any file I/O.
---

# Text files in FlexyPad

## Supported encodings

`TextEncoding` enum (English menu labels below; descriptive labels are localized, while the status
bar uses `short_label()`):

| Variant | Label | Notes |
| --- | --- | --- |
| `Utf8` | UTF-8 | default for new files, no BOM |
| `Utf8Bom` | UTF-8 with BOM | BOM `EF BB BF` |
| `Utf16Le` | UTF-16 LE | BOM `FF FE`; encode manually (`encoding_rs` cannot encode UTF-16) |
| `Utf16Be` | UTF-16 BE | BOM `FE FF`; encode manually |
| `Windows1251` | Windows-1251 (Cyrillic) | |
| `Windows1252` | Windows-1252 (Western Europe) | also covers ISO-8859-1 usage |
| `Koi8R` | KOI8-R (Cyrillic) | |
| `Ibm866` | IBM866 (DOS Cyrillic) | |
| `Gbk` / `Big5` / `ShiftJis` / `EucKr` | GBK / Big5 / Shift_JIS / EUC-KR | localized descriptive menu labels for Chinese, Japanese, and Korean |

Adding one requires a variant, `ALL` entry, short/menu labels, `encoding_rs::Encoding` mapping,
round-trip tests, and any new descriptive label in every locale. BOM is part of the encoding variant;
there is no separate `had_bom` flag in `Decoded` or `Document`.

## Detection order (`detect_and_decode`)

1. Check for a UTF-8 / UTF-16 LE / UTF-16 BE BOM first and select that encoding.
2. Without a recognized BOM, any `0x00` byte in the first 8 KiB -> `Err(DecodeError::Binary)`;
   the normal open workflow refuses the file with a notification.
3. Otherwise, strict UTF-8 validation (`std::str::from_utf8`) -> `Utf8`.
4. Otherwise, `chardetng::EncodingDetector` over at most the first 64 KiB; map the guess to `TextEncoding`;
   unknown guess falls back to `Windows1252`.

`detect_and_decode` returns `Result<Decoded, DecodeError>`. `decode_with` explicitly decodes an encoding
and replaces invalid sequences with U+FFFD; it does not run automatic binary detection.
Both consume the file's byte buffer, reusing it for valid UTF-8. CRLF and lone CR are normalized
in place in the decoded buffer without allocating a second full-size string.

The user can override: *Encoding > Reopen as* re-decodes the bytes from disk
(ask before discarding unsaved changes), while *Encoding > Save as* changes only the encoding used
on the next save. Save-encoding and EOL changes are undoable through the document's option stacks.

## Line endings

- Detect the dominant ending on load: count `\r\n`, lone `\n`, lone `\r`. A tie prefers the platform
  default when it is among the tied endings; otherwise the order is CRLF, LF, CR.
- Normalize the text to `\n` before giving it to the editor (the editor works with `\n`).
- Keep `LineEnding { Lf, CrLf, Cr }` on the `Document`; apply on save by replacing `\n`.
- New documents use CRLF on Windows and LF elsewhere. The status bar shows the current value and lets the
  user change it (marks the document dirty).

## Opening

1. `cx.prompt_for_paths` (files, multiple) or drag-and-drop (`ExternalPaths`) or CLI argument.
2. If the canonical path is already open, activate that tab instead of opening a second copy.
3. Size guard: files over **64 MiB** show an open-large-file confirmation; over **512 MiB** are
   refused. A large text is a large `Rope` plus highlighter state; the guard protects the memory budget.
4. Read bytes on a background task and decode on the same task (decoding is CPU work). Return
   `LoadOutcome::Loaded { decoded, modified }`, where `Decoded` contains `text`, `encoding`, and
   `line_ending`, and `modified` is the disk modification time.
5. Create `EditorState` once through `FlexyPad::build_editor` / `add_document`, using
   `language.highlighter()`, the saved editor settings, and `.default_value(text)`. Reload uses
   `set_value`; explicitly establish clean/dirty state and retain subscriptions because `set_value`
   emits no change event.
6. If the only open document is an untouched, empty untitled tab, replace it instead of adding a tab.
7. Remember the file in the recent-files list (max 10, stored in settings).

Dropped folders are scanned in the background for supported text files, sorted by path, and opened
only after confirmation, sequentially, at most 200 per drop. Skip dot-prefixed folders,
`node_modules`, symbolic links, and files over 64 MiB. Newly opened files from each folder form a
tab group; already-open files keep their place.

## Saving

- `Save` on an untitled document behaves as `Save As` (`cx.prompt_for_new_path`).
- Steps: take a text snapshot and its `CleanState` on the foreground; apply EOL and encode
  (`encoding::encode`) inside the background `files::save_file` task. If the text
  contains characters not representable in the chosen encoding, **abort** and notify - never write
  replacement escapes silently. The error tells the user to choose UTF-8; it does not change encoding.
- Write **in place** on a background task (`files::write_in_place`): open the existing file for writing,
  grow it first when the new content is longer, write,
  truncate to the new length, `sync_all`. Never replace the file with a new one: that would drop its
  creation time, attributes (hidden, system, ...), ACL, alternate data streams, hard links and turn a
  symlink into a plain file. Only a missing file is created (atomically). Report errors; the document
  stays dirty and its hot exit backup is kept until a save succeeds. Growing first is not a transaction:
  allocation guarantees vary by filesystem, and a later write/sync failure can still leave partial data.
- Internal files (settings, session, backups, themes) use `write_atomic` (temporary sibling, flush,
  rename) instead. **Current limitation:** if rename fails, this helper falls back to a direct write;
  that fallback is not atomic. Do not describe it as a crash-proof guarantee or use it to replace
  an existing document.
- After success: store the saved snapshot as `clean`, update the path/title and disk modification
  time, then recompute `dirty` against the current text/options. Edits made during the write must stay
  dirty. Remove the old backup and schedule a replacement if still dirty. Plain Save is silent;
  a saved-to-new-path notification appears only when the path changes (including an initial Save).
- Detect external modification: remember `modified()` time at load/save; before saving, if the file on disk
  changed, ask before overwriting. External changes are also polled for the active file while focused;
  our own in-flight saves must not trigger external-change prompts.
- *Save All* visits dirty documents, saving named ones and asking for paths for dirty untitled ones.
  It does not create files for clean empty untitled tabs. Comparison tabs are never saved.

## Hot exit: never lose unsaved text

State directory: `dirs::config_dir()/FlexyPad/`, resolved by `files::config_dir()` without
legacy-directory migration, containing

```text
settings.json
session.json
backups/<document-id>.txt     UTF-8, LF line endings, stale text of dirty documents only
```

- Text changes recompute whether the document differs from its saved state, mark its backup stale,
  and (re)start an 800 ms session debounce. When it fires, collect stale dirty text and the session
  snapshot, then write backups followed by the session on the background executor. Typing therefore
  schedules a session write too; writes are debounced, not performed per keystroke.
- `SessionEntry` stores `id`, nullable `path`, `untitled_number`, `encoding`, optional `disk_encoding`, `line_ending`, `language`,
  `dirty`, caret byte offset (`caret`), `pinned`, and optional `group`. There is no `backup` field:
  backup paths are derived from the ID. `SessionSnapshot` also stores `active`, `next_id`, `groups`,
  and `next_group_id`. Tab/metadata changes schedule the same debounce. Comparison tabs are excluded.
  `disk_encoding` preserves the known disk decoding independently of the next save option. Older
  sessions without it fall back to detection.
- On startup: load the session, for each entry restore from backup if `dirty`, otherwise reopen from disk
  (skip files that no longer exist, keep untitled ones). Documents restored from a backup stay dirty. Remove
  orphan backup files that no session entry references.
- Recovery runs synchronously before the window is shown. A missing backup for a named dirty file
  falls back to loading disk; an unrecoverable dirty untitled entry is skipped. Clean untitled tabs
  restore empty. Pinning, group membership, collapsed groups, and caret positions are restored too;
  chat histories and comparison tabs are not.
- On last-window close / app quit: `cx.on_app_quit` collects pending snapshots and returns a background
  task writing backups and the session before shutdown. Do not detach that final task or block the UI
  thread with its writes.
- Closing a single dirty tab prompts instead (Save / Don't save / Cancel); Don't save removes its
  backup. Explicitly closing a pinned tab asks for confirmation first; bulk close skips pinned tabs.
- Corrupt `session.json` must not crash the app: log, rename to `session.json.bad`, start empty.

### Pane layout recovery

`SessionSnapshot::dock_layout` is optional opaque JSON and `focused_document` is an optional stable
document ID. Layout parse errors must not fail deserialization of valid document entries. Version 1
stores Dock's native layout with `FlexyPadDocument` leaves referring to `{"document": id}`. The
sanitizer in `session/dock.rs` removes missing, duplicate and transient references, caps layout
complexity, clamps sizes and appends recovered orphan documents. Recovery reads documents/backups
first and then links the layout to their existing panel/editor entities. Old or incompatible layouts
fall back to one pane in session order. Comparison tabs are filtered from both entries and layout.
Pane mutations use the existing session debounce and app-quit final flush, not a second save path.

## Memory budget

The whole point of FlexyPad is to stay light. Rules that keep it so:

- `syntect` instead of tree-sitter (see AGENTS.md); no extra language packs.
- One `EditorState` per open document; dropping the `Document` frees its text, history and highlighter.
- Do not add a permanent text mirror to `Document`. `value().to_string()` creates a snapshot; release it
  when its background save/backup work ends. Existing deliberate exceptions:
  - A comparison's `DiffState` retains snapshot content until its tab closes (with an unused empty
    `EditorState`, not a second editable document).
  - Markdown preview retains `Document.preview_text`; `refresh_preview` clears it when preview is
    disabled. Switching tabs does not promise to evict all inactive preview snapshots. Keep this
    ownership explicit rather than adding another unbounded cache.
  - The AI agent (`ai`) keeps a `WorkingCopy` for a run/review. Apply checks that the editor still
    matches the run's base snapshot, then uses `replace_all` as one undoable edit and schedules backups,
    without saving to disk. Review state is released on Apply/Discard or tab close. Chat history also
    retains messages/tool results until the tab closes, so AI-enabled memory must be measured separately.
- Live line markers reload saved bytes in the background after a 250 ms debounce and retain only
  row ranges. No permanent saved text mirror. Limits: 4 MiB on disk, 2 MiB of normalized UTF-8
  and 50,000 LF-delimited lines per side. Unavailable, mismatched, or over-budget comparisons
  leave the gutter unmarked. A generation per document rejects results after edits or a baseline change.
  Editor events track the saved row of surviving lines so nearby edits and repeated text do not move
  deletion markers. This metadata uses four bytes per row, allocated lazily on a line-count change.
  Without reliable edit positions (e.g. whole-buffer replacement or hot exit recovery), use the
  snapshot diff. A same-line-count IME commit keeps existing row identities even though the editor
  reports a full replacement. The row map resets with the saved baseline.
- Do not render inactive tabs; do not preload files; do not index folders.
- Closing a tab triggers drop of the `Entity<EditorState>` - ensure no leftover clones (subscriptions,
  tasks capturing the entity) keep it alive. Capture `WeakEntity` or the `DocumentId` in long-lived tasks.
- Release profile: `opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `strip = true`, `panic = "abort"`
  is **not** used (GPUI relies on unwinding in places) - keep the default panic strategy.
- Check with `flexypad-build-verify` memory procedure: idle empty window, one 10 MB file, ten small tabs.

## Language detection

The language list is read from the syntax collection gpui-kit highlights with (`two-face`, the `fancy`
build: no PowerShell) once, on first use; only names and extensions are kept. `language::detect(path)`:
`PREFERRED` overrides (`.h` is C, `.jsx` is JavaScript, ...), then the whole file name (`Makefile`,
`.bashrc`, `Cargo.lock`) and the extension as the collection lists them, else plain text (`"text"`).
Language ids are syntect tokens: the short ids of `SHORT_IDS` (`cpp`, `csharp`, `bash`, ...) that
`comment.rs`, `format.rs` and old sessions rely on, otherwise the lowercased syntax name. The user can
override the language from the status bar menu; the override is saved in the session, not on disk.
