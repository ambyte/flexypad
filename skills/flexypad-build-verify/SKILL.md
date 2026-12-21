---
name: flexypad-build-verify
description: How to build, run, test and verify FlexyPad on Windows - cargo commands, release profile, memory measurement, manual QA checklist, completion checklist. Use before finishing any task and when a build or run fails.
---

# Build and verify

## Prerequisites (Windows)

- Rust stable via rustup (MSVC toolchain), Visual Studio Build Tools (C++ workload) and Windows SDK.
  Use Rust 1.100.1 or newer in both feature configurations. GPUI Kit 1.0 defaults to official
  GPUI 0.3.0. Recheck resolved dependencies when updating the compiler requirement; edition 2024
  alone does not determine the minimum compiler version.
- GPUI on Windows uses DirectX; no extra runtime needed. First build downloads and compiles many crates
  (several minutes); later builds are incremental.
- If the linker or `fxc.exe`/shader tooling errors appear, install the Windows 10/11 SDK component from the
  VS Installer and rebuild in a fresh terminal.

## Commands

```powershell
cargo check                       # fast type check after each edit batch
cargo run                         # debug run
cargo run --release               # judge performance and memory only on release
cargo clippy -- --deny warnings
cargo fmt                         # format Rust sources when needed
cargo fmt --check                 # non-mutating formatting verification
cargo test                        # pure logic, headless UI, scripted agent-loop tests
cargo check --no-default-features
cargo test --no-default-features
cargo build --release              # target\release\FlexyPad.exe on Windows
cargo build --release --no-default-features # application without AI
cargo tree -i tree-sitter          # expected: no matching package (nonzero exit)
```

The `ai` feature is enabled by default. Test both feature configurations when shared application code
changes. The no-default-features application excludes AI, but the unconditional Rig dev-dependency
still participates in test/development dependency resolution; do not promise an older test toolchain.
Do not add `tree-sitter` or `tree-sitter-languages`, including through feature unification. After a
dependency change, inspect the resolved graph and verify both remain absent.

Release profile (`Cargo.toml`): `opt-level = 3`, `lto = "thin"`, `codegen-units = 1`, `strip = true`.
Debug dependencies are optimized (`[profile.dev.package."*"] opt-level = 2`) because GPUI is unusably slow at `opt-level = 0`.

On Windows the release binary should use the GUI subsystem: `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`
at the top of `main.rs`, otherwise a console window flashes.

## GitHub release packaging

Validate `.github/workflows/release.yml` with `actionlint`; when changing a packager, build and inspect its
output on the corresponding platform. The workflow pins Rust to a tested version and uses `--locked`.
Keep its expected asset list in sync with the packagers so a partial release cannot be published.
Velopack CLI and Rust SDK versions must match. Every OS/architecture has its own channel and feed.
Inspect the PKG/ZIP on macOS, Setup/Portable on Windows and AppImage on Linux; test a two-version
update with unsaved tabs. DEB/RPM must still use the browser-only fallback.

## Memory measurement (Windows)

Run the release build, then in PowerShell:

```powershell
$p = Get-Process FlexyPad
"{0:N1} MB working set, {1:N1} MB private" -f ($p.WorkingSet64/1MB), ($p.PrivateMemorySize64/1MB)
```

Record the commit, feature set, compiler, platform, theme, file sizes/languages, and whether AI,
Markdown preview, or comparison tabs were used. Measure idle (one empty tab), after opening a 10 MB
text file, after opening ten small files, and after closing them all. Allocators and GPU caches can
retain memory, so a flat working-set line alone is not proof of an entity leak; inspect retained owners
and repeat a controlled open/close workload. Separately measure preview, comparison, and AI/review
states when a change affects them.

Historical measurement (release, Windows 11, v0.1.0; feature set/compiler not recorded): binary 24 MB; idle one empty tab 127 MB working set
(most of it is GPUI/DirectX and font/glyph atlases, not text); a 10.5 MB Rust file with 150k lines gives
271 MB (about +14x the file size: rope + syntect highlight spans + layout). These numbers are historical
context, **not a verified baseline for the current default AI-enabled build**. Establish a reproducible
like-for-like baseline before judging regressions; investigate an increase above roughly 15% against
that baseline rather than tuning blindly or claiming a new measurement without running it.

## Manual QA checklist

Run changed workflows in both light and dark themes. Shortcuts below use Windows/Linux notation;
use the resolved bindings from Help on macOS and with non-US keyboard layouts.

1. Start with no session: one localized Untitled 1 tab, caret in editor, typing works. Use a test
   account/configuration or back up the real configuration; never delete a user's session for testing.
2. Open (Ctrl+O) a UTF-8 file, a Windows-1251 Cyrillic file, a UTF-16 file: text readable, status bar encoding right.
3. Open the same file twice: second attempt just focuses the existing tab.
4. Edit, Ctrl+S: marker disappears, file on disk updated with the same encoding and EOL.
5. Change encoding via menu, save, reopen: bytes match the chosen encoding. Unrepresentable chars: save aborts with a message.
6. Type in an untitled tab, close the window, start again: text restored, tab still unsaved.
7. Close a dirty tab: dialog with three buttons; each button does what it says.
8. Highlighting for `.rs`, `.py`, `.json`, `.md`, `.html`, `.toml`; switching language from the status bar works.
9. Ctrl+F search panel, Ctrl+G go to line, wrap toggle, whitespace toggle, zoom in/out/reset.
10. Drag a file onto the window; open a binary file (refused with a message); open a file above 64 MiB
    (confirmation), and verify the 512 MiB refusal boundary with a controlled fixture.
11. Theme: System default / Light / Dark, survives restart; downloaded color schemes remain selectable.
12. Window resize, many tabs (single-row scroll/overflow and multi-row tabs), maximize/restore, minimize.
13. Pin/unpin, close others/left/right, group/collapse/reorder tabs, then restart: ordering and groups
    survive; bulk close preserves pinned tabs. Confirm full-path tooltips and sidebar activation.
14. Compare with left tab and with saved bytes: read-only split/unified views, expand/collapse context,
    next/previous change, repeat refreshes the same pair, and no comparison tab is session-restored.
15. Markdown Source / Split / Preview, data/HTTP/document-relative images, and links to text files,
    folders, and external URLs. Turning preview off releases its retained text snapshot.
16. Switch interface languages live, verify application labels and placeholders, and restart. Preserve
    the framework-control English fallback for locales the component library does not ship.
17. Drop a folder: confirmation, supported-file filtering, sorted sequential opening (at most 200 per
    drop), and a named tab group for each folder's newly opened files.
18. Tools transformations affect selection/whole document as specified, undo in one step, and never
    save. Check raw-file versus selection hashes, size units, untitled properties, and Run confirmation.
19. With `ai`: provider/model setup, large catalog wheel/thumb scrolling, panel resize, literal selectable
    sent messages, Ask/Agent built-in tool separation, streaming/cancel, and Apply/Discard. Apply is one
    undoable unsaved edit; a stale base must not overwrite newer editor changes. No chat history recovery.
20. With `ai`: MCP JSON validation/save/empty template, connection indicators/tooltips, provider-secret
    consent, and browser/device-code OAuth cancellation. No secrets in provider settings JSON; MCP
    environment/header values remain plaintext by design. Use test accounts/servers, not real secrets.
21. Help shortcuts/About, startup/manual update checks, silent startup network failures, browser-only
    fallback, and Velopack background download followed by confirmed restart with session recovery.
22. Launch again without arguments and with multiple file paths (including relative paths from a
    different working directory and names containing spaces). Verify that only one instance remains,
    the existing window activates, and malformed or foreign IPC messages neither open files nor
    trigger notifications. On Unix, verify that restarting after an abnormal termination recovers
    the stale socket under the instance lock.

## Definition of done

For pane changes, run the production headless workflows in `app/dock/tests.rs` with both feature
sets. They exercise keyboard splits/focus/merge/close, native Dock drag/drop, editor/undo identity,
Save routing, cancellation, group/pin transfer and document-first layout recovery. The unit tests
in `session/dock.rs` cover optional/corrupt metadata and missing/duplicate/orphan document references.
Manually also check horizontal/vertical resize, multi-row tabs at narrow pane widths, preview and
AI-review/chat focus, light/dark appearance and release memory. Headless passes do not establish
visual correctness or measured memory. Test builds isolate configuration writes in a temporary
process-specific directory; never run these workflows against the user's live session.

- For Rust changes: `cargo clippy -- --deny warnings`, `cargo fmt --check`, and `cargo test` are clean;
  check/test without default features when shared or feature-gated code changes. Run release/memory
  checks for performance-sensitive changes and inspect the graph after dependency changes.
- Review the Coding Guides implementation checklist and, for visible UI changes, the Design Guides
  review checklist against the actual scope of the change.
- No invented API: every new/changed gpui-kit call was found in matching source or docs.
- Run the app and exercise changed runtime behavior. Report automated tests, manual checks, and
  anything not verified separately; do not claim UI testing from a successful build alone.
- Documentation-only changes need UTF-8/language, Markdown/link, source-consistency, and diff checks;
  a build or UI run is not required unless executable code/tests/dependencies also change. Check any
  illustrative snippets against current signatures and state what was skipped.
- Update `AGENTS.md` and relevant project skills when a rule, shortcut, module, or dependency changes.
  Preserve upstream vendored skills; their provenance and project-specific caveats are recorded in
  [the skill maintenance notes](../README.md).
